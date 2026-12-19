#![cfg(all(feature = "migrations", feature = "sqlite"))]

mod common;

use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use axvora_db::sqlite::{
    SqliteDatabase, SqliteProvider, migration_status, rollback_migrations, run_migrations,
};
use axvora_db::{DatabaseConfig, DatabaseId, DatabaseProvider, MigrationState};
use common::TemporaryDatabase;

static NEXT_MIGRATION_DIRECTORY: AtomicU64 = AtomicU64::new(0);

#[tokio::test]
async fn sqlite_migrations_apply_and_are_idempotent() -> Result<(), Box<dyn std::error::Error>> {
    let directory = unique_migrations_directory();
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("1_create_users.sql"),
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);",
    )?;

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("migration-test")?, file.url())?;
    let engine = SqliteProvider.connect(&config).await?;
    let pool = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .map(SqliteDatabase::pool)
        .ok_or("unexpected SQLite native handle")?;

    let before = migration_status(pool, &directory).await?;
    assert_eq!(before[0].state, MigrationState::Pending);
    run_migrations(pool, &directory).await?;
    run_migrations(pool, &directory).await?;
    let after = migration_status(pool, &directory).await?;
    assert!(file.path().exists());
    engine.shutdown().await;

    let reopened = SqliteProvider.connect(&config).await?;
    let reopened_pool = reopened
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .map(SqliteDatabase::pool)
        .ok_or("unexpected SQLite native handle after reopening")?;
    let persisted = migration_status(reopened_pool, &directory).await?;
    assert_eq!(persisted[0].state, MigrationState::Applied);
    fs::write(
        directory.join("1_create_users.sql"),
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, active BOOLEAN);",
    )?;
    let drifted = migration_status(reopened_pool, &directory).await?;
    fs::remove_file(directory.join("1_create_users.sql"))?;
    let missing = migration_status(reopened_pool, &directory).await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(reopened_pool)
        .await?;

    reopened.shutdown().await;
    fs::remove_dir_all(directory)?;
    assert_eq!(count, 1);
    assert_eq!(after[0].state, MigrationState::Applied);
    assert_eq!(drifted[0].state, MigrationState::ChecksumMismatch);
    assert_eq!(missing[0].state, MigrationState::MissingLocalFile);
    Ok(())
}

#[tokio::test]
async fn reversible_migrations_can_be_rolled_back_to_an_applied_version()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = unique_migrations_directory();
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("1_create_users.up.sql"),
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);",
    )?;
    fs::write(
        directory.join("1_create_users.down.sql"),
        "DROP TABLE users;",
    )?;
    fs::write(
        directory.join("2_add_active.up.sql"),
        "ALTER TABLE users ADD COLUMN active BOOLEAN NOT NULL DEFAULT TRUE;",
    )?;
    fs::write(
        directory.join("2_add_active.down.sql"),
        "ALTER TABLE users DROP COLUMN active;",
    )?;

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("migration-rollback")?, file.url())?;
    let engine = SqliteProvider.connect(&config).await?;
    let pool = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .map(SqliteDatabase::pool)
        .ok_or("unexpected SQLite native handle")?;
    run_migrations(pool, &directory).await?;
    let applied = migration_status(pool, &directory).await?;
    assert!(applied.iter().all(|migration| migration.reversible));

    rollback_migrations(pool, &directory, 1).await?;
    let statuses = migration_status(pool, &directory).await?;
    let users_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'users')",
    )
    .fetch_one(pool)
    .await?;
    let active_column_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('users') WHERE name = 'active')",
    )
    .fetch_one(pool)
    .await?;

    engine.shutdown().await;
    fs::remove_dir_all(directory)?;
    assert_eq!(statuses[0].state, MigrationState::Applied);
    assert_eq!(statuses[1].state, MigrationState::Pending);
    assert!(users_exists);
    assert!(!active_column_exists);
    Ok(())
}

#[tokio::test]
async fn rollback_validates_every_down_migration_before_executing_any()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = unique_migrations_directory();
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("1_create_first.up.sql"),
        "CREATE TABLE first_table (id INTEGER PRIMARY KEY);",
    )?;
    fs::write(
        directory.join("1_create_first.down.sql"),
        "DROP TABLE first_table;",
    )?;
    fs::write(
        directory.join("2_create_second.sql"),
        "CREATE TABLE second_table (id INTEGER PRIMARY KEY);",
    )?;

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("migration-rollback-preflight")?, file.url())?;
    let engine = SqliteProvider.connect(&config).await?;
    let pool = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .map(SqliteDatabase::pool)
        .ok_or("unexpected SQLite native handle")?;
    run_migrations(pool, &directory).await?;

    assert!(matches!(
        rollback_migrations(pool, &directory, 0).await,
        Err(axvora_db::DatabaseError::MigrationNotReversible { version: 2 })
    ));
    let first_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'first_table')",
    )
    .fetch_one(pool)
    .await?;
    let second_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'second_table')",
    )
    .fetch_one(pool)
    .await?;
    let applied_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(pool)
        .await?;

    engine.shutdown().await;
    fs::remove_dir_all(directory)?;
    assert!(first_exists);
    assert!(second_exists);
    assert_eq!(applied_count, 2);
    Ok(())
}

#[tokio::test]
async fn rollback_requires_a_matching_down_migration_description()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = unique_migrations_directory();
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("1_create_users.up.sql"),
        "CREATE TABLE users (id INTEGER PRIMARY KEY);",
    )?;
    fs::write(
        directory.join("1_drop_other_table.down.sql"),
        "DROP TABLE users;",
    )?;

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("migration-rollback-pair")?, file.url())?;
    let engine = SqliteProvider.connect(&config).await?;
    let pool = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .map(SqliteDatabase::pool)
        .ok_or("unexpected SQLite native handle")?;
    run_migrations(pool, &directory).await?;
    let statuses = migration_status(pool, &directory).await?;
    assert!(!statuses[0].reversible);
    assert!(matches!(
        rollback_migrations(pool, &directory, 0).await,
        Err(axvora_db::DatabaseError::MigrationNotReversible { version: 1 })
    ));
    let users_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'users')",
    )
    .fetch_one(pool)
    .await?;

    engine.shutdown().await;
    fs::remove_dir_all(directory)?;
    assert!(users_exists);
    Ok(())
}

#[tokio::test]
async fn migration_status_rejects_duplicate_or_orphaned_versions()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = unique_migrations_directory();
    fs::create_dir_all(&directory)?;
    fs::write(directory.join("1_create_users.sql"), "SELECT 1;")?;
    fs::write(directory.join("1_create_orders.sql"), "SELECT 1;")?;

    let file = TemporaryDatabase::new()?;
    let config = DatabaseConfig::new(DatabaseId::new("migration-source-validation")?, file.url())?;
    let engine = SqliteProvider.connect(&config).await?;
    let pool = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .map(SqliteDatabase::pool)
        .ok_or("unexpected SQLite native handle")?;
    assert!(matches!(
        migration_status(pool, &directory).await,
        Err(axvora_db::DatabaseError::MigrationSourceInvalid {
            driver: "sqlite",
            version: 1,
        })
    ));

    fs::remove_file(directory.join("1_create_orders.sql"))?;
    fs::write(directory.join("2_missing_up.down.sql"), "SELECT 1;")?;
    assert!(matches!(
        migration_status(pool, &directory).await,
        Err(axvora_db::DatabaseError::MigrationSourceInvalid {
            driver: "sqlite",
            version: 2,
        })
    ));

    engine.shutdown().await;
    fs::remove_dir_all(directory)?;
    Ok(())
}

fn unique_migrations_directory() -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT_MIGRATION_DIRECTORY.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "axvora-migrations-{}-{nonce}-{sequence}",
        std::process::id()
    ))
}
