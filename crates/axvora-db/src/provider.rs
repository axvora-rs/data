use super::capability::DatabaseCapabilities;
use super::config::{DatabaseConfig, is_valid_provider_id};
use super::error::DatabaseError;
use super::transaction::{DatabaseIdentity, DatabaseTransaction, TransactionIsolation};
use async_trait::async_trait;
use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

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
            _engine: self.0.clone(),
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
            _engine: self.0.clone(),
            identity: self.identity(),
        }))
    }
}

struct IdentifiedTransaction {
    transaction: Box<dyn DatabaseTransaction>,
    // Keep the allocation behind the pointer-derived identity alive for the
    // full transaction lifetime, preventing identity reuse after handle drop.
    _engine: Arc<dyn DatabaseEngine>,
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
