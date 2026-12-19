#![cfg(any(feature = "postgres", feature = "mysql"))]

#[cfg(feature = "migrations")]
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use axvora_db::{DatabaseConfig, DatabaseId, DatabaseTlsMode};

#[cfg(feature = "migrations")]
static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "migrations")]
fn unique_migrations_dir(prefix: &str) -> PathBuf {
    let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("axvora-{prefix}-{}-{id}", std::process::id()))
}

#[cfg(feature = "postgres")]
fn postgres_url() -> String {
    std::env::var("AXVORA_TEST_POSTGRES_URL").unwrap_or_else(|_| {
        "postgres://axvora_test:axvora_test_password@127.0.0.1:5432/axvora_test".to_owned()
    })
}

#[cfg(feature = "mysql")]
fn mysql_url() -> String {
    std::env::var("AXVORA_TEST_MYSQL_URL").unwrap_or_else(|_| {
        "mysql://axvora_test:axvora_test_password@127.0.0.1:3306/axvora_test".to_owned()
    })
}

#[cfg(feature = "mysql")]
fn mysql_test_tls_mode() -> DatabaseTlsMode {
    match std::env::var("AXVORA_TEST_MYSQL_TLS").as_deref() {
        Ok("required") => DatabaseTlsMode::Require,
        _ => DatabaseTlsMode::Disabled,
    }
}

#[cfg(feature = "mysql")]
fn mariadb_url() -> String {
    std::env::var("AXVORA_TEST_MARIADB_URL").unwrap_or_else(|_| {
        "mariadb://axvora_test:axvora_test_password@127.0.0.1:3307/axvora_test".to_owned()
    })
}

// ---------------------------------------------------------------------------
// PostgreSQL tests
// ---------------------------------------------------------------------------

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires real PostgreSQL server"]
async fn postgres_native_transaction_rolls_back() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{ProviderRegistry, postgres::PostgresProvider};
    use sqlx::Connection;

    let url = postgres_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("pg-test-rollback")?, url)?;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let mut registry = ProviderRegistry::new();
    registry.register(PostgresProvider)?;
    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::postgres::PostgresDatabase>()
        .ok_or("unexpected PostgreSQL provider engine")?;

    let mut connection = database.pool().acquire().await?;
    sqlx::query("CREATE TEMP TABLE axvora_pg_probe (value BIGINT NOT NULL)")
        .execute(&mut *connection)
        .await?;
    let mut transaction = connection.begin().await?;
    sqlx::query("INSERT INTO axvora_pg_probe (value) VALUES ($1)")
        .bind(7_i64)
        .execute(&mut *transaction)
        .await?;
    transaction.rollback().await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM axvora_pg_probe")
        .fetch_one(&mut *connection)
        .await?;
    assert_eq!(count, 0);
    drop(connection);
    engine.shutdown().await;
    Ok(())
}

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires real PostgreSQL server"]
async fn postgres_native_transaction_commits() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{ProviderRegistry, postgres::PostgresProvider};
    use sqlx::Connection;

    let url = postgres_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("pg-test-commit")?, url)?;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let mut registry = ProviderRegistry::new();
    registry.register(PostgresProvider)?;
    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::postgres::PostgresDatabase>()
        .ok_or("unexpected PostgreSQL provider engine")?;

    let mut connection = database.pool().acquire().await?;
    sqlx::query("CREATE TEMP TABLE axvora_pg_commit_probe (value BIGINT NOT NULL)")
        .execute(&mut *connection)
        .await?;
    let mut transaction = connection.begin().await?;
    sqlx::query("INSERT INTO axvora_pg_commit_probe (value) VALUES ($1)")
        .bind(42_i64)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM axvora_pg_commit_probe WHERE value = 42")
            .fetch_one(&mut *connection)
            .await?;
    assert_eq!(count, 1);
    drop(connection);
    engine.shutdown().await;
    Ok(())
}

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires real PostgreSQL server"]
async fn postgres_connection_recovery() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{ProviderRegistry, postgres::PostgresProvider};

    let url = postgres_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("pg-test-recovery")?, url)?;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let mut registry = ProviderRegistry::new();
    registry.register(PostgresProvider)?;
    let engine = registry.connect(&config).await?;

    // Initial health check
    engine.health_check().await?;

    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::postgres::PostgresDatabase>()
        .ok_or("unexpected PostgreSQL provider engine")?;

    // Acquire and immediately drop a connection
    {
        let mut conn = database.pool().acquire().await?;
        let val: i32 = sqlx::query_scalar("SELECT 1").fetch_one(&mut *conn).await?;
        assert_eq!(val, 1);
    }

    // Verify subsequent health check and acquisition recover cleanly
    engine.health_check().await?;
    let mut conn2 = database.pool().acquire().await?;
    let val2: i32 = sqlx::query_scalar("SELECT 2")
        .fetch_one(&mut *conn2)
        .await?;
    assert_eq!(val2, 2);
    drop(conn2);

    engine.shutdown().await;
    Ok(())
}

#[cfg(all(feature = "postgres", feature = "migrations"))]
#[tokio::test]
#[ignore = "requires real PostgreSQL server"]
async fn postgres_migrations_apply_and_rollback() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{
        MigrationState, ProviderRegistry,
        postgres::{
            PostgresDatabase, PostgresProvider, migration_status, rollback_migrations,
            run_migrations,
        },
    };

    let dir = unique_migrations_dir("pg-mig");
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("1_create_pg_items.up.sql"),
        "CREATE TABLE IF NOT EXISTS axvora_pg_mig_items (id SERIAL PRIMARY KEY, name TEXT NOT NULL);",
    )?;
    fs::write(
        dir.join("1_create_pg_items.down.sql"),
        "DROP TABLE IF EXISTS axvora_pg_mig_items;",
    )?;

    let url = postgres_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("pg-test-mig")?, url)?;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let mut registry = ProviderRegistry::new();
    registry.register(PostgresProvider)?;
    let engine = registry.connect(&config).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<PostgresDatabase>()
        .ok_or("unexpected PostgreSQL native handle")?;
    let pool = database.pool();

    // Verify initial pending status
    let status_before = migration_status(pool, &dir).await?;
    assert_eq!(status_before[0].state, MigrationState::Pending);

    // Apply migration
    run_migrations(pool, &dir).await?;
    let status_after = migration_status(pool, &dir).await?;
    assert_eq!(status_after[0].state, MigrationState::Applied);

    // Verify table works
    sqlx::query("INSERT INTO axvora_pg_mig_items (name) VALUES ($1)")
        .bind("widget")
        .execute(pool)
        .await?;

    // Rollback migration to target 0
    rollback_migrations(pool, &dir, 0).await?;
    let status_rolled_back = migration_status(pool, &dir).await?;
    assert_eq!(status_rolled_back[0].state, MigrationState::Pending);

    // Verify table is dropped
    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'axvora_pg_mig_items')",
    )
    .fetch_one(pool)
    .await?;
    assert!(!table_exists, "table should be dropped after rollback");

    engine.shutdown().await;
    fs::remove_dir_all(dir)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// MySQL tests
// ---------------------------------------------------------------------------

#[cfg(feature = "mysql")]
#[tokio::test]
#[ignore = "requires real MySQL server"]
async fn mysql_native_transaction_rolls_back() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{ProviderRegistry, mysql::MySqlProvider};
    use sqlx::Connection;

    let url = mysql_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("mysql-test-rollback")?, url)?;
    config.tls_mode = mysql_test_tls_mode();
    let mut registry = ProviderRegistry::new();
    registry.register(MySqlProvider)?;
    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::mysql::MySqlDatabase>()
        .ok_or("unexpected MySQL provider engine")?;

    let mut connection = database.pool().acquire().await?;
    sqlx::query("CREATE TEMPORARY TABLE axvora_mysql_probe (value BIGINT NOT NULL) ENGINE=InnoDB")
        .execute(&mut *connection)
        .await?;
    let mut transaction = connection.begin().await?;
    sqlx::query("INSERT INTO axvora_mysql_probe (value) VALUES (?)")
        .bind(7_i64)
        .execute(&mut *transaction)
        .await?;
    transaction.rollback().await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM axvora_mysql_probe")
        .fetch_one(&mut *connection)
        .await?;
    assert_eq!(count, 0);
    drop(connection);
    engine.shutdown().await;
    Ok(())
}

#[cfg(feature = "mysql")]
#[tokio::test]
#[ignore = "requires real MySQL server"]
async fn mysql_native_transaction_commits() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{ProviderRegistry, mysql::MySqlProvider};
    use sqlx::Connection;

    let url = mysql_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("mysql-test-commit")?, url)?;
    config.tls_mode = mysql_test_tls_mode();
    let mut registry = ProviderRegistry::new();
    registry.register(MySqlProvider)?;
    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::mysql::MySqlDatabase>()
        .ok_or("unexpected MySQL provider engine")?;

    let mut connection = database.pool().acquire().await?;
    sqlx::query(
        "CREATE TEMPORARY TABLE axvora_mysql_commit_probe (value BIGINT NOT NULL) ENGINE=InnoDB",
    )
    .execute(&mut *connection)
    .await?;
    let mut transaction = connection.begin().await?;
    sqlx::query("INSERT INTO axvora_mysql_commit_probe (value) VALUES (?)")
        .bind(42_i64)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM axvora_mysql_commit_probe WHERE value = 42")
            .fetch_one(&mut *connection)
            .await?;
    assert_eq!(count, 1);
    drop(connection);
    engine.shutdown().await;
    Ok(())
}

#[cfg(feature = "mysql")]
#[tokio::test]
#[ignore = "requires real MySQL server"]
async fn mysql_connection_recovery() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{ProviderRegistry, mysql::MySqlProvider};

    let url = mysql_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("mysql-test-recovery")?, url)?;
    config.tls_mode = mysql_test_tls_mode();
    let mut registry = ProviderRegistry::new();
    registry.register(MySqlProvider)?;
    let engine = registry.connect(&config).await?;

    engine.health_check().await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::mysql::MySqlDatabase>()
        .ok_or("unexpected MySQL provider engine")?;

    {
        let mut conn = database.pool().acquire().await?;
        let val: i32 = sqlx::query_scalar("SELECT 1").fetch_one(&mut *conn).await?;
        assert_eq!(val, 1);
    }

    engine.health_check().await?;
    let mut conn2 = database.pool().acquire().await?;
    let val2: i32 = sqlx::query_scalar("SELECT 2")
        .fetch_one(&mut *conn2)
        .await?;
    assert_eq!(val2, 2);
    drop(conn2);

    engine.shutdown().await;
    Ok(())
}

#[cfg(all(feature = "mysql", feature = "migrations"))]
#[tokio::test]
#[ignore = "requires real MySQL server"]
async fn mysql_migrations_apply_and_rollback() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{
        MigrationState, ProviderRegistry,
        mysql::{
            MySqlDatabase, MySqlProvider, migration_status, rollback_migrations, run_migrations,
        },
    };

    let dir = unique_migrations_dir("mysql-mig");
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("1_create_mysql_items.up.sql"),
        "CREATE TABLE IF NOT EXISTS axvora_mysql_mig_items (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(255) NOT NULL) ENGINE=InnoDB;",
    )?;
    fs::write(
        dir.join("1_create_mysql_items.down.sql"),
        "DROP TABLE IF EXISTS axvora_mysql_mig_items;",
    )?;

    let url = mysql_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("mysql-test-mig")?, url)?;
    config.tls_mode = mysql_test_tls_mode();
    let mut registry = ProviderRegistry::new();
    registry.register(MySqlProvider)?;
    let engine = registry.connect(&config).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<MySqlDatabase>()
        .ok_or("unexpected MySQL native handle")?;
    let pool = database.pool();

    let status_before = migration_status(pool, &dir).await?;
    assert_eq!(status_before[0].state, MigrationState::Pending);

    run_migrations(pool, &dir).await?;
    let status_after = migration_status(pool, &dir).await?;
    assert_eq!(status_after[0].state, MigrationState::Applied);

    sqlx::query("INSERT INTO axvora_mysql_mig_items (name) VALUES (?)")
        .bind("gadget")
        .execute(pool)
        .await?;

    rollback_migrations(pool, &dir, 0).await?;
    let status_rolled_back = migration_status(pool, &dir).await?;
    assert_eq!(status_rolled_back[0].state, MigrationState::Pending);

    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = 'axvora_mysql_mig_items')",
    )
    .fetch_one(pool)
    .await?;
    assert!(!table_exists, "table should be dropped after rollback");

    engine.shutdown().await;
    fs::remove_dir_all(dir)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// MariaDB tests
// ---------------------------------------------------------------------------

#[cfg(feature = "mysql")]
#[tokio::test]
#[ignore = "requires real MariaDB server"]
async fn mariadb_scheme_selects_mysql_protocol_provider() -> Result<(), Box<dyn std::error::Error>>
{
    use axvora_db::{ProviderRegistry, mysql::MySqlProvider};

    let url = mariadb_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("mariadb-test-scheme")?, url)?;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let mut registry = ProviderRegistry::new();
    registry.register(MySqlProvider)?;
    let engine = registry.connect(&config).await?;
    assert_eq!(engine.provider_id(), "mysql");
    engine.health_check().await?;
    engine.shutdown().await;
    Ok(())
}

#[cfg(feature = "mysql")]
#[tokio::test]
#[ignore = "requires real MariaDB server"]
async fn mariadb_native_transaction_rolls_back() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{ProviderRegistry, mysql::MySqlProvider};
    use sqlx::Connection;

    let url = mariadb_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("mariadb-test-rollback")?, url)?;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let mut registry = ProviderRegistry::new();
    registry.register(MySqlProvider)?;
    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::mysql::MySqlDatabase>()
        .ok_or("unexpected MariaDB provider engine")?;

    let mut connection = database.pool().acquire().await?;
    sqlx::query(
        "CREATE TEMPORARY TABLE axvora_mariadb_probe (value BIGINT NOT NULL) ENGINE=InnoDB",
    )
    .execute(&mut *connection)
    .await?;
    let mut transaction = connection.begin().await?;
    sqlx::query("INSERT INTO axvora_mariadb_probe (value) VALUES (?)")
        .bind(7_i64)
        .execute(&mut *transaction)
        .await?;
    transaction.rollback().await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM axvora_mariadb_probe")
        .fetch_one(&mut *connection)
        .await?;
    assert_eq!(count, 0);
    drop(connection);
    engine.shutdown().await;
    Ok(())
}

#[cfg(feature = "mysql")]
#[tokio::test]
#[ignore = "requires real MariaDB server"]
async fn mariadb_native_transaction_commits() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{ProviderRegistry, mysql::MySqlProvider};
    use sqlx::Connection;

    let url = mariadb_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("mariadb-test-commit")?, url)?;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let mut registry = ProviderRegistry::new();
    registry.register(MySqlProvider)?;
    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::mysql::MySqlDatabase>()
        .ok_or("unexpected MariaDB provider engine")?;

    let mut connection = database.pool().acquire().await?;
    sqlx::query(
        "CREATE TEMPORARY TABLE axvora_mariadb_commit_probe (value BIGINT NOT NULL) ENGINE=InnoDB",
    )
    .execute(&mut *connection)
    .await?;
    let mut transaction = connection.begin().await?;
    sqlx::query("INSERT INTO axvora_mariadb_commit_probe (value) VALUES (?)")
        .bind(42_i64)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM axvora_mariadb_commit_probe WHERE value = 42")
            .fetch_one(&mut *connection)
            .await?;
    assert_eq!(count, 1);
    drop(connection);
    engine.shutdown().await;
    Ok(())
}

#[cfg(all(feature = "mysql", feature = "migrations"))]
#[tokio::test]
#[ignore = "requires real MariaDB server"]
async fn mariadb_migrations_apply_and_rollback() -> Result<(), Box<dyn std::error::Error>> {
    use axvora_db::{
        MigrationState, ProviderRegistry,
        mysql::{
            MySqlDatabase, MySqlProvider, migration_status, rollback_migrations, run_migrations,
        },
    };

    let dir = unique_migrations_dir("mariadb-mig");
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("1_create_mariadb_items.up.sql"),
        "CREATE TABLE IF NOT EXISTS axvora_mariadb_mig_items (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(255) NOT NULL) ENGINE=InnoDB;",
    )?;
    fs::write(
        dir.join("1_create_mariadb_items.down.sql"),
        "DROP TABLE IF EXISTS axvora_mariadb_mig_items;",
    )?;

    let url = mariadb_url();
    let mut config = DatabaseConfig::new(DatabaseId::new("mariadb-test-mig")?, url)?;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let mut registry = ProviderRegistry::new();
    registry.register(MySqlProvider)?;
    let engine = registry.connect(&config).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<MySqlDatabase>()
        .ok_or("unexpected MariaDB native handle")?;
    let pool = database.pool();

    let status_before = migration_status(pool, &dir).await?;
    assert_eq!(status_before[0].state, MigrationState::Pending);

    run_migrations(pool, &dir).await?;
    let status_after = migration_status(pool, &dir).await?;
    assert_eq!(status_after[0].state, MigrationState::Applied);

    sqlx::query("INSERT INTO axvora_mariadb_mig_items (name) VALUES (?)")
        .bind("doodad")
        .execute(pool)
        .await?;

    rollback_migrations(pool, &dir, 0).await?;
    let status_rolled_back = migration_status(pool, &dir).await?;
    assert_eq!(status_rolled_back[0].state, MigrationState::Pending);

    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = 'axvora_mariadb_mig_items')",
    )
    .fetch_one(pool)
    .await?;
    assert!(!table_exists, "table should be dropped after rollback");

    engine.shutdown().await;
    fs::remove_dir_all(dir)?;
    Ok(())
}
