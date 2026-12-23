//! Validated region and resource identities.
//!
//! Region and resource names are deployment input, so each is a newtype with a
//! restricted charset and a hard length bound. There is deliberately no
//! [`Default`] region and no sentinel value: every operation must name a region
//! explicitly, so an omitted region cannot silently resolve to a home region.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::ResidencyError;

/// Longest accepted region or resource identifier.
pub const MAX_RESIDENCY_ID_BYTES: usize = 64;

fn is_valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_RESIDENCY_ID_BYTES
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
}

/// A validated data-residency region such as `eu-west-1`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RegionId(String);

impl RegionId {
    pub fn new(value: impl Into<String>) -> Result<Self, ResidencyError> {
        let value = value.into();
        if !is_valid_identifier(&value) {
            return Err(ResidencyError::InvalidRegionId);
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RegionId {
    type Error = ResidencyError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<RegionId> for String {
    fn from(value: RegionId) -> Self {
        value.0
    }
}

impl fmt::Display for RegionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A validated resource family such as `orders` or `audit-log`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ResourceId(String);

impl ResourceId {
    pub fn new(value: impl Into<String>) -> Result<Self, ResidencyError> {
        let value = value.into();
        if !is_valid_identifier(&value) {
            return Err(ResidencyError::InvalidResourceId);
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ResourceId {
    type Error = ResidencyError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<ResourceId> for String {
    fn from(value: ResourceId) -> Self {
        value.0
    }
}

impl fmt::Display for ResourceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_regions_round_trip_through_serde() -> Result<(), Box<dyn std::error::Error>> {
        let region = RegionId::new("eu-west-1")?;
        let encoded = serde_json::to_string(&region)?;
        assert_eq!(encoded, "\"eu-west-1\"");
        assert_eq!(serde_json::from_str::<RegionId>(&encoded)?, region);
        Ok(())
    }

    #[test]
    fn invalid_regions_are_rejected() {
        for value in ["", "EU-west", "eu west", "eu.west", &"a".repeat(65)] {
            assert_eq!(RegionId::new(value), Err(ResidencyError::InvalidRegionId));
        }
    }

    #[test]
    fn invalid_resources_are_rejected() {
        for value in ["", "Orders", "orders/2026", &"a".repeat(65)] {
            assert_eq!(
                ResourceId::new(value),
                Err(ResidencyError::InvalidResourceId)
            );
        }
    }
}
