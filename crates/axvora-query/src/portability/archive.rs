//! Bounded, provider-neutral archive format.

use axvora_tenancy::TenantId;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{ArchiveLimitKind, PortabilityError, ResidencyGate};
use crate::residency::RegionId;

/// Wire-format version understood by this crate.
pub const ARCHIVE_FORMAT_VERSION: u16 = 1;

/// Version of the source schema the records were exported from.
///
/// The value is carried through the archive unchanged and re-checked on import,
/// so a snapshot can never be loaded into a schema it was not produced for.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SchemaVersion(u64);

impl SchemaVersion {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Explicit, non-zero bounds for one archive.
///
/// Exports and imports fail with [`PortabilityError::LimitExceeded`] instead of
/// silently truncating when a bound is reached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArchiveLimits {
    max_records: u64,
    max_record_bytes: usize,
}

impl ArchiveLimits {
    pub const DEFAULT_MAX_RECORDS: u64 = 100_000;
    pub const DEFAULT_MAX_RECORD_BYTES: usize = 1_048_576;

    pub fn new(max_records: u64, max_record_bytes: usize) -> Result<Self, PortabilityError> {
        if max_records == 0 || max_record_bytes == 0 {
            return Err(PortabilityError::InvalidLimits);
        }
        Ok(Self {
            max_records,
            max_record_bytes,
        })
    }

    pub const fn max_records(self) -> u64 {
        self.max_records
    }

    pub const fn max_record_bytes(self) -> usize {
        self.max_record_bytes
    }
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_records: Self::DEFAULT_MAX_RECORDS,
            max_record_bytes: Self::DEFAULT_MAX_RECORD_BYTES,
        }
    }
}

/// The single tenant scope (or unscoped scope) an archive belongs to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchiveScope {
    tenant: Option<TenantId>,
    region: RegionId,
}

impl ArchiveScope {
    pub fn new(tenant: Option<TenantId>, region: RegionId) -> Self {
        Self { tenant, region }
    }

    pub fn for_tenant(tenant: TenantId, region: RegionId) -> Self {
        Self::new(Some(tenant), region)
    }

    pub fn tenant(&self) -> Option<&TenantId> {
        self.tenant.as_ref()
    }

    pub fn region(&self) -> &RegionId {
        &self.region
    }
}

/// One exported record: its owner identity plus an opaque, typed payload.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveRecord<T> {
    tenant: Option<TenantId>,
    payload: T,
}

impl<T> ArchiveRecord<T> {
    pub fn new(tenant: Option<TenantId>, payload: T) -> Self {
        Self { tenant, payload }
    }

    pub fn tenant(&self) -> Option<&TenantId> {
        self.tenant.as_ref()
    }

    pub fn payload(&self) -> &T {
        &self.payload
    }

    pub fn into_payload(self) -> T {
        self.payload
    }
}

/// Archive metadata stored on the first line of the archive.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveManifest {
    format_version: u16,
    schema_version: SchemaVersion,
    tenant: Option<TenantId>,
    source_region: RegionId,
    record_count: u64,
}

impl ArchiveManifest {
    pub fn format_version(&self) -> u16 {
        self.format_version
    }

    pub fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }

    pub fn tenant(&self) -> Option<&TenantId> {
        self.tenant.as_ref()
    }

    pub fn source_region(&self) -> &RegionId {
        &self.source_region
    }

    pub fn record_count(&self) -> u64 {
        self.record_count
    }
}

/// Receives records during an import. Implementations own atomicity: accept
/// should write inside the caller's transaction so a rejected record can be
/// rolled back with the rest.
pub trait ArchiveSink<T> {
    fn accept(&mut self, record: &ArchiveRecord<T>) -> Result<(), PortabilityError>;
}

impl<T: Clone> ArchiveSink<T> for Vec<ArchiveRecord<T>> {
    fn accept(&mut self, record: &ArchiveRecord<T>) -> Result<(), PortabilityError> {
        self.push(record.clone());
        Ok(())
    }
}

/// A validated, in-memory dataset snapshot for one tenant scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DatasetArchive<T> {
    manifest: ArchiveManifest,
    records: Vec<ArchiveRecord<T>>,
}

impl<T> DatasetArchive<T> {
    pub fn manifest(&self) -> &ArchiveManifest {
        &self.manifest
    }

    pub fn records(&self) -> &[ArchiveRecord<T>] {
        &self.records
    }
}

impl<T: Serialize + DeserializeOwned> DatasetArchive<T> {
    /// Authorizes the transfer and collects the records of one scope.
    ///
    /// The residency gate is consulted before any record is read. Every record
    /// must belong to `scope`; a drifted record is corruption, not a record to
    /// skip. Exceeding [`ArchiveLimits::max_records`] fails the export.
    pub fn export(
        scope: &ArchiveScope,
        destination: &RegionId,
        schema_version: SchemaVersion,
        records: impl IntoIterator<Item = ArchiveRecord<T>>,
        gate: &ResidencyGate<'_>,
        limits: ArchiveLimits,
    ) -> Result<Self, PortabilityError> {
        gate.authorize(scope.tenant(), scope.region(), destination)?;
        let mut exported = Vec::new();
        for record in records {
            if record.tenant() != scope.tenant() {
                return Err(PortabilityError::ScopeDrift);
            }
            if exported.len() as u64 >= limits.max_records() {
                return Err(PortabilityError::LimitExceeded {
                    kind: ArchiveLimitKind::Records,
                });
            }
            exported.push(record);
        }
        let manifest = ArchiveManifest {
            format_version: ARCHIVE_FORMAT_VERSION,
            schema_version,
            tenant: scope.tenant().cloned(),
            source_region: scope.region().clone(),
            record_count: exported.len() as u64,
        };
        Ok(Self {
            manifest,
            records: exported,
        })
    }

    /// Encodes the archive as JSON Lines: manifest first, then one record per
    /// line.
    pub fn to_json_lines(&self) -> Result<String, PortabilityError> {
        let mut output = encode_line(&self.manifest)?;
        for record in &self.records {
            output.push_str(&encode_line(record)?);
        }
        Ok(output)
    }

    /// Decodes and validates an archive, enforcing `limits`.
    ///
    /// The manifest's record count must match the number of decoded records, so
    /// a truncated archive is rejected instead of imported partially.
    pub fn from_json_lines(input: &str, limits: ArchiveLimits) -> Result<Self, PortabilityError> {
        let mut lines = input.lines();
        let manifest_line = lines.next().ok_or(PortabilityError::EmptyArchive)?;
        check_line(manifest_line, limits)?;
        let manifest: ArchiveManifest = decode_line(manifest_line)?;
        if manifest.format_version != ARCHIVE_FORMAT_VERSION {
            return Err(PortabilityError::UnsupportedFormatVersion {
                found: manifest.format_version,
            });
        }
        let mut records: Vec<ArchiveRecord<T>> = Vec::new();
        for line in lines {
            check_line(line, limits)?;
            if records.len() as u64 >= limits.max_records() {
                return Err(PortabilityError::LimitExceeded {
                    kind: ArchiveLimitKind::Records,
                });
            }
            let record: ArchiveRecord<T> = decode_line(line)?;
            if record.tenant() != manifest.tenant() {
                return Err(PortabilityError::ScopeDrift);
            }
            records.push(record);
        }
        if records.len() as u64 != manifest.record_count {
            return Err(PortabilityError::IncompleteArchive {
                expected: manifest.record_count,
                found: records.len() as u64,
            });
        }
        Ok(Self { manifest, records })
    }

    /// Imports the archive into `sink` after re-validating tenant scope, schema
    /// version, and residency.
    ///
    /// The tenant scope is checked first, so an archive exported for one tenant
    /// can never be imported as another. The source region stored in the
    /// manifest is the transfer source.
    pub fn import_into(
        &self,
        expected_tenant: Option<&TenantId>,
        destination: &RegionId,
        target_schema: SchemaVersion,
        gate: &ResidencyGate<'_>,
        sink: &mut impl ArchiveSink<T>,
    ) -> Result<(), PortabilityError> {
        if self.manifest.tenant() != expected_tenant {
            return Err(PortabilityError::TenantScopeMismatch);
        }
        if self.manifest.schema_version != target_schema {
            return Err(PortabilityError::SchemaVersionMismatch {
                exported: self.manifest.schema_version.get(),
                target: target_schema.get(),
            });
        }
        gate.authorize(
            self.manifest.tenant(),
            self.manifest.source_region(),
            destination,
        )?;
        for record in &self.records {
            if record.tenant() != expected_tenant {
                return Err(PortabilityError::ScopeDrift);
            }
            sink.accept(record)?;
        }
        Ok(())
    }
}

fn encode_line(value: &impl Serialize) -> Result<String, PortabilityError> {
    let mut line = serde_json::to_string(value)
        .map_err(|source| PortabilityError::MalformedArchive { source })?;
    line.push('\n');
    Ok(line)
}

fn decode_line<T: DeserializeOwned>(line: &str) -> Result<T, PortabilityError> {
    serde_json::from_str(line).map_err(|source| PortabilityError::MalformedArchive { source })
}

fn check_line(line: &str, limits: ArchiveLimits) -> Result<(), PortabilityError> {
    if line.len() > limits.max_record_bytes() {
        return Err(PortabilityError::LimitExceeded {
            kind: ArchiveLimitKind::RecordBytes,
        });
    }
    Ok(())
}
