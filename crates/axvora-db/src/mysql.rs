//! Optional MySQL/MariaDB protocol provider backed by SQLx.

use std::{any::Any, str::FromStr, sync::Arc};

#[cfg(feature = "migrations")]
use std::path::Path;

use async_trait::async_trait;
#[cfg(feature = "migrations")]
use sqlx::migrate::Migrate as _;
use sqlx::{
    MySqlPool,
    mysql::{MySqlConnectOptions, MySqlPoolOptions, MySqlSslMode},
};

use crate::{
    DatabaseCapabilities, DatabaseCapability, DatabaseConfig, DatabaseEngine, DatabaseError,
    DatabaseFamily, DatabaseProvider, DatabaseTlsMode, DatabaseTransaction,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct MySqlProvider;

#[async_trait]
impl DatabaseProvider for MySqlProvider {
    fn id(&self) -> &'static str {
        "mysql"
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        mysql_capabilities()
    }

    async fn connect(
        &self,
        config: &DatabaseConfig,
    ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
        let options = MySqlConnectOptions::from_str(&config.url)
            .map_err(|_| DatabaseError::Provider {
                driver: self.id(),
                operation: "configuration",
            })?
            .ssl_mode(match config.tls_mode {
                DatabaseTlsMode::DriverDefault | DatabaseTlsMode::VerifyIdentity => {
                    MySqlSslMode::VerifyIdentity
                }
                DatabaseTlsMode::Disabled => MySqlSslMode::Disabled,
                DatabaseTlsMode::Prefer => MySqlSslMode::Preferred,
                DatabaseTlsMode::Require => MySqlSslMode::Required,
                DatabaseTlsMode::VerifyCertificate => MySqlSslMode::VerifyCa,
            });
        let pool = MySqlPoolOptions::new()
            .max_connections(config.max_connections)
            .acquire_timeout(config.acquire_timeout())
            .connect_with(options)
            .await
            .map_err(|_| DatabaseError::Provider {
                driver: self.id(),
                operation: "connect",
            })?;
        Ok(Arc::new(MySqlDatabase { pool }))
    }
}

pub struct MySqlDatabase {
    pool: MySqlPool,
}

impl MySqlDatabase {
    /// Returns SQLx's native pool for MySQL/MariaDB-specific operations.
    pub fn pool(&self) -> &MySqlPool {
        &self.pool
    }
}

#[cfg(feature = "migrations")]
pub async fn run_migrations(
    pool: &MySqlPool,
    source: impl AsRef<Path>,
) -> Result<(), DatabaseError> {
    let mut connection = pool.acquire().await.map_err(|_| DatabaseError::Provider {
        driver: "mysql",
        operation: "acquire migration connection",
    })?;
    crate::migrations::run(&mut *connection, source, "mysql").await
}

#[cfg(feature = "migrations")]
pub async fn rollback_migrations(
    pool: &MySqlPool,
    source: impl AsRef<Path>,
    target: i64,
) -> Result<(), DatabaseError> {
    let mut connection = pool.acquire().await.map_err(|_| DatabaseError::Provider {
        driver: "mysql",
        operation: "acquire migration connection",
    })?;
    crate::migrations::rollback(&mut *connection, source, target, "mysql").await
}

#[cfg(feature = "migrations")]
pub async fn migration_status(
    pool: &MySqlPool,
    source: impl AsRef<Path>,
) -> Result<Vec<crate::MigrationStatus>, DatabaseError> {
    let mut connection = pool.acquire().await.map_err(|_| DatabaseError::Provider {
        driver: "mysql",
        operation: "acquire migration connection",
    })?;
    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = '_sqlx_migrations')",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| DatabaseError::Provider {
        driver: "mysql",
        operation: "read migration status",
    })?;
    let applied = if table_exists {
        connection
            .list_applied_migrations("_sqlx_migrations")
            .await
            .map_err(|_| DatabaseError::Provider {
                driver: "mysql",
                operation: "read migration status",
            })?
    } else {
        Vec::new()
    };
    crate::migrations::status(source, applied, "mysql").await
}

#[async_trait]
impl DatabaseEngine for MySqlDatabase {
    fn provider_id(&self) -> &'static str {
        "mysql"
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        mysql_capabilities()
    }

    fn native_handle(&self) -> &dyn Any {
        self
    }

    async fn begin_transaction(&self) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
        let transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| DatabaseError::Provider {
                driver: self.provider_id(),
                operation: "begin transaction",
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
        // MySQL only accepts isolation selection before the transaction starts,
        // so the setting is applied on the acquired connection first.
        let statement = match isolation {
            crate::TransactionIsolation::ReadUncommitted => {
                "SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED"
            }
            crate::TransactionIsolation::ReadCommitted => {
                "SET TRANSACTION ISOLATION LEVEL READ COMMITTED"
            }
            crate::TransactionIsolation::RepeatableRead => {
                "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ"
            }
            crate::TransactionIsolation::Serializable => {
                "SET TRANSACTION ISOLATION LEVEL SERIALIZABLE"
            }
        };
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| DatabaseError::Provider {
                driver: self.provider_id(),
                operation: "acquire isolation connection",
            })?;
        sqlx::query(statement)
            .execute(&mut *connection)
            .await
            .map_err(|_| DatabaseError::Provider {
                driver: self.provider_id(),
                operation: "set transaction isolation",
            })?;
        let transaction = sqlx::Transaction::begin(
            sqlx::pool::MaybePoolConnection::PoolConnection(connection),
            None,
        )
        .await
        .map_err(|_| DatabaseError::Provider {
            driver: self.provider_id(),
            operation: "begin transaction with isolation",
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
            .map_err(|_| DatabaseError::Provider {
                driver: self.provider_id(),
                operation: "health check",
            })
    }

    async fn shutdown(&self) {
        self.pool.close().await;
    }
}

fn mysql_capabilities() -> DatabaseCapabilities {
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
