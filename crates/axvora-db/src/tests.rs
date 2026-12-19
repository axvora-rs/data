use super::*;
use async_trait::async_trait;
use std::{any::Any, sync::Arc};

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
