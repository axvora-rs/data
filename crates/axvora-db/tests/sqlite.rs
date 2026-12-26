#![cfg(feature = "sqlite")]

mod common;

use axvora_db::{
    DatabaseConfig, DatabaseId, ProviderRegistry,
    sqlite::{SqliteDatabase, SqliteProvider},
};
use common::TemporaryDatabase;

#[tokio::test]
async fn sqlite_provider_executes_and_rolls_back_on_one_connection()
-> Result<(), Box<dyn std::error::Error>> {
    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;

    let file = TemporaryDatabase::new()?;
    let mut config = DatabaseConfig::new(DatabaseId::new("users")?, file.url())?;
    config.max_connections = 1;

    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::sqlite::SqliteDatabase>()
        .ok_or("provider returned an unexpected native handle")?;

    sqlx::query("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .execute(database.pool())
        .await?;

    let mut transaction = database.pool().begin().await?;
    sqlx::query("INSERT INTO users (id, name) VALUES (?, ?)")
        .bind(1_i64)
        .bind("Ada")
        .execute(&mut *transaction)
        .await?;
    transaction.rollback().await?;

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(database.pool())
        .await?;
    assert_eq!(count, 0);
    assert!(file.path().exists());

    engine.shutdown().await;
    let reopened = registry.connect(&config).await?;
    let reopened_database = reopened
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .ok_or("provider returned an unexpected native handle after reopening")?;
    let persisted_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(reopened_database.pool())
        .await?;
    assert_eq!(persisted_count, 0);
    reopened.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn provider_neutral_transaction_rolls_back_on_its_bound_connection()
-> Result<(), Box<dyn std::error::Error>> {
    use sqlx::SqliteConnection;

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("transaction-test")?, file.url())?;
    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let engine = registry.connect(&config).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .ok_or("unexpected SQLite native handle")?;
    sqlx::query("CREATE TABLE transaction_probe (value INTEGER NOT NULL)")
        .execute(database.pool())
        .await?;

    let handle = axvora_db::DatabaseHandle::new(engine.clone());
    let mut transaction = handle.begin_transaction().await?;
    let connection = transaction
        .native_connection()
        .downcast_mut::<SqliteConnection>()
        .ok_or("unexpected SQLite transaction connection")?;
    sqlx::query("INSERT INTO transaction_probe (value) VALUES (1)")
        .execute(connection)
        .await?;
    transaction.rollback().await?;

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM transaction_probe")
        .fetch_one(database.pool())
        .await?;
    assert_eq!(count, 0);

    let mut transaction = handle.begin_transaction().await?;
    let connection = transaction
        .native_connection()
        .downcast_mut::<SqliteConnection>()
        .ok_or("unexpected SQLite transaction connection")?;
    sqlx::query("INSERT INTO transaction_probe (value) VALUES (2)")
        .execute(connection)
        .await?;
    transaction.commit().await?;

    let value: i64 = sqlx::query_scalar("SELECT value FROM transaction_probe")
        .fetch_one(database.pool())
        .await?;
    assert_eq!(value, 2);
    engine.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn sqlite_rejects_tls_modes_it_cannot_provide() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{DatabaseError, DatabaseTlsMode};

    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let file = TemporaryDatabase::new()?;
    let mut config = DatabaseConfig::new(DatabaseId::new("local")?, file.url())?;
    config.tls_mode = DatabaseTlsMode::Require;

    assert!(matches!(
        registry.connect(&config).await,
        Err(DatabaseError::UnsupportedTlsMode {
            provider: "sqlite",
            ..
        })
    ));
    Ok(())
}

#[tokio::test]
async fn savepoints_keep_outer_work_and_discard_inner_work()
-> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::DatabaseError;
    use sqlx::SqliteConnection;

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("savepoints")?, file.url())?;
    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let engine = registry.connect(&config).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .ok_or("unexpected SQLite native handle")?;
    sqlx::query("CREATE TABLE savepoint_probe (value INTEGER NOT NULL)")
        .execute(database.pool())
        .await?;

    let handle = axvora_db::DatabaseHandle::new(engine.clone());
    let mut transaction = handle.begin_transaction().await?;
    let connection = transaction
        .native_connection()
        .downcast_mut::<SqliteConnection>()
        .ok_or("unexpected SQLite transaction connection")?;
    sqlx::query("INSERT INTO savepoint_probe (value) VALUES (1)")
        .execute(connection)
        .await?;

    transaction.savepoint("outer_step").await?;
    let connection = transaction
        .native_connection()
        .downcast_mut::<SqliteConnection>()
        .ok_or("unexpected SQLite transaction connection")?;
    sqlx::query("INSERT INTO savepoint_probe (value) VALUES (2)")
        .execute(connection)
        .await?;
    transaction.rollback_to_savepoint("outer_step").await?;
    let connection = transaction
        .native_connection()
        .downcast_mut::<SqliteConnection>()
        .ok_or("unexpected SQLite transaction connection")?;
    sqlx::query("INSERT INTO savepoint_probe (value) VALUES (3)")
        .execute(connection)
        .await?;
    transaction.release_savepoint("outer_step").await?;
    transaction.commit().await?;

    let values: Vec<i64> = sqlx::query_scalar("SELECT value FROM savepoint_probe ORDER BY value")
        .fetch_all(database.pool())
        .await?;
    assert_eq!(values, vec![1, 3]);

    let mut transaction = handle.begin_transaction().await?;
    assert!(matches!(
        transaction.savepoint("bad name; DROP TABLE users").await,
        Err(DatabaseError::InvalidSavepointName)
    ));
    assert!(matches!(
        transaction.savepoint("").await,
        Err(DatabaseError::InvalidSavepointName)
    ));
    transaction.rollback().await?;

    engine.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn sqlite_honors_serializable_isolation_and_rejects_dirty_reads()
-> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{DatabaseError, TransactionIsolation};

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("isolation")?, file.url())?;
    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let engine = registry.connect(&config).await?;

    for isolation in [
        TransactionIsolation::ReadCommitted,
        TransactionIsolation::RepeatableRead,
        TransactionIsolation::Serializable,
    ] {
        let transaction = engine.begin_transaction_with(isolation).await?;
        transaction.rollback().await?;
    }
    assert!(matches!(
        engine
            .begin_transaction_with(TransactionIsolation::ReadUncommitted)
            .await,
        Err(DatabaseError::UnsupportedCapability {
            driver: "sqlite",
            capability: "read uncommitted isolation",
        })
    ));
    engine.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn schema_inspection_and_diff_report_real_sqlite_structure()
-> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::sqlite::{ColumnSchema, Schema, TableSchema, diff_schemas, inspect_schema};

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("schema")?, file.url())?;
    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let engine = registry.connect(&config).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .ok_or("unexpected SQLite native handle")?;

    sqlx::query("CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL, nickname TEXT)")
        .execute(database.pool())
        .await?;
    sqlx::query("CREATE INDEX users_email ON users (email)")
        .execute(database.pool())
        .await?;

    let actual = inspect_schema(database.pool()).await?;
    let users = actual.tables.get("users").ok_or("missing users table")?;
    assert_eq!(users.columns.len(), 3);
    let id = users
        .columns
        .iter()
        .find(|column| column.name == "id")
        .ok_or("missing id")?;
    assert!(id.primary_key);
    let email = users
        .columns
        .iter()
        .find(|column| column.name == "email")
        .ok_or("missing email")?;
    assert!(!email.nullable);
    let nickname = users
        .columns
        .iter()
        .find(|column| column.name == "nickname")
        .ok_or("missing nickname")?;
    assert!(nickname.nullable);
    assert!(users.indexes.iter().any(|index| index == "users_email"));

    let mut expected = Schema::default();
    expected.tables.insert(
        "users".to_owned(),
        TableSchema {
            columns: vec![
                ColumnSchema {
                    name: "id".to_owned(),
                    declared_type: "INTEGER".to_owned(),
                    nullable: false,
                    primary_key: true,
                },
                ColumnSchema {
                    name: "email".to_owned(),
                    declared_type: "TEXT".to_owned(),
                    nullable: false,
                    primary_key: false,
                },
                ColumnSchema {
                    name: "nickname".to_owned(),
                    declared_type: "TEXT".to_owned(),
                    nullable: true,
                    primary_key: false,
                },
                ColumnSchema {
                    name: "created_at".to_owned(),
                    declared_type: "TEXT".to_owned(),
                    nullable: false,
                    primary_key: false,
                },
            ],
            indexes: vec![],
        },
    );
    expected
        .tables
        .insert("orders".to_owned(), TableSchema::default());

    let diff = diff_schemas(&expected, &actual);
    assert!(!diff.is_empty());
    assert_eq!(diff.missing_tables, vec!["orders".to_owned()]);
    assert!(diff.extra_tables.is_empty());
    assert_eq!(diff.missing_columns.len(), 1);
    assert_eq!(diff.missing_columns[0].column, "created_at");
    assert!(diff.changed_columns.is_empty());
    assert!(diff_schemas(&actual, &actual).is_empty());

    engine.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn sqlite_busy_on_write_is_lock_wait_and_retryable_before_commit()
-> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::DatabaseError;

    let file = TemporaryDatabase::new()?;
    let mut config = DatabaseConfig::new(DatabaseId::new("busy-probe")?, file.url())?;
    config.max_connections = 2;
    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let engine = registry.connect(&config).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .ok_or("unexpected SQLite native handle")?;
    let pool = database.pool();
    sqlx::query("CREATE TABLE busy_probe (value INTEGER NOT NULL)")
        .execute(pool)
        .await?;

    // Hold an exclusive write lock on a dedicated connection, then try a
    // write from the pool with no busy timeout: SQLite must report busy
    // (primary code 5) or locked (6), classified as LockWaitTimeout.
    let mut holder = pool.acquire().await?;
    sqlx::query("BEGIN EXCLUSIVE").execute(&mut *holder).await?;
    let mut writer = pool.acquire().await?;
    sqlx::query("PRAGMA busy_timeout = 0")
        .execute(&mut *writer)
        .await?;
    let write_result = sqlx::query("INSERT INTO busy_probe (value) VALUES (1)")
        .execute(&mut *writer)
        .await;
    let sqlx_err = match write_result {
        Ok(_) => return Err("write under exclusive lock unexpectedly succeeded".into()),
        Err(error) => error,
    };
    sqlx::query("ROLLBACK").execute(&mut *holder).await.ok();
    drop(holder);
    drop(writer);
    let classified = DatabaseError::classify_provider_error("sqlite", "execute", sqlx_err);
    assert!(
        matches!(classified, DatabaseError::LockWaitTimeout { .. }),
        "unexpected classification: {classified:?}"
    );
    assert!(classified.is_retryable());
    assert!(std::error::Error::source(&classified).is_some());

    engine.shutdown().await;
    Ok(())
}
