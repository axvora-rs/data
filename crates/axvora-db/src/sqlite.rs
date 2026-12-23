//! Optional SQLite provider backed by SQLx 0.9.

use std::{
    any::Any,
    fs::{self, OpenOptions},
    path::Path,
    sync::Arc,
};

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

/// Writes a consistent SQLite backup to a new path using `VACUUM INTO`.
///
/// The destination must not exist. The finished file is reopened read-only and
/// checked with `PRAGMA integrity_check`; a partial or corrupt output is
/// removed instead of being reported as a usable backup.
pub async fn backup_to(pool: &SqlitePool, destination: &Path) -> Result<(), DatabaseError> {
    ensure_new_path(destination, "create SQLite backup")?;
    let destination_text = destination.to_str().ok_or_else(|| {
        provider_io_error(
            "create SQLite backup",
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "backup path must be valid UTF-8",
            ),
        )
    })?;
    let result = sqlx::query("VACUUM INTO ?")
        .bind(destination_text)
        .execute(pool)
        .await;
    if let Err(source) = result {
        let _ = fs::remove_file(destination);
        return Err(DatabaseError::Provider {
            driver: "sqlite",
            operation: "create SQLite backup",
            source: Box::new(source),
        });
    }
    if let Err(error) = verify_sqlite_file(destination, "verify SQLite backup").await {
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    Ok(())
}

/// Restores a verified backup into a new database path.
///
/// The destination must not exist, so a restore never overwrites a live
/// database or its sidecar files. The copied database is integrity-checked
/// before this function returns; on failure the partial destination is
/// removed.
pub async fn restore_to(source: &Path, destination: &Path) -> Result<(), DatabaseError> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|error| provider_io_error("read SQLite backup", error))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(provider_io_error(
            "read SQLite backup",
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "backup must be a regular file",
            ),
        ));
    }
    ensure_new_path(destination, "restore SQLite backup")?;
    verify_sqlite_file(source, "verify SQLite backup").await?;

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options
        .open(destination)
        .map_err(|error| provider_io_error("restore SQLite backup", error))?;
    let result = (|| {
        let mut input = fs::File::open(source)
            .map_err(|error| provider_io_error("read SQLite backup", error))?;
        std::io::copy(&mut input, &mut output)
            .map_err(|error| provider_io_error("restore SQLite backup", error))?;
        output
            .sync_all()
            .map_err(|error| provider_io_error("restore SQLite backup", error))
    })();
    drop(output);
    if let Err(error) = result {
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    if let Err(error) = verify_sqlite_file(destination, "verify restored SQLite database").await {
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    Ok(())
}

fn ensure_new_path(path: &Path, operation: &'static str) -> Result<(), DatabaseError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(provider_io_error(
            operation,
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "destination already exists; refusing to overwrite",
            ),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(provider_io_error(operation, error)),
    }
}

async fn verify_sqlite_file(path: &Path, operation: &'static str) -> Result<(), DatabaseError> {
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .read_only(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .map_err(|source| DatabaseError::Provider {
            driver: "sqlite",
            operation,
            source: Box::new(source),
        })?;
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&pool)
        .await
        .map_err(|source| DatabaseError::Provider {
            driver: "sqlite",
            operation,
            source: Box::new(source),
        })?;
    pool.close().await;
    if integrity != "ok" {
        return Err(DatabaseError::InvalidConfig(
            "SQLite integrity check did not return ok",
        ));
    }
    Ok(())
}

fn provider_io_error(operation: &'static str, error: std::io::Error) -> DatabaseError {
    DatabaseError::Provider {
        driver: "sqlite",
        operation,
        source: Box::new(error),
    }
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

#[cfg(test)]
mod tests {
    use sqlx::{SqlitePool, sqlite::SqlitePoolOptions};

    use super::{backup_to, restore_to};

    async fn open_pool(path: &std::path::Path) -> Result<SqlitePool, Box<dyn std::error::Error>> {
        Ok(SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&format!("sqlite://{}?mode=rwc", path.display()))
            .await?)
    }

    #[tokio::test]
    async fn backup_and_restore_round_trip_preserves_rows_and_refuses_overwrite()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let live = directory.path().join("live.db");
        let pool = open_pool(&live).await?;
        sqlx::query("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
            .execute(&pool)
            .await?;
        sqlx::query("INSERT INTO items (name) VALUES ('alpha')")
            .execute(&pool)
            .await?;

        let backup = directory.path().join("backup.db");
        backup_to(&pool, &backup).await?;
        sqlx::query("DROP TABLE items").execute(&pool).await?;
        pool.close().await;

        let restored = directory.path().join("restored.db");
        restore_to(&backup, &restored).await?;
        let restored_pool = open_pool(&restored).await?;
        let name: String = sqlx::query_scalar("SELECT name FROM items")
            .fetch_one(&restored_pool)
            .await?;
        assert_eq!(name, "alpha");
        restored_pool.close().await;

        assert!(restore_to(&backup, &restored).await.is_err());
        let corrupt = directory.path().join("corrupt.db");
        std::fs::write(&corrupt, b"not a sqlite database")?;
        let output = directory.path().join("corrupt-out.db");
        assert!(restore_to(&corrupt, &output).await.is_err());
        assert!(!output.exists());
        Ok(())
    }
}
