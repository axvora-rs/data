use axvora_tenancy::TenantId;

use super::*;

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
fn acme_policy() -> Result<ResidencyPolicy, Box<dyn std::error::Error>> {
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
    Ok(policy)
}

#[test]
fn same_region_transfer_is_allowed() -> TestResult {
    let policy = acme_policy()?;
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
fn explicitly_permitted_cross_region_transfer_is_allowed() -> TestResult {
    let policy = acme_policy()?;
    let request = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Allowed { cross_region: true }
    );
    Ok(())
}

#[test]
fn unpermitted_cross_region_transfer_is_denied() -> TestResult {
    let policy = acme_policy()?;
    let request =
        TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("ap-south-1")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted)
    );
    Ok(())
}

#[test]
fn unregistered_region_is_denied() -> TestResult {
    let policy = acme_policy()?;
    let request = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("mars-1")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Denied(TransferDenial::UnknownRegion)
    );
    Ok(())
}

#[test]
fn unassigned_tenant_is_denied() -> TestResult {
    let policy = acme_policy()?;
    let request = TransferRequest::new(
        tenant("globex")?,
        region("us-east-1")?,
        region("us-east-1")?,
    );
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Denied(TransferDenial::UnknownTenant)
    );
    Ok(())
}

#[test]
fn source_outside_the_grant_is_denied() -> TestResult {
    let policy = acme_policy()?;
    let request =
        TransferRequest::new(tenant("acme")?, region("ap-south-1")?, region("us-east-1")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Denied(TransferDenial::SourceNotPermitted)
    );
    Ok(())
}

#[test]
fn a_resource_assignment_narrows_the_tenant_grant() -> TestResult {
    let mut policy = acme_policy()?;
    policy.set_resource(
        &tenant("acme")?,
        resource("orders")?,
        region("us-east-1")?,
        [],
    )?;
    // The tenant may transfer us-east-1 -> eu-west-1, but orders is pinned to
    // its home region and may not.
    let orders = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?)
        .for_resource(resource("orders")?);
    assert_eq!(
        policy.decide(&orders),
        TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted)
    );
    Ok(())
}

#[test]
fn unassigned_named_resource_is_denied() -> TestResult {
    let policy = acme_policy()?;
    // invoices has no resource assignment: it must not inherit the tenant grant.
    let invoices =
        TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?)
            .for_resource(resource("invoices")?);
    assert_eq!(
        policy.decide(&invoices),
        TransferDecision::Denied(TransferDenial::ResourceNotAssigned)
    );
    Ok(())
}

#[test]
fn a_resource_grant_never_widens_the_tenant_grant() -> TestResult {
    let mut policy = acme_policy()?;
    // orders permits a destination the tenant does not.
    policy.set_resource(
        &tenant("acme")?,
        resource("orders")?,
        region("us-east-1")?,
        [region("eu-west-1")?, region("ap-south-1")?],
    )?;
    let wider_destination =
        TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("ap-south-1")?)
            .for_resource(resource("orders")?);
    assert_eq!(
        policy.decide(&wider_destination),
        TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted)
    );

    // A resource whose home is outside the tenant grant cannot authorize it.
    policy.set_resource(
        &tenant("acme")?,
        resource("sessions")?,
        region("ap-south-1")?,
        [],
    )?;
    let wider_source = TransferRequest::new(
        tenant("acme")?,
        region("ap-south-1")?,
        region("ap-south-1")?,
    )
    .for_resource(resource("sessions")?);
    assert_eq!(
        policy.decide(&wider_source),
        TransferDecision::Denied(TransferDenial::SourceNotPermitted)
    );
    Ok(())
}

#[test]
fn a_transfer_must_satisfy_both_grants() -> TestResult {
    let mut policy = ResidencyPolicy::new();
    policy
        .register_region(region("us-east-1")?)
        .register_region(region("eu-west-1")?)
        .register_region(region("ap-south-1")?);
    // The tenant keeps both destinations, orders keeps only eu-west-1.
    policy.set_tenant(
        tenant("acme")?,
        region("us-east-1")?,
        [region("eu-west-1")?, region("ap-south-1")?],
    )?;
    policy.set_resource(
        &tenant("acme")?,
        resource("orders")?,
        region("us-east-1")?,
        [region("eu-west-1")?],
    )?;
    let allowed = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?)
        .for_resource(resource("orders")?);
    assert_eq!(
        policy.decide(&allowed),
        TransferDecision::Allowed { cross_region: true }
    );
    let denied = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("ap-south-1")?)
        .for_resource(resource("orders")?);
    assert_eq!(
        policy.decide(&denied),
        TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted)
    );
    Ok(())
}

#[test]
fn one_tenants_resource_assignment_never_authorizes_another() -> TestResult {
    let mut policy = acme_policy()?;
    policy.set_resource(
        &tenant("acme")?,
        resource("orders")?,
        region("us-east-1")?,
        [region("eu-west-1")?],
    )?;
    policy.register_region(region("sa-east-1")?).set_tenant(
        tenant("globex")?,
        region("us-east-1")?,
        [],
    )?;
    // globex has its own orders grant. If the lookup were global, acme's grant
    // would allow the transfer to eu-west-1.
    policy.set_resource(
        &tenant("globex")?,
        resource("orders")?,
        region("us-east-1")?,
        [],
    )?;
    let request = TransferRequest::new(
        tenant("globex")?,
        region("us-east-1")?,
        region("eu-west-1")?,
    )
    .for_resource(resource("orders")?);
    assert_eq!(
        policy.decide(&request),
        TransferDecision::Denied(TransferDenial::CrossRegionNotPermitted)
    );
    Ok(())
}

#[test]
fn configuration_rejects_unregistered_regions_and_duplicates() -> TestResult {
    let mut policy = acme_policy()?;
    assert_eq!(
        policy
            .set_tenant(tenant("globex")?, region("nowhere-1")?, [])
            .err(),
        Some(ResidencyError::UnknownRegion)
    );
    assert_eq!(
        policy
            .set_tenant(tenant("acme")?, region("us-east-1")?, [])
            .err(),
        Some(ResidencyError::DuplicateTenant)
    );
    policy.set_resource(
        &tenant("acme")?,
        resource("orders")?,
        region("us-east-1")?,
        [],
    )?;
    assert_eq!(
        policy
            .set_resource(
                &tenant("acme")?,
                resource("orders")?,
                region("us-east-1")?,
                []
            )
            .err(),
        Some(ResidencyError::DuplicateResource)
    );
    assert_eq!(
        policy
            .set_resource(
                &tenant("acme")?,
                resource("invoices")?,
                region("us-east-1")?,
                []
            )
            .err(),
        None
    );
    assert_eq!(
        policy
            .set_resource(
                &tenant("globex")?,
                resource("invoices")?,
                region("us-east-1")?,
                []
            )
            .err(),
        Some(ResidencyError::UnknownTenant)
    );
    Ok(())
}

#[test]
fn a_request_debug_omits_tenant_and_resource() -> TestResult {
    let request = TransferRequest::new(tenant("acme")?, region("us-east-1")?, region("eu-west-1")?)
        .for_resource(resource("orders")?);
    let debug = format!("{request:?}");
    assert!(debug.contains("us-east-1"));
    assert!(!debug.contains("acme"));
    assert!(!debug.contains("orders"));
    Ok(())
}
