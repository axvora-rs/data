use super::*;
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

    #[test]
    fn identifiers_enforce_grammar_and_length_bound() -> Result<(), DatabaseError> {
        assert!(DatabaseId::new("a_b-9").is_ok());
        assert!(DatabaseId::new("0123").is_ok());
        assert!(DatabaseId::new("a.b").is_err());
        assert!(DatabaseId::new("a b").is_err());
        assert!(DatabaseId::new("A").is_err());
        assert!(DatabaseId::new("a".repeat(128)).is_ok());
        assert!(matches!(
            DatabaseId::new("a".repeat(129)),
            Err(DatabaseError::InvalidId)
        ));
        assert!(matches!(DatabaseId::new(""), Err(DatabaseError::InvalidId)));
        Ok(())
    }

    #[test]
    fn provider_is_derived_from_url_scheme_aliases() -> Result<(), DatabaseError> {
        let cases = [
            ("postgres://db/app", "postgres"),
            ("postgresql://db/app", "postgres"),
            ("mysql://db/app", "mysql"),
            ("mariadb://db/app", "mysql"),
            ("sqlite::memory:", "sqlite"),
            ("mongodb+srv://db/app", "mongodb"),
            ("rediss://cache", "redis"),
            ("clickhouse://warehouse", "clickhouse"),
            ("duckdb://analytics", "duckdb"),
        ];
        for (url, expected) in cases {
            let config = DatabaseConfig::new(DatabaseId::new("db")?, url)?;
            assert_eq!(config.provider_id()?, expected, "url {url}");
            assert_eq!(config.acquire_timeout().as_secs(), 30);
        }

        let unknown = DatabaseConfig::new(DatabaseId::new("db")?, "warehouse://local")?;
        assert!(matches!(
            unknown.provider_id(),
            Err(DatabaseError::UnknownProvider)
        ));
        let schemeless = DatabaseConfig::new(DatabaseId::new("db")?, "local-file.db")?;
        assert!(matches!(
            schemeless.provider_id(),
            Err(DatabaseError::UnknownProvider)
        ));
        Ok(())
    }

    #[test]
    fn explicit_driver_overrides_url_scheme() -> Result<(), DatabaseError> {
        let mut config = DatabaseConfig::new(DatabaseId::new("db")?, "postgres://db/app")?;
        config.driver = Some("cockroach".to_owned());
        assert_eq!(config.provider_id()?, "cockroach");

        config.driver = Some("Cockroach".to_owned());
        assert!(matches!(
            config.validate(),
            Err(DatabaseError::InvalidConfig(_))
        ));
        Ok(())
    }

    #[test]
    fn catalog_rejects_duplicates_and_validates_budget() -> Result<(), DatabaseError> {
        let mut orders = DatabaseConfig::new(DatabaseId::new("orders")?, "sqlite:orders.db")?;
        orders.max_connections = 4;
        let mut audit = DatabaseConfig::new(DatabaseId::new("audit")?, "sqlite:audit.db")?;
        audit.max_connections = 5;
        let catalog = DatabaseCatalog::new([orders.clone(), audit])?;

        let orders_id = DatabaseId::new("orders")?;
        assert_eq!(
            catalog.get(&orders_id).map(DatabaseConfig::provider_id),
            Some(Ok("sqlite"))
        );
        assert_eq!(
            catalog
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["audit", "orders"]
        );
        assert!(catalog.validate_connection_budget(9).is_ok());
        assert!(matches!(
            catalog.validate_connection_budget(8),
            Err(DatabaseError::ConnectionBudgetExceeded {
                requested: 9,
                maximum: 8
            })
        ));

        let ghost = DatabaseId::new("ghost")?;
        assert!(catalog.validate_connection_budget_for([&ghost], 0).is_ok());

        assert!(matches!(
            DatabaseCatalog::new([orders.clone(), orders]),
            Err(DatabaseError::DuplicateDatabase(id)) if id.as_str() == "orders"
        ));
        Ok(())
    }

    #[test]
    fn capabilities_are_sorted_and_queryable() {
        let capabilities = DatabaseCapabilities::new(DatabaseFamily::Relational)
            .with(DatabaseCapability::Tls)
            .with(DatabaseCapability::Transactions)
            .with(DatabaseCapability::Transactions);
        assert!(capabilities.supports(DatabaseCapability::Transactions));
        assert!(!capabilities.supports(DatabaseCapability::Savepoints));
        assert_eq!(
            capabilities.iter().collect::<Vec<_>>(),
            [DatabaseCapability::Transactions, DatabaseCapability::Tls,]
        );
    }

    struct CapabilityProvider;

    struct PerTransactionEngine;

    struct NullTransaction;

    #[async_trait]
    impl DatabaseTransaction for NullTransaction {
        fn provider_id(&self) -> &'static str {
            "test"
        }

        fn native_connection(&mut self) -> &mut dyn Any {
            self
        }

        async fn commit(self: Box<Self>) -> Result<(), DatabaseError> {
            Ok(())
        }

        async fn rollback(self: Box<Self>) -> Result<(), DatabaseError> {
            Ok(())
        }
    }

    #[async_trait]
    impl DatabaseEngine for PerTransactionEngine {
        fn provider_id(&self) -> &'static str {
            "test"
        }

        fn capabilities(&self) -> DatabaseCapabilities {
            DatabaseCapabilities::new(DatabaseFamily::KeyValue)
                .with(DatabaseCapability::Transactions)
        }

        fn native_handle(&self) -> &dyn Any {
            self
        }

        async fn begin_transaction(&self) -> Result<Box<dyn DatabaseTransaction>, DatabaseError> {
            Ok(Box::new(NullTransaction))
        }

        async fn health_check(&self) -> Result<(), DatabaseError> {
            Ok(())
        }

        async fn shutdown(&self) {}
    }

    #[async_trait]
    impl DatabaseProvider for CapabilityProvider {
        fn id(&self) -> &'static str {
            "test"
        }

        fn capabilities(&self) -> DatabaseCapabilities {
            DatabaseCapabilities::new(DatabaseFamily::KeyValue)
                .with(DatabaseCapability::Transactions)
        }

        async fn connect(
            &self,
            _config: &DatabaseConfig,
        ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
            Ok(Arc::new(PerTransactionEngine) as Arc<dyn DatabaseEngine>)
        }
    }

    #[tokio::test]
    async fn handle_tags_transactions_with_stable_pool_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        let handle = DatabaseHandle::new(Arc::new(PerTransactionEngine));
        let clone = handle.clone();
        assert_eq!(clone.identity(), handle.identity());

        let transaction = handle.begin_transaction().await?;
        assert_eq!(transaction.database_identity(), Some(handle.identity()));
        assert_eq!(transaction.provider_id(), "test");
        transaction.commit().await?;

        let unsupported = handle
            .begin_transaction_with(TransactionIsolation::Serializable)
            .await;
        assert!(matches!(
            unsupported,
            Err(DatabaseError::UnsupportedCapability {
                driver: "test",
                capability: "transaction isolation selection"
            })
        ));
        Ok(())
    }

    #[tokio::test]
    async fn registry_connects_and_reports_unknown_provider() -> Result<(), DatabaseError> {
        let mut registry = ProviderRegistry::new();
        registry.register(CapabilityProvider)?;
        assert_eq!(registry.provider_ids().collect::<Vec<_>>(), ["test"]);

        let mut config = DatabaseConfig::new(DatabaseId::new("test-db")?, "test://local")?;
        config.driver = Some("test".to_owned());
        let engine = registry.connect(&config).await?;
        assert_eq!(engine.provider_id(), "test");
        assert!(engine.health_check().await.is_ok());
        engine.shutdown().await;

        let mut unknown = DatabaseConfig::new(DatabaseId::new("other")?, "test://local")?;
        unknown.driver = Some("missing".to_owned());
        assert!(matches!(
            registry.connect(&unknown).await,
            Err(DatabaseError::UnknownProvider)
        ));
        Ok(())
    }

    #[tokio::test]
    async fn provider_capability_mismatch_is_rejected_and_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct OverclaimingEngine(Arc<AtomicUsize>);

        #[async_trait]
        impl DatabaseEngine for OverclaimingEngine {
            fn provider_id(&self) -> &'static str {
                "test"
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

        struct OverclaimingProvider(Arc<AtomicUsize>);

        #[async_trait]
        impl DatabaseProvider for OverclaimingProvider {
            fn id(&self) -> &'static str {
                "test"
            }

            fn capabilities(&self) -> DatabaseCapabilities {
                DatabaseCapabilities::new(DatabaseFamily::KeyValue)
                    .with(DatabaseCapability::Transactions)
            }

            async fn connect(
                &self,
                _config: &DatabaseConfig,
            ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
                Ok(Arc::new(OverclaimingEngine(Arc::clone(&self.0))) as Arc<dyn DatabaseEngine>)
            }
        }

        let shutdowns = Arc::new(AtomicUsize::new(0));
        let mut registry = ProviderRegistry::new();
        registry.register(OverclaimingProvider(Arc::clone(&shutdowns)))?;
        let mut config = DatabaseConfig::new(DatabaseId::new("test-db")?, "test://local")?;
        config.driver = Some("test".to_owned());

        assert!(matches!(
            registry.connect(&config).await,
            Err(DatabaseError::ProviderCapabilityMismatch)
        ));
        assert_eq!(shutdowns.load(Ordering::Relaxed), 1);
        Ok(())
    }
