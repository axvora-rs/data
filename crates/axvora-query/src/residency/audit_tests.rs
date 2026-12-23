use axvora_tenancy::TenantId;

use super::*;
use crate::residency::{ResidencyError, ResidencyPolicy, TransferDecision, TransferDenial};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Default)]
struct Collector(Vec<TransferAuditEvent>);

impl TransferAuditSink for Collector {
    fn record(&mut self, event: TransferAuditEvent) {
        self.0.push(event);
    }
}

fn tenant(id: &str) -> Result<TenantId, axvora_tenancy::TenancyError> {
    TenantId::new(id)
}

fn region(id: &str) -> Result<RegionId, ResidencyError> {
    RegionId::new(id)
}

fn resource(id: &str) -> Result<ResourceId, ResidencyError> {
    ResourceId::new(id)
}

fn policy() -> Result<ResidencyPolicy, Box<dyn std::error::Error>> {
    let mut policy = ResidencyPolicy::new();
    policy
        .register_region(region("us-east-1")?)
        .register_region(region("eu-west-1")?)
        .set_tenant(
            tenant("acme")?,
            region("us-east-1")?,
            [region("eu-west-1")?],
        )?;
    Ok(policy)
}

#[test]
fn every_decision_maps_to_a_closed_label() {
    assert_eq!(
        TransferAuditLabel::from_decision(TransferDecision::Allowed {
            cross_region: false
        }),
        TransferAuditLabel::AllowedSameRegion
    );
    assert_eq!(
        TransferAuditLabel::from_decision(TransferDecision::Allowed { cross_region: true }),
        TransferAuditLabel::AllowedCrossRegion
    );
    assert_eq!(
        TransferAuditLabel::from_decision(TransferDecision::Denied(TransferDenial::UnknownTenant)),
        TransferAuditLabel::DeniedUnknownTenant
    );
    assert_eq!(
        TransferAuditLabel::from_decision(TransferDecision::Denied(TransferDenial::UnknownRegion)),
        TransferAuditLabel::DeniedUnknownRegion
    );
    assert_eq!(
        TransferAuditLabel::from_decision(TransferDecision::Denied(
            TransferDenial::ResourceNotAssigned
        )),
        TransferAuditLabel::DeniedResourceNotAssigned
    );
    assert_eq!(
        TransferAuditLabel::from_decision(TransferDecision::Denied(
            TransferDenial::SourceNotPermitted
        )),
        TransferAuditLabel::DeniedSourceNotPermitted
    );
    assert_eq!(
        TransferAuditLabel::from_decision(TransferDecision::Denied(
            TransferDenial::CrossRegionNotPermitted
        )),
        TransferAuditLabel::DeniedCrossRegionNotPermitted
    );
}

#[test]
fn allowed_and_denied_decisions_are_recorded() -> TestResult {
    let policy = policy()?;
    let mut collector = Collector::default();
    let allowed = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?);
    // An unregistered destination is denied.
    let denied = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("mars-1")?);

    assert_eq!(
        policy.evaluate_and_record(&allowed, &mut collector),
        TransferDecision::Allowed { cross_region: true }
    );
    assert_eq!(
        policy.evaluate_and_record(&denied, &mut collector),
        TransferDecision::Denied(TransferDenial::UnknownRegion)
    );
    assert_eq!(collector.0.len(), 2);
    assert_eq!(
        collector.0[0].label(),
        TransferAuditLabel::AllowedCrossRegion
    );
    assert_eq!(
        collector.0[1].label(),
        TransferAuditLabel::DeniedUnknownRegion
    );
    assert!(collector.0[0].is_allowed());
    assert!(!collector.0[1].is_allowed());
    Ok(())
}

#[test]
fn audit_labels_are_bounded_and_redacted() -> TestResult {
    let mut policy = policy()?;
    policy.set_resource(
        &tenant("acme")?,
        resource("orders")?,
        region("us-east-1")?,
        [region("eu-west-1")?],
    )?;
    let request = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?)
        .for_resource(resource("orders")?);
    let event = policy.evaluate(&request);

    let label = event.label().as_str();
    assert_eq!(label, "residency.transfer.allowed.cross_region");
    assert!(label.len() <= 64);
    assert_eq!(event.to_string(), label);

    let debug = format!("{event:?}");
    assert!(debug.contains("us-east-1"));
    assert!(debug.contains("eu-west-1"));
    assert!(!debug.contains("acme"));
    assert!(!debug.contains("orders"));
    Ok(())
}

#[test]
fn audit_accessors_expose_validated_identifiers() -> TestResult {
    let policy = policy()?;
    let request = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?);
    let event = policy.evaluate(&request);
    assert_eq!(event.tenant().as_str(), "acme");
    assert_eq!(event.source().as_str(), "us-east-1");
    assert_eq!(event.destination().as_str(), "eu-west-1");
    assert_eq!(event.resource(), None);
    Ok(())
}
