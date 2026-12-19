use super::error::DatabaseError;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    time::Duration,
};

/// A validated name for a configured database.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DatabaseId(String);

impl DatabaseId {
    pub fn new(value: impl Into<String>) -> Result<Self, DatabaseError> {
        let value = value.into();
        if value.is_empty()
            || !value.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte)
            })
        {
            return Err(DatabaseError::InvalidId);
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for DatabaseId {
    type Error = DatabaseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<DatabaseId> for String {
    fn from(value: DatabaseId) -> Self {
        value.0
    }
}

impl fmt::Display for DatabaseId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A database declaration. The URL is intentionally omitted from debug output.
#[derive(Clone, Deserialize)]
pub struct DatabaseConfig {
    pub id: DatabaseId,
    /// Optional explicit provider name. If omitted, a provider may be selected
    /// from the URL scheme when that scheme maps to exactly one registered driver.
    #[serde(default)]
    pub driver: Option<String>,
    pub url: String,
    /// TLS policy for providers that support TLS. `DriverDefault` maps to
    /// certificate and hostname verification in the built-in remote SQL drivers.
    #[serde(default)]
    pub tls_mode: DatabaseTlsMode,
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,
    #[serde(default = "default_acquire_timeout_seconds")]
    pub acquire_timeout_seconds: u64,
}

impl DatabaseConfig {
    pub fn new(id: DatabaseId, url: impl Into<String>) -> Result<Self, DatabaseError> {
        let config = Self {
            id,
            driver: None,
            url: url.into(),
            tls_mode: DatabaseTlsMode::DriverDefault,
            max_connections: default_max_connections(),
            acquire_timeout_seconds: default_acquire_timeout_seconds(),
        };
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), DatabaseError> {
        if self.url.trim().is_empty() {
            return Err(DatabaseError::InvalidConfig("database URL is empty"));
        }
        if self.max_connections == 0 {
            return Err(DatabaseError::InvalidConfig(
                "max_connections must be greater than zero",
            ));
        }
        if self.acquire_timeout_seconds == 0 {
            return Err(DatabaseError::InvalidConfig(
                "acquire_timeout_seconds must be greater than zero",
            ));
        }
        if self
            .driver
            .as_ref()
            .is_some_and(|driver| !is_valid_provider_id(driver))
        {
            return Err(DatabaseError::InvalidConfig("driver name is invalid"));
        }
        Ok(())
    }

    pub fn acquire_timeout(&self) -> Duration {
        Duration::from_secs(self.acquire_timeout_seconds)
    }

    /// Resolves the explicitly selected provider or a supported URL scheme.
    pub fn provider_id(&self) -> Result<&str, DatabaseError> {
        if let Some(driver) = self.driver.as_deref() {
            return Ok(driver);
        }
        let scheme = self
            .url
            .split_once(':')
            .map(|(scheme, _)| scheme)
            .ok_or(DatabaseError::UnknownProvider)?;
        match scheme {
            "postgres" | "postgresql" => Ok("postgres"),
            "mysql" | "mariadb" => Ok("mysql"),
            "sqlite" => Ok("sqlite"),
            "mongodb" | "mongodb+srv" => Ok("mongodb"),
            "redis" | "rediss" => Ok("redis"),
            "clickhouse" => Ok("clickhouse"),
            "duckdb" => Ok("duckdb"),
            _ => Err(DatabaseError::UnknownProvider),
        }
    }
}

impl fmt::Debug for DatabaseConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DatabaseConfig")
            .field("id", &self.id)
            .field("driver", &self.driver)
            .field("url", &"[REDACTED]")
            .field("tls_mode", &self.tls_mode)
            .field("max_connections", &self.max_connections)
            .field("acquire_timeout_seconds", &self.acquire_timeout_seconds)
            .finish()
    }
}

fn default_max_connections() -> u32 {
    10
}

fn default_acquire_timeout_seconds() -> u64 {
    30
}

pub(crate) fn is_valid_provider_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
}

/// A named set of database declarations, suitable for application-level
/// validation before providers are initialized.
#[derive(Clone, Debug, Default)]
pub struct DatabaseCatalog {
    configs: BTreeMap<DatabaseId, DatabaseConfig>,
}

impl DatabaseCatalog {
    pub fn new(configs: impl IntoIterator<Item = DatabaseConfig>) -> Result<Self, DatabaseError> {
        let mut catalog = Self::default();
        for config in configs {
            config.validate()?;
            let id = config.id.clone();
            if catalog.configs.insert(id.clone(), config).is_some() {
                return Err(DatabaseError::DuplicateDatabase(id));
            }
        }
        Ok(catalog)
    }

    pub fn get(&self, id: &DatabaseId) -> Option<&DatabaseConfig> {
        self.configs.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&DatabaseId, &DatabaseConfig)> {
        self.configs.iter()
    }

    /// Validates a process-wide connection budget across all configured pools.
    pub fn validate_connection_budget(&self, maximum: u64) -> Result<(), DatabaseError> {
        self.validate_connection_budget_for(self.configs.keys(), maximum)
    }

    pub fn validate_connection_budget_for<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a DatabaseId>,
        maximum: u64,
    ) -> Result<(), DatabaseError> {
        let unique_ids = ids.into_iter().collect::<BTreeSet<_>>();
        let requested: u64 = unique_ids
            .into_iter()
            .filter_map(|id| self.configs.get(id))
            .map(|config| u64::from(config.max_connections))
            .sum();
        if requested > maximum {
            return Err(DatabaseError::ConnectionBudgetExceeded { requested, maximum });
        }
        Ok(())
    }
}

/// TLS behavior requested from a provider that supports encrypted transport.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseTlsMode {
    /// Let the provider select its secure default. Built-in PostgreSQL and
    /// MySQL providers verify the certificate identity in this mode.
    #[default]
    DriverDefault,
    Disabled,
    Prefer,
    Require,
    VerifyCertificate,
    VerifyIdentity,
}
