//! Optional PostgreSQL provider backed by SQLx.

use std::{any::Any, str::FromStr, sync::Arc};

#[cfg(feature = "migrations")]
use std::path::Path;

use async_trait::async_trait;
#[cfg(feature = "migrations")]
use sqlx::migrate::Migrate as _;
use sqlx::{
    Connection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};

use crate::{
    DatabaseCapabilities, DatabaseCapability, DatabaseConfig, DatabaseEngine, DatabaseError,
    DatabaseFamily, DatabaseProvider, DatabaseTlsMode, DatabaseTransaction,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct PostgresProvider;

#[async_trait]
impl DatabaseProvider for PostgresProvider {
    fn id(&self) -> &'static str {
        "postgres"
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        postgres_capabilities()
    }

    async fn connect(
        &self,
        config: &DatabaseConfig,
    ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
        let options = PgConnectOptions::from_str(&config.url)
            .map_err(|source| DatabaseError::Provider {
                driver: self.id(),
                operation: "configuration",
                source: Box::new(source),
            })?
            .ssl_mode(match config.tls_mode {
                DatabaseTlsMode::DriverDefault | DatabaseTlsMode::VerifyIdentity => {
                    PgSslMode::VerifyFull
                }
                DatabaseTlsMode::Disabled => PgSslMode::Disable,
                DatabaseTlsMode::Prefer => PgSslMode::Prefer,
                DatabaseTlsMode::Require => PgSslMode::Require,
                DatabaseTlsMode::VerifyCertificate => PgSslMode::VerifyCa,
            });
        // Reset session state when a connection returns to the pool so GUCs /
        // prepared statements / temp objects cannot leak to the next borrower.
        // `DISCARD ALL` is the PostgreSQL pool-isolation primitive; it runs
        // only after the connection is released (never inside an open txn).
        // Clear SQLx's client statement cache afterward: `DISCARD ALL` drops
        // server-side prepared statements, and SQLx will not re-prepare on
        // SQLSTATE 26000 while a transaction is open.
        let pool = PgPoolOptions::new()
            .max_connections(config.max_connections)
            .acquire_timeout(config.acquire_timeout())
            .after_release(|conn, _meta| {
                Box::pin(async move {
                    match sqlx::query("DISCARD ALL")
                        .persistent(false)
                        .execute(&mut *conn)
                        .await
                    {
                        Ok(_) => match conn.clear_cached_statements().await {
                            Ok(()) => Ok(true),
                            // Close rather than reuse a connection whose cache
                            // could not be reconciled with the backend.
                            Err(_) => Ok(false),
                        },
                        // Close a broken connection rather than reusing it.
                        Err(_) => Ok(false),
                    }
                })
            })
            .connect_with(options)
            .await
            .map_err(|source| DatabaseError::Provider {
                driver: self.id(),
                operation: "connect",
                source: Box::new(source),
            })?;
        Ok(Arc::new(PostgresDatabase { pool }))
    }
}

pub struct PostgresDatabase {
    pool: PgPool,
}

impl PostgresDatabase {
    /// Returns SQLx's native pool for PostgreSQL-specific operations.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

#[cfg(feature = "migrations")]
pub async fn run_migrations(pool: &PgPool, source: impl AsRef<Path>) -> Result<(), DatabaseError> {
    let mut connection = pool
        .acquire()
        .await
        .map_err(|source| DatabaseError::Provider {
            driver: "postgres",
            operation: "acquire migration connection",
            source: Box::new(source),
        })?;
    let mut guard = crate::migrations::MigrationConnectionGuard::new(&mut connection);
    let result = crate::migrations::run(guard.connection(), source, "postgres").await;
    if result.is_ok() {
        guard.disarm();
    }
    result
}

#[cfg(feature = "migrations")]
pub async fn rollback_migrations(
    pool: &PgPool,
    source: impl AsRef<Path>,
    target: i64,
) -> Result<(), DatabaseError> {
    let mut connection = pool
        .acquire()
        .await
        .map_err(|source| DatabaseError::Provider {
            driver: "postgres",
            operation: "acquire migration connection",
            source: Box::new(source),
        })?;
    let mut guard = crate::migrations::MigrationConnectionGuard::new(&mut connection);
    let result = crate::migrations::rollback(guard.connection(), source, target, "postgres").await;
    if result.is_ok() {
        guard.disarm();
    }
    result
}

#[cfg(feature = "migrations")]
pub async fn migration_status(
    pool: &PgPool,
    source: impl AsRef<Path>,
) -> Result<Vec<crate::MigrationStatus>, DatabaseError> {
    let mut connection = pool
        .acquire()
        .await
        .map_err(|source| DatabaseError::Provider {
            driver: "postgres",
            operation: "acquire migration connection",
            source: Box::new(source),
        })?;
    let table_exists: bool =
        sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
            .fetch_one(&mut *connection)
            .await
            .map_err(|source| DatabaseError::Provider {
                driver: "postgres",
                operation: "read migration status",
                source: Box::new(source),
            })?;
    let applied = if table_exists {
        connection
            .list_applied_migrations("_sqlx_migrations")
            .await
            .map_err(|source| DatabaseError::Provider {
                driver: "postgres",
                operation: "read migration status",
                source: Box::new(source),
            })?
    } else {
        Vec::new()
    };
    crate::migrations::status(source, applied, "postgres").await
}

#[async_trait]
impl DatabaseEngine for PostgresDatabase {
    fn provider_id(&self) -> &'static str {
        "postgres"
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        postgres_capabilities()
    }

    fn native_handle(&self) -> &dyn Any {
        self
    }

    async fn begin_transaction(&self) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
        let transaction = self
            .pool
            .begin()
            .await
            .map_err(|source| DatabaseError::Provider {
                driver: self.provider_id(),
                operation: "begin transaction",
                source: Box::new(source),
            })?;
        Ok(Box::new(crate::transaction::SqlxTransaction::new(
            transaction,
            self.provider_id(),
        )))
    }

    async fn begin_transaction_with(
        &self,
        isolation: crate::TransactionIsolation,
    ) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
        // Static statements only: isolation cannot be bound as a parameter.
        let statement = match isolation {
            crate::TransactionIsolation::ReadUncommitted => {
                "BEGIN ISOLATION LEVEL READ UNCOMMITTED"
            }
            crate::TransactionIsolation::ReadCommitted => "BEGIN ISOLATION LEVEL READ COMMITTED",
            crate::TransactionIsolation::RepeatableRead => "BEGIN ISOLATION LEVEL REPEATABLE READ",
            crate::TransactionIsolation::Serializable => "BEGIN ISOLATION LEVEL SERIALIZABLE",
        };
        let transaction =
            self.pool
                .begin_with(statement)
                .await
                .map_err(|source| DatabaseError::Provider {
                    driver: self.provider_id(),
                    operation: "begin transaction with isolation",
                    source: Box::new(source),
                })?;
        Ok(Box::new(crate::transaction::SqlxTransaction::new(
            transaction,
            self.provider_id(),
        )))
    }

    async fn health_check(&self) -> Result<(), DatabaseError> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|source| DatabaseError::Provider {
                driver: self.provider_id(),
                operation: "health check",
                source: Box::new(source),
            })
    }

    async fn shutdown(&self) {
        self.pool.close().await;
    }
}

fn postgres_capabilities() -> DatabaseCapabilities {
    let capabilities = DatabaseCapabilities::new(DatabaseFamily::Relational)
        .with(DatabaseCapability::ConnectionPool)
        .with(DatabaseCapability::NativeAsync)
        .with(DatabaseCapability::Transactions)
        .with(DatabaseCapability::Savepoints)
        .with(DatabaseCapability::Streaming)
        .with(DatabaseCapability::SchemaInspection)
        .with(DatabaseCapability::Tls);
    #[cfg(feature = "migrations")]
    let capabilities = capabilities.with(DatabaseCapability::Migrations);
    capabilities
}
