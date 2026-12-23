use axvora_tenancy::TenantId;

use super::PortabilityError;
use crate::residency::{RegionId, ResidencyPolicy, TransferDecision, TransferRequest};

/// Authorizes moving one tenant scope between regions during export/import.
///
/// The gate wraps the residency policy instead of duplicating it, so archive
/// transfers and direct transfers share exactly one decision procedure. Every
/// outcome is fail-closed: anything the policy does not explicitly allow is
/// denied.
pub struct ResidencyGate<'a> {
    policy: &'a ResidencyPolicy,
}

impl<'a> ResidencyGate<'a> {
    pub fn new(policy: &'a ResidencyPolicy) -> Self {
        Self { policy }
    }

    /// Returns the allowed decision or a bounded denial reason.
    ///
    /// Tenant-scoped data always consults the policy, even for a same-region
    /// transfer, so an unassigned tenant is denied. Tenant-less data has no
    /// residency assignment to consult: it may stay in its region but may
    /// never cross one.
    pub fn authorize(
        &self,
        tenant: Option<&TenantId>,
        source: &RegionId,
        destination: &RegionId,
    ) -> Result<TransferDecision, PortabilityError> {
        let Some(tenant) = tenant else {
            return if source == destination {
                Ok(TransferDecision::Allowed {
                    cross_region: false,
                })
            } else {
                Err(PortabilityError::UnscopedCrossRegionTransfer)
            };
        };
        let request = TransferRequest::new(tenant.clone(), source.clone(), destination.clone());
        match self.policy.decide(&request) {
            TransferDecision::Allowed { cross_region } => {
                Ok(TransferDecision::Allowed { cross_region })
            }
            TransferDecision::Denied(reason) => Err(PortabilityError::ResidencyDenied(reason)),
        }
    }
}
