# Database configuration

`axvora-host::ApplicationConfig` parses `[application]`, `[services.*]`, and `[databases.*]` from TOML. Database URLs support `${ENV_VAR}` interpolation at startup; missing variables and invalid settings return setting-specific errors without including URL contents. `axvora config check` validates the same model without connecting to a provider. Profiles, CLI overrides, secret-provider integrations, reload, and deterministic multi-source precedence are not implemented yet. For remote PostgreSQL and MySQL/MariaDB, the built-in providers default to TLS certificate and hostname verification. Set `tls_mode = "disabled"` only for isolated development/test databases; set the mode explicitly when deployment policy requires another level. SQLite rejects TLS modes other than `driver_default` and `disabled`.

```rust
use axvora_db::{DatabaseCatalog, DatabaseConfig, DatabaseId};

let users = DatabaseConfig::new(DatabaseId::new("users")?, "sqlite::memory:")?;
let analytics = DatabaseConfig::new(DatabaseId::new("analytics")?, "duckdb:./analytics.db")?;
let catalog = DatabaseCatalog::new([users, analytics])?;
catalog.validate_connection_budget(20)?;
# Ok::<(), axvora_db::DatabaseError>(())
```

For remote SQL services, the built-in PostgreSQL and MySQL providers default to `DatabaseTlsMode::DriverDefault`, which enforces certificate identity verification. Set `tls_mode = "disabled"` only for isolated development/test databases. `Require` encrypts the connection but does not always verify the hostname; use `VerifyIdentity` for the strongest built-in policy. TLS modes and driver configuration can also be supplied by a deserialized `DatabaseConfig`.

Use the explicit `driver` field when URL schemes are ambiguous or a provider uses a custom scheme. Known scheme inference is deliberately small; unsupported schemes fail instead of guessing. URL strings are omitted by `Debug`, and `DatabaseConfig` does not implement `Serialize` to avoid accidentally exporting credentials. Applications should resolve secrets at startup and must not log raw configuration.

Each provider currently owns one pool per database configuration. Apply `validate_connection_budget` across configured pools before opening them; tenant-specific pools need an explicit bounded cache policy outside this initial crate.
