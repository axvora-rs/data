#![cfg(feature = "sqlite")]

//! Proves that a portable archive moves data between a SQLite backend and an
//! in-memory sink in both directions, and that residency and tenant scope are
//! enforced before a backend is written.

mod common;

use std::sync::Arc;

use axvora_db::{
    DatabaseConfig, DatabaseEngine, DatabaseId, ProviderRegistry,
    sqlite::{SqliteDatabase, SqliteProvider},
};
use axvora_query::{
    ArchiveLimits, ArchiveRecord, ArchiveScope, ArchiveSink, DatasetArchive, PortabilityError,
    RegionId, ResidencyError, ResidencyGate, ResidencyPolicy, SchemaVersion,
};
use axvora_tenancy::TenantId;
use common::TemporaryDatabase;
use sqlx::SqlitePool;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SCHEMA: SchemaVersion = SchemaVersion::new(3);

fn tenant(id: &str) -> Result<TenantId, axvora_tenancy::TenancyError> {
    TenantId::new(id)
}

fn region(id: &str) -> Result<RegionId, ResidencyError> {
    RegionId::new(id)
}

/// acme: home us-east-1, may transfer to eu-west-1.
/// globex: home ap-south-1, no permitted transfers.
fn policy() -> Result<ResidencyPolicy, Box<dyn std::error::Error>> {
    let mut policy = ResidencyPolicy::new();
    policy
        .register_region(region("us-east-1")?)
        .register_region(region("eu-west-1")?)
        .register_region(region("ap-south-1")?);
    policy.set_tenant(
        tenant("acme")?,
        region("us-east-1")?,
        [region("eu-west-1")?],
    )?;
    policy.set_tenant(tenant("globex")?, region("ap-south-1")?, [])?;
    Ok(policy)
}

async fn database(
    file: &TemporaryDatabase,
) -> Result<(SqlitePool, Arc<dyn DatabaseEngine>), Box<dyn std::error::Error>> {
    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let config = DatabaseConfig::new(DatabaseId::new("portability")?, file.url())?;
    let engine = registry.connect(&config).await?;
    let pool = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .ok_or("provider returned an unexpected native handle")?
        .pool()
        .clone();
    Ok((pool, engine))
}

async fn create_records_table(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("CREATE TABLE records (tenant TEXT, payload TEXT NOT NULL)")
        .execute(pool)
        .await?;
    Ok(())
}

async fn insert_records(
    pool: &SqlitePool,
    rows: &[(Option<String>, String)],
) -> Result<(), sqlx::Error> {
    let mut transaction = pool.begin().await?;
    for (tenant, payload) in rows {
        sqlx::query("INSERT INTO records (tenant, payload) VALUES (?, ?)")
            .bind(tenant)
            .bind(payload)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await
}

async fn read_records(
    pool: &SqlitePool,
) -> Result<Vec<ArchiveRecord<String>>, Box<dyn std::error::Error>> {
    let rows: Vec<(Option<String>, String)> =
        sqlx::query_as("SELECT tenant, payload FROM records ORDER BY payload")
            .fetch_all(pool)
            .await?;
    let mut records = Vec::with_capacity(rows.len());
    for (tenant, payload) in rows {
        let tenant = tenant.map(TenantId::new).transpose()?;
        records.push(ArchiveRecord::new(tenant, payload));
    }
    Ok(records)
}

/// Buffers accepted records so the async SQLite write can run after import.
#[derive(Default)]
struct SqliteRecords(Vec<(Option<String>, String)>);

impl ArchiveSink<String> for SqliteRecords {
    fn accept(&mut self, record: &ArchiveRecord<String>) -> Result<(), PortabilityError> {
        self.0.push((
            record.tenant().map(|tenant| tenant.as_str().to_owned()),
            record.payload().clone(),
        ));
        Ok(())
    }
}

#[tokio::test]
async fn archives_round_trip_between_sqlite_and_memory() -> TestResult {
    let policy = policy()?;
    let gate = ResidencyGate::new(&policy);
    let acme = tenant("acme")?;
    let us_east = region("us-east-1")?;

    let file = TemporaryDatabase::new()?;
    let (pool, engine) = database(&file).await?;
    create_records_table(&pool).await?;
    insert_records(
        &pool,
        &[
            (Some("acme".to_owned()), "alpha".to_owned()),
            (Some("acme".to_owned()), "beta".to_owned()),
        ],
    )
    .await?;
    let stored = read_records(&pool).await?;

    // SQLite backend -> portable archive -> in-memory sink.
    let archive = DatasetArchive::export(
        &ArchiveScope::for_tenant(acme.clone(), us_east.clone()),
        &us_east,
        SCHEMA,
        stored.clone(),
        &gate,
        ArchiveLimits::default(),
    )?;
    let encoded = archive.to_json_lines()?;
    let decoded = DatasetArchive::<String>::from_json_lines(&encoded, ArchiveLimits::default())?;
    let mut memory: Vec<ArchiveRecord<String>> = Vec::new();
    decoded.import_into(Some(&acme), &us_east, SCHEMA, &gate, &mut memory)?;
    assert_eq!(memory, stored);

    // In-memory sink -> portable archive -> a second SQLite backend.
    let file_two = TemporaryDatabase::new()?;
    let (pool_two, engine_two) = database(&file_two).await?;
    create_records_table(&pool_two).await?;
    let reverse = DatasetArchive::export(
        &ArchiveScope::for_tenant(acme.clone(), us_east.clone()),
        &us_east,
        SCHEMA,
        memory,
        &gate,
        ArchiveLimits::default(),
    )?;
    let decoded_reverse = DatasetArchive::<String>::from_json_lines(
        &reverse.to_json_lines()?,
        ArchiveLimits::default(),
    )?;
    let mut sqlite_sink = SqliteRecords::default();
    decoded_reverse.import_into(Some(&acme), &us_east, SCHEMA, &gate, &mut sqlite_sink)?;
    insert_records(&pool_two, &sqlite_sink.0).await?;
    assert_eq!(read_records(&pool_two).await?, stored);
    assert!(file_two.path().exists());

    engine.shutdown().await;
    engine_two.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn residency_denial_blocks_export_and_import_before_writing() -> TestResult {
    let policy = policy()?;
    let gate = ResidencyGate::new(&policy);
    let acme = tenant("acme")?;
    let us_east = region("us-east-1")?;
    let ap_south = region("ap-south-1")?;

    let file = TemporaryDatabase::new()?;
    let (pool, engine) = database(&file).await?;
    create_records_table(&pool).await?;
    insert_records(&pool, &[(Some("acme".to_owned()), "alpha".to_owned())]).await?;
    let stored = read_records(&pool).await?;

    let denied_export = DatasetArchive::export(
        &ArchiveScope::for_tenant(acme.clone(), us_east.clone()),
        &ap_south,
        SCHEMA,
        stored.clone(),
        &gate,
        ArchiveLimits::default(),
    );
    assert!(matches!(
        denied_export,
        Err(PortabilityError::ResidencyDenied(_))
    ));

    let archive = DatasetArchive::export(
        &ArchiveScope::for_tenant(acme.clone(), us_east.clone()),
        &us_east,
        SCHEMA,
        stored,
        &gate,
        ArchiveLimits::default(),
    )?;
    let mut sink = SqliteRecords::default();
    let denied_import = archive.import_into(Some(&acme), &ap_south, SCHEMA, &gate, &mut sink);
    assert!(matches!(
        denied_import,
        Err(PortabilityError::ResidencyDenied(_))
    ));
    assert!(sink.0.is_empty());
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM records")
        .fetch_one(&pool)
        .await?;
    assert_eq!(count, 1);

    engine.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn an_archive_cannot_be_imported_under_another_tenant() -> TestResult {
    let policy = policy()?;
    let gate = ResidencyGate::new(&policy);
    let acme = tenant("acme")?;
    let globex = tenant("globex")?;
    let us_east = region("us-east-1")?;

    let file = TemporaryDatabase::new()?;
    let (pool, engine) = database(&file).await?;
    create_records_table(&pool).await?;
    insert_records(&pool, &[(Some("acme".to_owned()), "alpha".to_owned())]).await?;
    let archive = DatasetArchive::export(
        &ArchiveScope::for_tenant(acme, us_east.clone()),
        &us_east,
        SCHEMA,
        read_records(&pool).await?,
        &gate,
        ArchiveLimits::default(),
    )?;

    let mut sink = SqliteRecords::default();
    let result = archive.import_into(
        Some(&globex),
        &region("ap-south-1")?,
        SCHEMA,
        &gate,
        &mut sink,
    );
    assert!(matches!(result, Err(PortabilityError::TenantScopeMismatch)));
    assert!(sink.0.is_empty());

    engine.shutdown().await;
    Ok(())
}
