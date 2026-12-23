//! Provider-neutral dataset export and import.
//!
//! A [`DatasetArchive`] is a bounded, self-describing snapshot of one tenant
//! scope: a manifest carrying the archive format version, the source schema
//! version, the owning tenant (or no tenant), and the source region, followed
//! by records that each embed their owner identity. The wire format is JSON
//! Lines, so any backend that can read and write text can produce or consume an
//! archive without sharing a driver.
//!
//! Every export and import is authorized by a [`ResidencyGate`] before a single
//! record is read or written. The gate fails closed: an unknown tenant, an
//! unregistered region, or an unpermitted destination is denied, and
//! tenant-less data may never cross regions because no residency assignment
//! can exist for it.
//!
//! Imports re-validate the archive against the requested tenant scope and the
//! target schema version, so an archive exported for one tenant can never be
//! imported into another. Sinks own atomicity: an [`ArchiveSink`] should apply
//! each accepted record inside the caller's transaction.

mod archive;
mod error;
mod gate;

pub use archive::{
    ARCHIVE_FORMAT_VERSION, ArchiveLimits, ArchiveManifest, ArchiveRecord, ArchiveScope,
    ArchiveSink, DatasetArchive, SchemaVersion,
};
pub use error::{ArchiveLimitKind, PortabilityError};
pub use gate::ResidencyGate;

#[cfg(test)]
#[path = "archive_tests.rs"]
mod tests;
