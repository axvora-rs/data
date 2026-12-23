use axvora_tenancy::TenantId;

use super::*;
use crate::residency::{RegionId, ResidencyError, ResidencyPolicy, TransferDenial};

type TestResult = Result<(), Box<dyn std::error::Error>>;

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

fn scope(tenant_id: &str, region_id: &str) -> Result<ArchiveScope, Box<dyn std::error::Error>> {
    Ok(ArchiveScope::for_tenant(
        tenant(tenant_id)?,
        region(region_id)?,
    ))
}

fn record(
    tenant_id: &str,
    payload: &str,
) -> Result<ArchiveRecord<String>, Box<dyn std::error::Error>> {
    Ok(ArchiveRecord::new(
        Some(tenant(tenant_id)?),
        payload.to_owned(),
    ))
}

fn export(
    policy: &ResidencyPolicy,
    scope: &ArchiveScope,
    destination: &RegionId,
    records: Vec<ArchiveRecord<String>>,
) -> Result<DatasetArchive<String>, PortabilityError> {
    let gate = ResidencyGate::new(policy);
    DatasetArchive::export(
        scope,
        destination,
        SchemaVersion::new(7),
        records,
        &gate,
        ArchiveLimits::default(),
    )
}

#[test]
fn export_is_complete_and_round_trips() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let records = vec![
        record("acme", "one")?,
        record("acme", "two")?,
        record("acme", "three")?,
    ];
    let archive = export(&policy, &scope, &region("us-east-1")?, records.clone())?;
    assert_eq!(archive.manifest().record_count(), 3);
    assert_eq!(archive.manifest().schema_version(), SchemaVersion::new(7));
    assert_eq!(archive.manifest().tenant(), Some(&tenant("acme")?));
    assert_eq!(archive.records(), records.as_slice());

    let encoded = archive.to_json_lines()?;
    assert_eq!(encoded.lines().count(), 4);
    let decoded = DatasetArchive::<String>::from_json_lines(&encoded, ArchiveLimits::default())?;
    assert_eq!(decoded, archive);

    let mut sink: Vec<ArchiveRecord<String>> = Vec::new();
    let gate = ResidencyGate::new(&policy);
    decoded.import_into(
        Some(&tenant("acme")?),
        &region("us-east-1")?,
        SchemaVersion::new(7),
        &gate,
        &mut sink,
    )?;
    assert_eq!(sink, records);
    Ok(())
}

#[test]
fn export_rejects_records_from_another_tenant() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let result = export(
        &policy,
        &scope,
        &region("us-east-1")?,
        vec![record("acme", "one")?, record("globex", "leak")?],
    );
    assert!(matches!(result, Err(PortabilityError::ScopeDrift)));
    Ok(())
}

#[test]
fn an_archive_cannot_be_imported_as_another_tenant() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let archive = export(
        &policy,
        &scope,
        &region("us-east-1")?,
        vec![record("acme", "one")?],
    )?;
    let gate = ResidencyGate::new(&policy);
    let mut sink: Vec<ArchiveRecord<String>> = Vec::new();
    let result = archive.import_into(
        Some(&tenant("globex")?),
        &region("ap-south-1")?,
        SchemaVersion::new(7),
        &gate,
        &mut sink,
    );
    assert!(matches!(result, Err(PortabilityError::TenantScopeMismatch)));
    assert!(sink.is_empty());
    Ok(())
}

#[test]
fn cross_region_transfer_is_denied_without_a_permit() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let result = export(
        &policy,
        &scope,
        &region("ap-south-1")?,
        vec![record("acme", "one")?],
    );
    assert!(matches!(
        result,
        Err(PortabilityError::ResidencyDenied(
            TransferDenial::CrossRegionNotPermitted
        ))
    ));

    // The same denial applies on import, using the manifest's source region.
    let archive = export(
        &policy,
        &scope,
        &region("us-east-1")?,
        vec![record("acme", "one")?],
    )?;
    let gate = ResidencyGate::new(&policy);
    let mut sink: Vec<ArchiveRecord<String>> = Vec::new();
    let result = archive.import_into(
        Some(&tenant("acme")?),
        &region("ap-south-1")?,
        SchemaVersion::new(7),
        &gate,
        &mut sink,
    );
    assert!(matches!(
        result,
        Err(PortabilityError::ResidencyDenied(
            TransferDenial::CrossRegionNotPermitted
        ))
    ));
    assert!(sink.is_empty());
    Ok(())
}

#[test]
fn explicitly_permitted_cross_region_transfer_is_allowed() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let archive = export(
        &policy,
        &scope,
        &region("eu-west-1")?,
        vec![record("acme", "one")?],
    )?;
    let gate = ResidencyGate::new(&policy);
    let mut sink: Vec<ArchiveRecord<String>> = Vec::new();
    archive.import_into(
        Some(&tenant("acme")?),
        &region("eu-west-1")?,
        SchemaVersion::new(7),
        &gate,
        &mut sink,
    )?;
    assert_eq!(sink.len(), 1);
    Ok(())
}

#[test]
fn an_unassigned_tenant_is_denied_even_in_its_own_region() -> TestResult {
    let policy = policy()?;
    let scope = scope("initech", "us-east-1")?;
    let result = export(
        &policy,
        &scope,
        &region("us-east-1")?,
        vec![record("initech", "one")?],
    );
    assert!(matches!(
        result,
        Err(PortabilityError::ResidencyDenied(
            TransferDenial::UnknownTenant
        ))
    ));
    Ok(())
}

#[test]
fn tenant_less_data_stays_in_region() -> TestResult {
    let policy = policy()?;
    let gate = ResidencyGate::new(&policy);
    let local = ArchiveScope::new(None, region("us-east-1")?);
    let archive = DatasetArchive::export(
        &local,
        &region("us-east-1")?,
        SchemaVersion::new(1),
        [ArchiveRecord::new(None, "system".to_owned())],
        &gate,
        ArchiveLimits::default(),
    )?;
    let mut sink: Vec<ArchiveRecord<String>> = Vec::new();
    archive.import_into(
        None,
        &region("us-east-1")?,
        SchemaVersion::new(1),
        &gate,
        &mut sink,
    )?;
    assert_eq!(sink.len(), 1);

    let result = DatasetArchive::export(
        &local,
        &region("eu-west-1")?,
        SchemaVersion::new(1),
        Vec::<ArchiveRecord<String>>::new(),
        &gate,
        ArchiveLimits::default(),
    );
    assert!(matches!(
        result,
        Err(PortabilityError::UnscopedCrossRegionTransfer)
    ));
    Ok(())
}

#[test]
fn import_rejects_a_schema_version_mismatch() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let archive = export(
        &policy,
        &scope,
        &region("us-east-1")?,
        vec![record("acme", "one")?],
    )?;
    let gate = ResidencyGate::new(&policy);
    let mut sink: Vec<ArchiveRecord<String>> = Vec::new();
    let result = archive.import_into(
        Some(&tenant("acme")?),
        &region("us-east-1")?,
        SchemaVersion::new(8),
        &gate,
        &mut sink,
    );
    assert!(matches!(
        result,
        Err(PortabilityError::SchemaVersionMismatch {
            exported: 7,
            target: 8
        })
    ));
    assert!(sink.is_empty());
    Ok(())
}

#[test]
fn record_limit_fails_instead_of_truncating() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let gate = ResidencyGate::new(&policy);
    let limits = ArchiveLimits::new(1, ArchiveLimits::DEFAULT_MAX_RECORD_BYTES)?;
    let result = DatasetArchive::export(
        &scope,
        &region("us-east-1")?,
        SchemaVersion::new(7),
        vec![record("acme", "one")?, record("acme", "two")?],
        &gate,
        limits,
    );
    assert!(matches!(
        result,
        Err(PortabilityError::LimitExceeded {
            kind: ArchiveLimitKind::Records
        })
    ));
    Ok(())
}

#[test]
fn record_byte_limit_is_enforced_while_decoding() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let archive = export(
        &policy,
        &scope,
        &region("us-east-1")?,
        vec![record("acme", &"x".repeat(64))?],
    )?;
    let encoded = archive.to_json_lines()?;
    let limits = ArchiveLimits::new(10, 16)?;
    let result = DatasetArchive::<String>::from_json_lines(&encoded, limits);
    assert!(matches!(
        result,
        Err(PortabilityError::LimitExceeded {
            kind: ArchiveLimitKind::RecordBytes
        })
    ));
    Ok(())
}

#[test]
fn a_truncated_archive_is_rejected() -> TestResult {
    let policy = policy()?;
    let scope = scope("acme", "us-east-1")?;
    let archive = export(
        &policy,
        &scope,
        &region("us-east-1")?,
        vec![record("acme", "one")?, record("acme", "two")?],
    )?;
    let encoded = archive.to_json_lines()?;
    let mut lines: Vec<&str> = encoded.lines().collect();
    lines.pop();
    let truncated = format!("{}\n", lines.join("\n"));
    let result = DatasetArchive::<String>::from_json_lines(&truncated, ArchiveLimits::default());
    assert!(matches!(
        result,
        Err(PortabilityError::IncompleteArchive {
            expected: 2,
            found: 1
        })
    ));
    Ok(())
}

#[test]
fn an_unsupported_format_version_is_rejected() -> TestResult {
    let manifest = serde_json::json!({
        "format_version": 99,
        "schema_version": 1,
        "tenant": "acme",
        "source_region": "us-east-1",
        "record_count": 0
    });
    let result = DatasetArchive::<String>::from_json_lines(
        &format!("{manifest}\n"),
        ArchiveLimits::default(),
    );
    assert!(matches!(
        result,
        Err(PortabilityError::UnsupportedFormatVersion { found: 99 })
    ));
    Ok(())
}

#[test]
fn a_record_outside_the_manifest_scope_is_rejected() -> TestResult {
    let manifest = serde_json::json!({
        "format_version": ARCHIVE_FORMAT_VERSION,
        "schema_version": 1,
        "tenant": "acme",
        "source_region": "us-east-1",
        "record_count": 1
    });
    let record = serde_json::json!({ "tenant": "globex", "payload": "leak" });
    let input = format!("{manifest}\n{record}\n");
    let result = DatasetArchive::<String>::from_json_lines(&input, ArchiveLimits::default());
    assert!(matches!(result, Err(PortabilityError::ScopeDrift)));
    Ok(())
}

#[test]
fn malformed_input_is_rejected() -> TestResult {
    let result = DatasetArchive::<String>::from_json_lines("not json\n", ArchiveLimits::default());
    assert!(matches!(
        result,
        Err(PortabilityError::MalformedArchive { .. })
    ));
    let empty = DatasetArchive::<String>::from_json_lines("", ArchiveLimits::default());
    assert!(matches!(empty, Err(PortabilityError::EmptyArchive)));
    Ok(())
}

#[test]
fn zero_limits_are_invalid() {
    assert!(matches!(
        ArchiveLimits::new(0, 1),
        Err(PortabilityError::InvalidLimits)
    ));
    assert!(matches!(
        ArchiveLimits::new(1, 0),
        Err(PortabilityError::InvalidLimits)
    ));
}
