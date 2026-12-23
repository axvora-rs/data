//! Bounded audit labels for transfer decisions.

use std::fmt;

use axvora_tenancy::TenantId;

use super::{RegionId, ResourceId, TransferDecision, TransferDenial, TransferRequest};

/// A closed set of audit labels. Every label is a static, bounded string, so a
/// label can never carry resource contents or free-form request data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferAuditLabel {
    AllowedSameRegion,
    AllowedCrossRegion,
    DeniedUnknownTenant,
    DeniedUnknownRegion,
    DeniedResourceNotAssigned,
    DeniedSourceNotPermitted,
    DeniedCrossRegionNotPermitted,
}

impl TransferAuditLabel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AllowedSameRegion => "residency.transfer.allowed.same_region",
            Self::AllowedCrossRegion => "residency.transfer.allowed.cross_region",
            Self::DeniedUnknownTenant => "residency.transfer.denied.unknown_tenant",
            Self::DeniedUnknownRegion => "residency.transfer.denied.unknown_region",
            Self::DeniedResourceNotAssigned => "residency.transfer.denied.resource_not_assigned",
            Self::DeniedSourceNotPermitted => "residency.transfer.denied.source_not_permitted",
            Self::DeniedCrossRegionNotPermitted => {
                "residency.transfer.denied.cross_region_not_permitted"
            }
        }
    }

    pub fn is_allowed(self) -> bool {
        matches!(self, Self::AllowedSameRegion | Self::AllowedCrossRegion)
    }

    fn from_decision(decision: TransferDecision) -> Self {
        match decision {
            TransferDecision::Allowed {
                cross_region: false,
            } => Self::AllowedSameRegion,
            TransferDecision::Allowed { cross_region: true } => Self::AllowedCrossRegion,
            TransferDecision::Denied(TransferDenial::UnknownTenant) => Self::DeniedUnknownTenant,
            TransferDecision::Denied(TransferDenial::UnknownRegion) => Self::DeniedUnknownRegion,
            TransferDecision::Denied(TransferDenial::ResourceNotAssigned) => {
                Self::DeniedResourceNotAssigned
            }
            TransferDecision::Denied(TransferDenial::SourceNotPermitted) => {
                Self::DeniedSourceNotPermitted
            }
            TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted) => {
                Self::DeniedCrossRegionNotPermitted
            }
        }
    }
}

impl fmt::Display for TransferAuditLabel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Receives audit events. A deployment forwards them to its audit log.
pub trait TransferAuditSink {
    fn record(&mut self, event: TransferAuditEvent);
}

/// One recorded transfer decision.
///
/// The structured accessors expose the validated identifiers for a scoped
/// audit sink. The human-readable label and `Debug` output carry only closed
/// reason codes and region identifiers; tenant and resource values are never
/// printed.
#[derive(Clone, Eq, PartialEq)]
pub struct TransferAuditEvent {
    decision: TransferDecision,
    source: RegionId,
    destination: RegionId,
    tenant: TenantId,
    resource: Option<ResourceId>,
}

impl TransferAuditEvent {
    pub(crate) fn new(request: &TransferRequest, decision: TransferDecision) -> Self {
        Self {
            decision,
            source: request.source().clone(),
            destination: request.destination().clone(),
            tenant: request.tenant().clone(),
            resource: request.resource().cloned(),
        }
    }

    pub fn label(&self) -> TransferAuditLabel {
        TransferAuditLabel::from_decision(self.decision)
    }

    pub fn decision(&self) -> TransferDecision {
        self.decision
    }

    pub fn is_allowed(&self) -> bool {
        self.decision.is_allowed()
    }

    pub fn source(&self) -> &RegionId {
        &self.source
    }

    pub fn destination(&self) -> &RegionId {
        &self.destination
    }

    pub fn tenant(&self) -> &TenantId {
        &self.tenant
    }

    pub fn resource(&self) -> Option<&ResourceId> {
        self.resource.as_ref()
    }
}

impl fmt::Display for TransferAuditEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label().as_str())
    }
}

impl fmt::Debug for TransferAuditEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TransferAuditEvent")
            .field("label", &self.label())
            .field("source", &self.source)
            .field("destination", &self.destination)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod tests;
