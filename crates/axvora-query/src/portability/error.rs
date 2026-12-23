use thiserror::Error;

use crate::residency::TransferDenial;

/// Which configured archive bound was exceeded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveLimitKind {
    Records,
    RecordBytes,
}

/// Errors raised while exporting, encoding, decoding, or importing an archive.
///
/// Variants carry bounded reason codes and version numbers only. Record
/// payloads and tenant identifiers are never embedded in a message.
#[derive(Error)]
pub enum PortabilityError {
    #[error("archive limits must be non-zero")]
    InvalidLimits,
    #[error("archive exceeds its configured {kind:?} limit")]
    LimitExceeded { kind: ArchiveLimitKind },
    #[error("archive input is empty")]
    EmptyArchive,
    #[error("archive line is not valid JSON")]
    MalformedArchive {
        #[source]
        source: serde_json::Error,
    },
    #[error("archive format version {found} is not supported")]
    UnsupportedFormatVersion { found: u16 },
    #[error("archive is incomplete: manifest declares {expected} records, found {found}")]
    IncompleteArchive { expected: u64, found: u64 },
    #[error("record tenant does not match the archive scope")]
    ScopeDrift,
    #[error("archive tenant scope does not match the requested import scope")]
    TenantScopeMismatch,
    #[error("archive schema version {exported} does not match the target schema version {target}")]
    SchemaVersionMismatch { exported: u64, target: u64 },
    #[error("transfer is denied by residency policy: {0:?}")]
    ResidencyDenied(TransferDenial),
    #[error("tenant-less data may not cross regions")]
    UnscopedCrossRegionTransfer,
    #[error("archive sink rejected a record")]
    Sink {
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl std::fmt::Debug for PortabilityError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Sources may describe stored data; keep Debug to the bounded message
        // while Error::source() stays available for classification.
        formatter
            .debug_tuple("PortabilityError")
            .field(&self.to_string())
            .finish()
    }
}
