//! Optional SQLite provider backed by SQLx 0.9.

use std::{any::Any, sync::Arc};

#[cfg(feature = "migrations")]
use std::path::Path;

use async_trait::async_trait;
#[cfg(feature = "migrations")]
use sqlx::migrate::Migrate as _;
use sqlx::{SqlitePool, sqlite::SqlitePoolOptions};

use crate::{
    DatabaseCapabilities, DatabaseCapability, DatabaseConfig, DatabaseEngine, DatabaseError,
    DatabaseFamily, DatabaseProvider, DatabaseTlsMode, DatabaseTransaction,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct SqliteProvider;

#[async_trait]
impl DatabaseProvider for SqliteProvider {
    fn id(&self) -> &'static str {
        "sqlite"
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        sqlite_capabilities()
    }

    async fn connect(
        &self,
        config: &DatabaseConfig,
    ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
        if !matches!(
            config.tls_mode,
            DatabaseTlsMode::DriverDefault | DatabaseTlsMode::Disabled
        ) {
            return Err(DatabaseError::UnsupportedTlsMode {
                provider: self.id(),
                mode: "TLS is unavailable for SQLite",
            });
        }
        let pool = SqlitePoolOptions::new()
            .max_connections(config.max_connections)
            .acquire_timeout(config.acquire_timeout())
            .connect(&config.url)
            .await
            .map_err(|source| DatabaseError::Provider {
                driver: self.id(),
                operation: "connect",
                source: Box::new(source),
            })?;
        Ok(Arc::new(SqliteDatabase { pool }))
    }
}

pub struct SqliteDatabase {
    pool: SqlitePool,
}

impl SqliteDatabase {
    /// Returns SQLx's pool for SQLite-specific APIs and direct SQL execution.
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}

#[async_trait]
impl DatabaseEngine for SqliteDatabase {
    fn provider_id(&self) -> &'static str {
        "sqlite"
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        sqlite_capabilities()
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

    /// SQLite provides serializable transactions, which satisfies every
    /// requested level except read-uncommitted. Read-uncommitted is rejected
    /// rather than silently upgraded because callers may rely on dirty reads
    /// being visible.
    async fn begin_transaction_with(
        &self,
        isolation: crate::TransactionIsolation,
    ) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
        match isolation {
            crate::TransactionIsolation::ReadUncommitted => {
                Err(DatabaseError::UnsupportedCapability {
                    driver: self.provider_id(),
                    capability: "read uncommitted isolation",
                })
            }
            crate::TransactionIsolation::ReadCommitted
            | crate::TransactionIsolation::RepeatableRead
            | crate::TransactionIsolation::Serializable => self.begin_transaction().await,
        }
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

fn sqlite_capabilities() -> DatabaseCapabilities {
    let capabilities = DatabaseCapabilities::new(DatabaseFamily::Relational)
        .with(DatabaseCapability::ConnectionPool)
        .with(DatabaseCapability::Transactions)
        .with(DatabaseCapability::Savepoints)
        .with(DatabaseCapability::Streaming)
        .with(DatabaseCapability::SchemaInspection);
    #[cfg(feature = "migrations")]
    let capabilities = capabilities.with(DatabaseCapability::Migrations);
    capabilities
}

/// Applies SQLx file migrations from a service-owned directory.
///
/// SQLx validates checksums for previously applied versions and takes its
/// provider-specific migration lock by default. Keep migration execution out
/// of normal service startup unless the deployment explicitly opts in.
#[cfg(feature = "migrations")]
pub async fn run_migrations(
    pool: &SqlitePool,
    source: impl AsRef<Path>,
) -> Result<(), DatabaseError> {
    let mut connection = pool
        .acquire()
        .await
        .map_err(|source| DatabaseError::Provider {
            driver: "sqlite",
            operation: "acquire migration connection",
            source: Box::new(source),
        })?;
    let mut guard = crate::migrations::MigrationConnectionGuard::new(&mut connection);
    let result = crate::migrations::run(guard.connection(), source, "sqlite").await;
    if result.is_ok() {
        guard.disarm();
    }
    result
}

#[cfg(feature = "migrations")]
pub async fn rollback_migrations(
    pool: &SqlitePool,
    source: impl AsRef<Path>,
    target: i64,
) -> Result<(), DatabaseError> {
    let mut connection = pool
        .acquire()
        .await
        .map_err(|source| DatabaseError::Provider {
            driver: "sqlite",
            operation: "acquire migration connection",
            source: Box::new(source),
        })?;
    let mut guard = crate::migrations::MigrationConnectionGuard::new(&mut connection);
    let result = crate::migrations::rollback(guard.connection(), source, target, "sqlite").await;
    if result.is_ok() {
        guard.disarm();
    }
    result
}

#[cfg(feature = "migrations")]
pub async fn migration_status(
    pool: &SqlitePool,
    source: impl AsRef<Path>,
) -> Result<Vec<crate::MigrationStatus>, DatabaseError> {
    let mut connection = pool
        .acquire()
        .await
        .map_err(|source| DatabaseError::Provider {
            driver: "sqlite",
            operation: "acquire migration connection",
            source: Box::new(source),
        })?;
    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|source| DatabaseError::Provider {
        driver: "sqlite",
        operation: "read migration status",
    source: Box::new(source),
    })?;
    let applied = if table_exists {
        connection
            .list_applied_migrations("_sqlx_migrations")
            .await
            .map_err(|source| DatabaseError::Provider {
                driver: "sqlite",
                operation: "read migration status",
                source: Box::new(source),
            })?
    } else {
        Vec::new()
    };
    crate::migrations::status(source, applied, "sqlite").await
}

/// Column metadata reported by SQLite.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColumnSchema {
    pub name: String,
    pub declared_type: String,
    pub nullable: bool,
    pub primary_key: bool,
}

/// Table metadata reported by SQLite.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TableSchema {
    pub columns: Vec<ColumnSchema>,
    pub indexes: Vec<String>,
}

/// Inspected schema keyed by table name.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Schema {
    pub tables: std::collections::BTreeMap<String, TableSchema>,
}

/// A column identified across two schemas.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColumnRef {
    pub table: String,
    pub column: String,
}

/// A column whose definition differs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColumnChange {
    pub table: String,
    pub column: String,
    pub expected: String,
    pub actual: String,
}

/// Read-only difference between an expected and an actual schema.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SchemaDiff {
    pub missing_tables: Vec<String>,
    pub extra_tables: Vec<String>,
    pub missing_columns: Vec<ColumnRef>,
    pub extra_columns: Vec<ColumnRef>,
    pub changed_columns: Vec<ColumnChange>,
}

impl SchemaDiff {
    pub fn is_empty(&self) -> bool {
        self.missing_tables.is_empty()
            && self.extra_tables.is_empty()
            && self.missing_columns.is_empty()
            && self.extra_columns.is_empty()
            && self.changed_columns.is_empty()
    }
}

fn column_signature(column: &ColumnSchema) -> String {
    format!(
        "{} {}{}{}",
        column.name,
        column.declared_type,
        if column.nullable { "" } else { " NOT NULL" },
        if column.primary_key {
            " PRIMARY KEY"
        } else {
            ""
        }
    )
}

/// Inspects user tables (`sqlite_*` and `_sqlx_migrations` are excluded).
pub async fn inspect_schema(pool: &SqlitePool) -> Result<Schema, DatabaseError> {
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != '_sqlx_migrations' ORDER BY name",
    )
    .fetch_all(pool)
    .await
    .map_err(|source| DatabaseError::Provider {
        driver: "sqlite",
        operation: "list schema tables",
    source: Box::new(source),
    })?;
    let mut schema = Schema::default();
    for name in names {
        let quoted = format!("\"{}\"", name.replace('"', "\"\""));
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!("PRAGMA table_info({quoted})")))
            .fetch_all(pool)
            .await
            .map_err(|source| DatabaseError::Provider {
                driver: "sqlite",
                operation: "inspect table columns",
                source: Box::new(source),
            })?;
        let mut columns = Vec::with_capacity(rows.len());
        for row in rows {
            use sqlx::Row;
            let name: String = row
                .try_get("name")
                .map_err(|source| DatabaseError::Provider {
                    driver: "sqlite",
                    operation: "read column name",
                    source: Box::new(source),
                })?;
            let declared_type: String =
                row.try_get("type")
                    .map_err(|source| DatabaseError::Provider {
                        driver: "sqlite",
                        operation: "read column type",
                        source: Box::new(source),
                    })?;
            let notnull: i64 =
                row.try_get("notnull")
                    .map_err(|source| DatabaseError::Provider {
                        driver: "sqlite",
                        operation: "read column nullability",
                        source: Box::new(source),
                    })?;
            let primary_key: i64 = row
                .try_get("pk")
                .map_err(|source| DatabaseError::Provider {
                    driver: "sqlite",
                    operation: "read column primary key",
                    source: Box::new(source),
                })?;
            columns.push(ColumnSchema {
                name,
                declared_type,
                nullable: notnull == 0 && primary_key == 0,
                primary_key: primary_key > 0,
            });
        }
        let index_rows = sqlx::query(sqlx::AssertSqlSafe(format!("PRAGMA index_list({quoted})")))
            .fetch_all(pool)
            .await
            .map_err(|source| DatabaseError::Provider {
                driver: "sqlite",
                operation: "inspect table indexes",
                source: Box::new(source),
            })?;
        let mut indexes = Vec::with_capacity(index_rows.len());
        for row in &index_rows {
            use sqlx::Row;
            indexes.push(row.try_get::<String, _>("name").map_err(|source| {
                DatabaseError::Provider {
                    driver: "sqlite",
                    operation: "read index name",
                    source: Box::new(source),
                }
            })?);
        }
        schema.tables.insert(name, TableSchema { columns, indexes });
    }
    Ok(schema)
}

/// Compares an expected schema with an inspected one. Never mutates either.
pub fn diff_schemas(expected: &Schema, actual: &Schema) -> SchemaDiff {
    let mut diff = SchemaDiff::default();
    for (name, expected_table) in &expected.tables {
        let Some(actual_table) = actual.tables.get(name) else {
            diff.missing_tables.push(name.clone());
            continue;
        };
        for column in &expected_table.columns {
            match actual_table
                .columns
                .iter()
                .find(|candidate| candidate.name == column.name)
            {
                None => diff.missing_columns.push(ColumnRef {
                    table: name.clone(),
                    column: column.name.clone(),
                }),
                Some(actual_column) => {
                    if actual_column != column {
                        diff.changed_columns.push(ColumnChange {
                            table: name.clone(),
                            column: column.name.clone(),
                            expected: column_signature(column),
                            actual: column_signature(actual_column),
                        });
                    }
                }
            }
        }
        for column in &actual_table.columns {
            if !expected_table
                .columns
                .iter()
                .any(|candidate| candidate.name == column.name)
            {
                diff.extra_columns.push(ColumnRef {
                    table: name.clone(),
                    column: column.name.clone(),
                });
            }
        }
    }
    for name in actual.tables.keys() {
        if !expected.tables.contains_key(name) {
            diff.extra_tables.push(name.clone());
        }
    }
    diff
}
