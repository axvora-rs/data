#![cfg(feature = "sqlite")]

//! Executable disaster-recovery drill for the SQLite provider.
//!
//! Each test walks the real path an operator would take: write tenant-scoped
//! rows through the provider handle, take a consistent backup, lose or corrupt
//! the live database, restore, and verify both the rows and the schema version.
//! Failure paths (missing backup, corrupt backup, restore over a live handle)
//! are asserted to fail closed without damaging the source or the live data.

use std::path::Path;

use axvora_db::{
    DatabaseConfig, DatabaseHandle, DatabaseId, ProviderRegistry,
    sqlite::{SqliteDatabase, SqliteProvider, backup_to, restore_to},
};
use sqlx::SqlitePool;

const SCHEMA_VERSION: i64 = 3;

/// Creates the drill schema: tenant-scoped rows plus a version marker.
async fn create_schema(pool: &SqlitePool) -> Result<(), Box<dyn std::error::Error>> {
    sqlx::query(
        "CREATE TABLE records (
            tenant_id TEXT NOT NULL,
            id INTEGER NOT NULL,
            payload TEXT NOT NULL,
            PRIMARY KEY (tenant_id, id)
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query("CREATE TABLE schema_versions (version INTEGER NOT NULL PRIMARY KEY)")
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO schema_versions (version) VALUES (?)")
        .bind(SCHEMA_VERSION)
        .execute(pool)
        .await?;
    // Mirror the version into SQLite's own header field so a restore can be
    // checked without any application table.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "PRAGMA user_version = {SCHEMA_VERSION}"
    )))
    .execute(pool)
    .await?;
    Ok(())
}

/// Writes rows for two tenants through a real provider transaction.
async fn seed_tenants(handle: &DatabaseHandle) -> Result<(), Box<dyn std::error::Error>> {
    let mut transaction = handle.begin_transaction().await?;
    let connection = transaction
        .native_connection()
        .downcast_mut::<sqlx::SqliteConnection>()
        .ok_or("unexpected SQLite transaction connection")?;
    for (tenant, rows) in [
        ("tenant-a", &["alpha", "beta"][..]),
        ("tenant-b", &["gamma"][..]),
    ] {
        for (id, payload) in rows.iter().copied().enumerate() {
            sqlx::query("INSERT INTO records (tenant_id, id, payload) VALUES (?, ?, ?)")
                .bind(tenant)
                .bind(id as i64)
                .bind(payload)
                .execute(&mut *connection)
                .await?;
        }
    }
    transaction.commit().await?;
    Ok(())
}

async fn tenant_payloads(pool: &SqlitePool, tenant: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT payload FROM records WHERE tenant_id = ? ORDER BY id")
        .bind(tenant)
        .fetch_all(pool)
        .await
}

async fn schema_version(pool: &SqlitePool) -> Result<(i64, i64), Box<dyn std::error::Error>> {
    let header: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(pool)
        .await?;
    let recorded: i64 = sqlx::query_scalar("SELECT MAX(version) FROM schema_versions")
        .fetch_one(pool)
        .await?;
    Ok((header, recorded))
}

async fn assert_drill_data_intact(pool: &SqlitePool) -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(tenant_payloads(pool, "tenant-a").await?, ["alpha", "beta"]);
    assert_eq!(tenant_payloads(pool, "tenant-b").await?, ["gamma"]);
    // No tenant bleed: the union is exactly the seeded rows.
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM records")
        .fetch_one(pool)
        .await?;
    assert_eq!(total, 3);
    assert_eq!(
        schema_version(pool).await?,
        (SCHEMA_VERSION, SCHEMA_VERSION)
    );
    Ok(())
}

async fn open_provider(
    registry: &ProviderRegistry,
    url: String,
) -> Result<(DatabaseHandle, DatabaseConfig), Box<dyn std::error::Error>> {
    let mut config = DatabaseConfig::new(DatabaseId::new("recovery-drill")?, url)?;
    config.max_connections = 1;
    let engine = registry.connect(&config).await?;
    Ok((DatabaseHandle::new(engine), config))
}

fn pool_of(handle: &DatabaseHandle) -> Result<&SqlitePool, Box<dyn std::error::Error>> {
    handle
        .engine()
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .map(SqliteDatabase::pool)
        .ok_or_else(|| "unexpected SQLite native handle".into())
}

#[tokio::test]
async fn drill_restores_backup_after_corruption_with_tenant_data_and_schema_version()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let live_path = directory.path().join("live.db");
    let backup_path = directory.path().join("backup.db");
    let restored_path = directory.path().join("restored.db");

    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let (handle, _config) = open_provider(
        &registry,
        format!("sqlite://{}?mode=rwc", live_path.display()),
    )
    .await?;
    create_schema(pool_of(&handle)?).await?;
    seed_tenants(&handle).await?;
    assert_drill_data_intact(pool_of(&handle)?).await?;

    // 1. Take a consistent backup while the live handle is open.
    backup_to(pool_of(&handle)?, &backup_path).await?;
    assert!(backup_path.exists());

    // 2. Simulate disaster: drop every application table, then corrupt the
    //    live file on disk after closing it.
    sqlx::query("DROP TABLE records")
        .execute(pool_of(&handle)?)
        .await?;
    sqlx::query("DROP TABLE schema_versions")
        .execute(pool_of(&handle)?)
        .await?;
    handle.engine().shutdown().await;
    std::fs::write(&live_path, b"corrupted beyond recovery")?;

    // The live file can no longer serve queries after corruption.
    let poisoned =
        SqlitePool::connect(&format!("sqlite://{}?mode=ro", live_path.display())).await?;
    assert!(
        sqlx::query("SELECT COUNT(*) FROM sqlite_master")
            .execute(&poisoned)
            .await
            .is_err()
    );
    poisoned.close().await;

    // 3. Restore into a fresh path and verify data and schema version.
    restore_to(&backup_path, &restored_path).await?;
    let (restored, _) = open_provider(
        &registry,
        format!("sqlite://{}?mode=rwc", restored_path.display()),
    )
    .await?;
    assert_drill_data_intact(pool_of(&restored)?).await?;
    restored.engine().shutdown().await;
    Ok(())
}

#[tokio::test]
async fn drill_refuses_missing_and_corrupt_backups_without_leaving_output()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let live_path = directory.path().join("live.db");
    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let (handle, _config) = open_provider(
        &registry,
        format!("sqlite://{}?mode=rwc", live_path.display()),
    )
    .await?;
    create_schema(pool_of(&handle)?).await?;
    seed_tenants(&handle).await?;

    // Missing backup: the source does not exist.
    let missing = directory.path().join("missing.db");
    let missing_output = directory.path().join("missing-out.db");
    assert!(restore_to(&missing, &missing_output).await.is_err());
    assert!(!missing_output.exists());

    // Corrupt backup: source exists but is not a SQLite database.
    let corrupt = directory.path().join("corrupt.db");
    std::fs::write(&corrupt, b"this is not a sqlite database")?;
    let corrupt_output = directory.path().join("corrupt-out.db");
    assert!(restore_to(&corrupt, &corrupt_output).await.is_err());
    assert!(!corrupt_output.exists());

    // A second backup to the same destination is refused, not overwritten.
    let backup_path = directory.path().join("backup.db");
    backup_to(pool_of(&handle)?, &backup_path).await?;
    assert!(backup_to(pool_of(&handle)?, &backup_path).await.is_err());

    // The live handle is untouched by all failed recovery attempts.
    assert_drill_data_intact(pool_of(&handle)?).await?;
    handle.engine().shutdown().await;
    Ok(())
}

#[tokio::test]
async fn drill_refuses_restore_into_live_handle_and_keeps_live_data()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let live_path = directory.path().join("live.db");
    let backup_path = directory.path().join("backup.db");

    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let (handle, _config) = open_provider(
        &registry,
        format!("sqlite://{}?mode=rwc", live_path.display()),
    )
    .await?;
    create_schema(pool_of(&handle)?).await?;
    seed_tenants(&handle).await?;
    backup_to(pool_of(&handle)?, &backup_path).await?;

    // Restoring over the still-open live database must fail closed.
    assert!(restore_to(&backup_path, &live_path).await.is_err());
    assert_drill_data_intact(pool_of(&handle)?).await?;

    // And the backup itself remains a valid, restorable artifact afterwards.
    let restored_path = directory.path().join("restored.db");
    restore_to(&backup_path, &restored_path).await?;
    assert!(Path::new(&restored_path).exists());
    handle.engine().shutdown().await;
    Ok(())
}
