//! Residency assignments and the transfer decision.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use axvora_tenancy::TenantId;

use super::{RegionId, ResidencyError, ResourceId, TransferAuditEvent, TransferAuditSink};

/// The regions a tenant or resource may occupy and transfer to.
#[derive(Clone, Debug)]
struct RegionGrant {
    home: RegionId,
    permitted_transfers: BTreeSet<RegionId>,
}

impl RegionGrant {
    fn allows(&self, region: &RegionId) -> bool {
        region == &self.home || self.permitted_transfers.contains(region)
    }
}

#[derive(Clone, Debug)]
struct TenantResidency {
    grant: RegionGrant,
    resources: BTreeMap<ResourceId, RegionGrant>,
}

/// A configurable, fail-closed residency policy.
///
/// Regions must be registered before they are referenced. A tenant assignment
/// defines a home region and the cross-region destinations it may transfer to;
/// a resource assignment narrows that scope for one resource family of one
/// tenant. Resource lookups are scoped inside the tenant, so one tenant's
/// assignment can never authorize another tenant's transfer.
#[derive(Clone, Debug, Default)]
pub struct ResidencyPolicy {
    known_regions: BTreeSet<RegionId>,
    tenants: BTreeMap<TenantId, TenantResidency>,
}

impl ResidencyPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a region as known. Unregistered regions are always denied.
    pub fn register_region(&mut self, region: RegionId) -> &mut Self {
        self.known_regions.insert(region);
        self
    }

    /// Assigns a tenant's home region and explicitly permitted transfer
    /// destinations.
    pub fn set_tenant(
        &mut self,
        tenant: TenantId,
        home: RegionId,
        permitted_transfers: impl IntoIterator<Item = RegionId>,
    ) -> Result<&mut Self, ResidencyError> {
        self.require_known(&home)?;
        let permitted_transfers = self.checked_regions(permitted_transfers)?;
        if self.tenants.contains_key(&tenant) {
            return Err(ResidencyError::DuplicateTenant);
        }
        self.tenants.insert(
            tenant,
            TenantResidency {
                grant: RegionGrant {
                    home,
                    permitted_transfers,
                },
                resources: BTreeMap::new(),
            },
        );
        Ok(self)
    }

    /// Narrows residency for one resource family of an assigned tenant.
    pub fn set_resource(
        &mut self,
        tenant: &TenantId,
        resource: ResourceId,
        home: RegionId,
        permitted_transfers: impl IntoIterator<Item = RegionId>,
    ) -> Result<&mut Self, ResidencyError> {
        self.require_known(&home)?;
        let permitted_transfers = self.checked_regions(permitted_transfers)?;
        let residency = self
            .tenants
            .get_mut(tenant)
            .ok_or(ResidencyError::UnknownTenant)?;
        if residency.resources.contains_key(&resource) {
            return Err(ResidencyError::DuplicateResource);
        }
        residency.resources.insert(
            resource,
            RegionGrant {
                home,
                permitted_transfers,
            },
        );
        Ok(self)
    }

    /// Decides whether a transfer is allowed. Every unknown or unpermitted
    /// input is denied.
    ///
    /// A resource-scoped request must satisfy the tenant grant *and* that
    /// resource's grant for both endpoints. A named resource without an
    /// assignment is denied rather than falling back to the tenant grant.
    pub fn decide(&self, request: &TransferRequest) -> TransferDecision {
        let Some(residency) = self.tenants.get(&request.tenant) else {
            return TransferDecision::Denied(TransferDenial::UnknownTenant);
        };
        if !self.known_regions.contains(&request.source)
            || !self.known_regions.contains(&request.destination)
        {
            return TransferDecision::Denied(TransferDenial::UnknownRegion);
        }
        let resource_grant = match &request.resource {
            Some(resource) => match residency.resources.get(resource) {
                Some(grant) => Some(grant),
                None => return TransferDecision::Denied(TransferDenial::ResourceNotAssigned),
            },
            None => None,
        };
        let tenant_grant = &residency.grant;
        if !tenant_grant.allows(&request.source)
            || resource_grant.is_some_and(|grant| !grant.allows(&request.source))
        {
            return TransferDecision::Denied(TransferDenial::SourceNotPermitted);
        }
        if request.source == request.destination {
            return TransferDecision::Allowed {
                cross_region: false,
            };
        }
        let destination_permitted =
            |grant: &RegionGrant| grant.permitted_transfers.contains(&request.destination);
        if !destination_permitted(tenant_grant)
            || resource_grant.is_some_and(|grant| !destination_permitted(grant))
        {
            TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted)
        } else {
            TransferDecision::Allowed { cross_region: true }
        }
    }

    /// Decides a transfer and returns the audit event that must be recorded.
    pub fn evaluate(&self, request: &TransferRequest) -> TransferAuditEvent {
        TransferAuditEvent::new(request, self.decide(request))
    }

    /// Decides a transfer, records the audit event in `sink`, and returns the
    /// decision. Both allowed and denied decisions are recorded.
    pub fn evaluate_and_record(
        &self,
        request: &TransferRequest,
        sink: &mut impl TransferAuditSink,
    ) -> TransferDecision {
        let event = self.evaluate(request);
        let decision = event.decision();
        sink.record(event);
        decision
    }

    fn require_known(&self, region: &RegionId) -> Result<(), ResidencyError> {
        if self.known_regions.contains(region) {
            Ok(())
        } else {
            Err(ResidencyError::UnknownRegion)
        }
    }

    fn checked_regions(
        &self,
        regions: impl IntoIterator<Item = RegionId>,
    ) -> Result<BTreeSet<RegionId>, ResidencyError> {
        let mut checked = BTreeSet::new();
        for region in regions {
            self.require_known(&region)?;
            checked.insert(region);
        }
        Ok(checked)
    }
}

/// A request to move one tenant's data, or one resource family of it, between
/// regions.
#[derive(Clone, Eq, PartialEq)]
pub struct TransferRequest {
    tenant: TenantId,
    resource: Option<ResourceId>,
    source: RegionId,
    destination: RegionId,
}

impl TransferRequest {
    pub fn new(tenant: TenantId, source: RegionId, destination: RegionId) -> Self {
        Self {
            tenant,
            resource: None,
            source,
            destination,
        }
    }

    /// Scopes the transfer to one resource family. A resource-scoped request
    /// requires a resource assignment for that tenant; without one it is
    /// denied instead of falling back to the tenant-level residency.
    pub fn for_resource(mut self, resource: ResourceId) -> Self {
        self.resource = Some(resource);
        self
    }

    pub fn tenant(&self) -> &TenantId {
        &self.tenant
    }

    pub fn resource(&self) -> Option<&ResourceId> {
        self.resource.as_ref()
    }

    pub fn source(&self) -> &RegionId {
        &self.source
    }

    pub fn destination(&self) -> &RegionId {
        &self.destination
    }
}

impl fmt::Debug for TransferRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Tenant and resource identifiers are omitted; only the regions and
        // whether a resource scope was supplied are safe to print.
        formatter
            .debug_struct("TransferRequest")
            .field("source", &self.source)
            .field("destination", &self.destination)
            .field("resource_scoped", &self.resource.is_some())
            .finish_non_exhaustive()
    }
}

/// Why a transfer was denied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferDenial {
    UnknownTenant,
    UnknownRegion,
    ResourceNotAssigned,
    SourceNotPermitted,
    CrossRegionNotPermitted,
}

/// The outcome of a transfer decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferDecision {
    Allowed { cross_region: bool },
    Denied(TransferDenial),
}

impl TransferDecision {
    pub fn is_allowed(self) -> bool {
        matches!(self, Self::Allowed { .. })
    }
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
