//! End-to-end residency policy behavior through the public crate surface.

use axvora_query::{
    RegionId, ResidencyError, ResidencyPolicy, ResourceId, TransferAuditEvent, TransferAuditLabel,
    TransferAuditSink, TransferDecision, TransferDenial, TransferRequest,
};
use axvora_tenancy::TenantId;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn tenant(id: &str) -> Result<TenantId, axvora_tenancy::TenancyError> {
    TenantId::new(id)
}

fn region(id: &str) -> Result<RegionId, ResidencyError> {
    RegionId::new(id)
}

fn resource(id: &str) -> Result<ResourceId, ResidencyError> {
    ResourceId::new(id)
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

#[derive(Default)]
struct Collector(Vec<TransferAuditEvent>);

impl TransferAuditSink for Collector {
    fn record(&mut self, event: TransferAuditEvent) {
        self.0.push(event);
    }
}

#[test]
fn allowed_same_region_transfer() -> TestResult {
    let policy = policy()?;
    let request = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("us-east-1")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Allowed {
            cross_region: false
        }
    );
    Ok(())
}

#[test]
fn allowed_explicitly_permitted_cross_region_transfer() -> TestResult {
    let policy = policy()?;
    let request = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Allowed { cross_region: true }
    );
    Ok(())
}

#[test]
fn denied_cross_region_transfer() -> TestResult {
    let policy = policy()?;
    let request =
        TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("ap-south-1")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted)
    );
    Ok(())
}

#[test]
fn unknown_region_is_denied() -> TestResult {
    let policy = policy()?;
    let request = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("mars-1")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Denied(TransferDenial::UnknownRegion)
    );
    Ok(())
}

#[test]
fn tenants_do_not_share_transfer_permissions() -> TestResult {
    let policy = policy()?;
    let globex = TransferRequest::new(
        tenant("globex")?,
        region("ap-south-1")?,
        region("eu-west-1")?,
    );
    assert_eq!(
        policy.decide(&globex),
        TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted)
    );
    let acme = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?);
    assert!(policy.decide(&acme).is_allowed());
    Ok(())
}

#[test]
fn transfer_decisions_are_logged_with_redacted_labels() -> TestResult {
    let mut policy = policy()?;
    policy.set_resource(
        &tenant("acme")?,
        resource("orders")?,
        region("us-east-1")?,
        [region("eu-west-1")?],
    )?;
    let mut collector = Collector::default();
    let allowed = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?)
        .for_resource(resource("orders")?);
    let denied = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("ap-south-1")?);

    policy.evaluate_and_record(&allowed, &mut collector);
    policy.evaluate_and_record(&denied, &mut collector);

    assert_eq!(collector.0.len(), 2);
    assert_eq!(
        collector.0[0].label(),
        TransferAuditLabel::AllowedCrossRegion
    );
    assert_eq!(
        collector.0[1].label(),
        TransferAuditLabel::DeniedCrossRegionNotPermitted
    );
    for event in &collector.0 {
        let label = event.to_string();
        assert!(label.starts_with("residency.transfer."));
        assert!(label.len() <= 64);
        assert!(!label.contains("acme"));
        assert!(!label.contains("orders"));
        let debug = format!("{event:?}");
        assert!(!debug.contains("acme"));
        assert!(!debug.contains("orders"));
    }
    Ok(())
}
