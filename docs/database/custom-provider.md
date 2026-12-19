# Custom providers

`DatabaseProvider` can be implemented and registered without changing AXVORA core. A provider declares one stable ID and capability set, connects from `DatabaseConfig`, and returns a `DatabaseEngine`. The registry rejects duplicate IDs, resolves an explicit driver or known URL scheme, and verifies the returned engine's family/capabilities match the declaration.

```rust
use axvora_db::{
    DatabaseCapabilities, DatabaseConfig, DatabaseEngine, DatabaseError,
    DatabaseFamily, DatabaseProvider,
};
use async_trait::async_trait;
use std::sync::Arc;

struct MyProvider;

#[async_trait]
impl DatabaseProvider for MyProvider {
    fn id(&self) -> &'static str { "my-provider" }
    fn capabilities(&self) -> DatabaseCapabilities {
        DatabaseCapabilities::new(DatabaseFamily::Document)
    }
    async fn connect(
        &self,
        _config: &DatabaseConfig,
    ) -> Result<Arc<dyn DatabaseEngine>, DatabaseError> {
        todo!("open the provider-native client and return its engine")
    }
}
```

This example shows the contract only; `todo!()` is not a working provider. Map connection failures to redacted `DatabaseError` values. Keep detailed vendor diagnostics in a provider-native, credential-safe channel. Do not advertise a capability until its conformance test passes.
