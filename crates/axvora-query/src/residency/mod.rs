//! Data-sovereignty residency policy and controlled transfer decisions.
//!
//! A [`ResidencyPolicy`] records which regions may hold a tenant's data and
//! which cross-region transfers are explicitly permitted. Every decision fails
//! closed: an unknown tenant, an unregistered region, or an unpermitted
//! destination is denied rather than defaulted to a home region.
//!
//! Decisions are paired with a [`TransferAuditEvent`] whose label is a closed,
//! bounded string. Audit labels never embed resource contents or free-form
//! request data.

mod audit;
mod error;
mod identity;
mod policy;

pub use audit::{TransferAuditEvent, TransferAuditLabel, TransferAuditSink};
pub use error::ResidencyError;
pub use identity::{MAX_RESIDENCY_ID_BYTES, RegionId, ResourceId};
pub use policy::{ResidencyPolicy, TransferDecision, TransferDenial, TransferRequest};
