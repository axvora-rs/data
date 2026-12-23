use thiserror::Error;

/// Errors raised while validating residency identities or configuration.
///
/// Variants deliberately carry no identifier values: region and resource names
/// are deployment input and are kept out of diagnostics.
#[derive(Clone, Debug, Eq, PartialEq, Error)]
pub enum ResidencyError {
    #[error("region identifier is invalid")]
    InvalidRegionId,
    #[error("resource identifier is invalid")]
    InvalidResourceId,
    #[error("region is not registered in the residency policy")]
    UnknownRegion,
    #[error("tenant already has a residency assignment")]
    DuplicateTenant,
    #[error("resource already has a residency assignment for this tenant")]
    DuplicateResource,
    #[error("tenant has no residency assignment")]
    UnknownTenant,
}
