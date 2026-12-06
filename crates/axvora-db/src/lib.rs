//! Optional database contracts and provider integrations for AXVORA.
//!
//! The core package contains no database driver. Add provider features explicitly
//! (for example `sqlite`) and keep provider-native APIs available for operations
//! that do not fit a portable abstraction.

use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[cfg(feature = "migrations")]
mod migrations;
#[cfg(feature = "migrations")]
pub use migrations::{MigrationState, MigrationStatus};
#[cfg(feature = "mysql")]
pub mod mysql;
#[cfg(feature = "postgres")]
pub mod postgres;
#[cfg(feature = "sqlite")]
pub mod sqlite;
mod transaction;
pub use transaction::{DatabaseIdentity, DatabaseTransaction, TransactionIsolation};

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

fn is_valid_provider_id(value: &str) -> bool {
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

/// A non-SQL database family keeps its native semantics instead of pretending
/// to provide relational operations.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DatabaseFamily {
    Relational,
    Document,
    KeyValue,
    WideColumn,
    Analytical,
    Graph,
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

/// Operations a provider explicitly guarantees.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DatabaseCapability {
    ConnectionPool,
    NativeAsync,
    Transactions,
    Savepoints,
    Streaming,
    SchemaInspection,
    Migrations,
    Tls,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DatabaseCapabilities {
    pub family: DatabaseFamily,
    features: BTreeSet<DatabaseCapability>,
}

impl DatabaseCapabilities {
    pub fn new(family: DatabaseFamily) -> Self {
        Self {
            family,
            features: BTreeSet::new(),
        }
    }

    pub fn with(mut self, capability: DatabaseCapability) -> Self {
        self.features.insert(capability);
        self
    }

    pub fn supports(&self, capability: DatabaseCapability) -> bool {
        self.features.contains(&capability)
    }

    pub fn iter(&self) -> impl Iterator<Item = DatabaseCapability> + '_ {
        self.features.iter().copied()
    }
}

/// A provider factory registered at an application composition root.
#[async_trait]
pub trait DatabaseProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> DatabaseCapabilities;

    async fn connect(
        &self,
        config: &DatabaseConfig,
    ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError>;
}

/// A live database engine. Providers may expose their native handle via
/// [`DatabaseEngine::native_handle`] for provider-specific features.
#[async_trait]
pub trait DatabaseEngine: Any + Send + Sync {
    fn provider_id(&self) -> &'static str;
    fn capabilities(&self) -> DatabaseCapabilities;
    fn native_handle(&self) -> &dyn Any;
    /// Begins a transaction while retaining one connection until completion.
    /// Providers without transaction support keep the default unsupported result.
    async fn begin_transaction(&self) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
        Err(DatabaseError::UnsupportedCapability {
            driver: self.provider_id(),
            capability: "transactions",
        })
    }
    /// Begins a transaction with a requested isolation level. Providers that
    /// cannot honor the request must reject it instead of silently weakening it.
    async fn begin_transaction_with(
        &self,
        isolation: TransactionIsolation,
    ) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
        let _ = isolation;
        Err(DatabaseError::UnsupportedCapability {
            driver: self.provider_id(),
            capability: "transaction isolation selection",
        })
    }
    async fn health_check(&self) -> Result<(), DatabaseError>;
    async fn shutdown(&self);
}

/// Cloneable handle intended for service-scoped dependency injection.
#[derive(Clone)]
pub struct DatabaseHandle(Arc<dyn DatabaseEngine>);

impl DatabaseHandle {
    pub fn new(engine: Arc<dyn DatabaseEngine>) -> Self {
        Self(engine)
    }

    pub fn engine(&self) -> &dyn DatabaseEngine {
        self.0.as_ref()
    }

    /// Returns this database pool's opaque identity.
    pub fn identity(&self) -> DatabaseIdentity {
        DatabaseIdentity(Arc::as_ptr(&self.0) as *const () as usize)
    }

    /// Begins a transaction tagged with this handle's identity. Use this
    /// method when a transaction must be validated against its owning pool.
    pub async fn begin_transaction(&self) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
        let transaction = self.0.begin_transaction().await?;
        Ok(Box::new(IdentifiedTransaction {
            transaction,
            identity: self.identity(),
        }))
    }

    /// Begins a transaction with a requested isolation level, tagged with this
    /// handle's identity.
    pub async fn begin_transaction_with(
        &self,
        isolation: TransactionIsolation,
    ) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
        let transaction = self.0.begin_transaction_with(isolation).await?;
        Ok(Box::new(IdentifiedTransaction {
            transaction,
            identity: self.identity(),
        }))
    }
}

struct IdentifiedTransaction {
    transaction: Box<dyn DatabaseTransaction>,
    identity: DatabaseIdentity,
}

#[async_trait]
impl DatabaseTransaction for IdentifiedTransaction {
    fn provider_id(&self) -> &'static str {
        self.transaction.provider_id()
    }

    fn database_identity(&self) -> Option<DatabaseIdentity> {
        Some(self.identity)
    }

    fn native_connection(&mut self) -> &mut dyn Any {
        self.transaction.native_connection()
    }

    async fn savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        self.transaction.savepoint(name).await
    }

    async fn release_savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        self.transaction.release_savepoint(name).await
    }

    async fn rollback_to_savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        self.transaction.rollback_to_savepoint(name).await
    }

    async fn commit(self: Box<Self>) -> Result<(), DatabaseError> {
        self.transaction.commit().await
    }

    async fn rollback(self: Box<Self>) -> Result<(), DatabaseError> {
        self.transaction.rollback().await
    }
}

/// A validated, explicit provider registry. There is no global mutable registry.
#[derive(Default)]
pub struct ProviderRegistry {
    providers: BTreeMap<String, Arc<dyn DatabaseProvider>>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<P: DatabaseProvider + 'static>(
        &mut self,
        provider: P,
    ) -> Result<(), DatabaseError> {
        let id = provider.id();
        if !is_valid_provider_id(id) {
            return Err(DatabaseError::InvalidConfig("provider id is invalid"));
        }
        if self.providers.contains_key(id) {
            return Err(DatabaseError::DuplicateProvider(id.to_owned()));
        }
        self.providers.insert(id.to_owned(), Arc::new(provider));
        Ok(())
    }

    pub fn provider_ids(&self) -> impl Iterator<Item = &str> {
        self.providers.keys().map(String::as_str)
    }

    pub async fn connect(
        &self,
        config: &DatabaseConfig,
    ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
        config.validate()?;
        let driver = config.provider_id()?;
        let provider = self
            .providers
            .get(driver)
            .ok_or(DatabaseError::UnknownProvider)?;
        let engine = provider.connect(config).await?;
        let expected = provider.capabilities();
        let actual = engine.capabilities();
        if engine.provider_id() != provider.id() {
            engine.shutdown().await;
            return Err(DatabaseError::ProviderIdentityMismatch);
        }
        if expected.family != actual.family
            || expected.iter().collect::<BTreeSet<_>>() != actual.iter().collect::<BTreeSet<_>>()
        {
            engine.shutdown().await;
            return Err(DatabaseError::ProviderCapabilityMismatch);
        }
        Ok(engine)
    }
}

/// Errors deliberately avoid embedding provider messages because those may
/// contain connection URLs or credentials.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum DatabaseError {
    #[error("invalid database identifier")]
    InvalidId,
    #[error("invalid database configuration: {0}")]
    InvalidConfig(&'static str),
    #[error("a provider with this identifier is already registered: {0}")]
    DuplicateProvider(String),
    #[error("a database with this identifier is already configured: {0}")]
    DuplicateDatabase(DatabaseId),
    #[error(
        "configured pools request {requested} connections, exceeding the process budget of {maximum}"
    )]
    ConnectionBudgetExceeded { requested: u64, maximum: u64 },
    #[error("provider engine capabilities differ from its registered declaration")]
    ProviderCapabilityMismatch,
    #[error("provider engine identity differs from its registered provider")]
    ProviderIdentityMismatch,
    #[error("provider `{provider}` does not support requested TLS mode `{mode}`")]
    UnsupportedTlsMode {
        provider: &'static str,
        mode: &'static str,
    },
    #[error("no registered provider matches this database configuration")]
    UnknownProvider,
    #[error("provider `{driver}` does not support `{capability}`")]
    UnsupportedCapability {
        driver: &'static str,
        capability: &'static str,
    },
    #[error("database provider `{driver}` failed while committing; outcome is unknown")]
    CommitOutcomeUnknown { driver: &'static str },
    #[error("migration history is inconsistent at version {version}")]
    MigrationHistoryDrift { version: i64 },
    #[error("migration source for `{driver}` has an ambiguous version {version}")]
    MigrationSourceInvalid { driver: &'static str, version: i64 },
    #[error("migration {version} has no reversible down migration")]
    MigrationNotReversible { version: i64 },
    #[error("migration rollback target {version} is not an applied version")]
    MigrationTargetNotApplied { version: i64 },
    #[error("migration history is dirty at version {version}")]
    DirtyMigration { version: i64 },
    #[error("savepoint name is invalid")]
    InvalidSavepointName,
    #[error("database provider operation failed ({driver}: {operation})")]
    Provider {
        driver: &'static str,
        operation: &'static str,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_debug_redacts_credentials() -> Result<(), DatabaseError> {
        let config = DatabaseConfig::new(
            DatabaseId::new("users")?,
            "postgres://user:secret@example.test/users",
        )?;

        let debug = format!("{config:?}");
        assert!(debug.contains("[REDACTED]"));
        assert!(!debug.contains("secret"));
        assert!(!debug.contains("example.test"));
        assert!(debug.contains("DriverDefault"));
        Ok(())
    }

    #[test]
    fn config_deserializes_tls_policy_from_toml() -> Result<(), Box<dyn std::error::Error>> {
        let config: DatabaseConfig = toml::from_str(
            r#"
                id = "orders"
                driver = "postgres"
                url = "postgres://user:secret@db.example/orders"
                tls_mode = "verify_identity"
                max_connections = 12
                acquire_timeout_seconds = 8
            "#,
        )?;

        assert_eq!(config.id.as_str(), "orders");
        assert_eq!(config.driver.as_deref(), Some("postgres"));
        assert_eq!(config.tls_mode, DatabaseTlsMode::VerifyIdentity);
        assert_eq!(config.max_connections, 12);
        assert!(format!("{config:?}").contains("[REDACTED]"));
        Ok(())
    }

    #[test]
    fn rejects_invalid_and_duplicate_provider_ids() -> Result<(), DatabaseError> {
        assert!(matches!(
            DatabaseId::new("Users"),
            Err(DatabaseError::InvalidId)
        ));

        #[derive(Clone, Copy)]
        struct TestProvider;

        #[async_trait]
        impl DatabaseProvider for TestProvider {
            fn id(&self) -> &'static str {
                "test"
            }

            fn capabilities(&self) -> DatabaseCapabilities {
                DatabaseCapabilities::new(DatabaseFamily::KeyValue)
            }

            async fn connect(
                &self,
                _config: &DatabaseConfig,
            ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
                unreachable!("registry test does not connect")
            }
        }

        let mut registry = ProviderRegistry::new();
        registry.register(TestProvider)?;
        assert!(matches!(
            registry.register(TestProvider),
            Err(DatabaseError::DuplicateProvider(id)) if id == "test"
        ));
        Ok(())
    }

    #[tokio::test]
    async fn mismatched_provider_engine_identity_is_rejected_and_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct MismatchedEngine(Arc<AtomicUsize>);

        #[async_trait]
        impl DatabaseEngine for MismatchedEngine {
            fn provider_id(&self) -> &'static str {
                "other"
            }

            fn capabilities(&self) -> DatabaseCapabilities {
                DatabaseCapabilities::new(DatabaseFamily::KeyValue)
            }

            fn native_handle(&self) -> &dyn Any {
                self
            }

            async fn health_check(&self) -> Result<(), DatabaseError> {
                Ok(())
            }

            async fn shutdown(&self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        struct TestProvider(Arc<AtomicUsize>);

        #[async_trait]
        impl DatabaseProvider for TestProvider {
            fn id(&self) -> &'static str {
                "test"
            }

            fn capabilities(&self) -> DatabaseCapabilities {
                DatabaseCapabilities::new(DatabaseFamily::KeyValue)
            }

            async fn connect(
                &self,
                _config: &DatabaseConfig,
            ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
                Ok(Arc::new(MismatchedEngine(Arc::clone(&self.0))) as Arc<dyn DatabaseEngine>)
            }
        }

        let shutdowns = Arc::new(AtomicUsize::new(0));
        let mut registry = ProviderRegistry::new();
        registry.register(TestProvider(Arc::clone(&shutdowns)))?;
        let mut config = DatabaseConfig::new(DatabaseId::new("test-db")?, "test://local")?;
        config.driver = Some("test".to_owned());

        assert!(matches!(
            registry.connect(&config).await,
            Err(DatabaseError::ProviderIdentityMismatch)
        ));
        assert_eq!(shutdowns.load(Ordering::Relaxed), 1);
        Ok(())
    }
}
