//! Optional database contracts and provider integrations for AXVORA.
//!
//! The core package contains no database driver. Add provider features explicitly
//! (for example `sqlite`) and keep provider-native APIs available for operations
//! that do not fit a portable abstraction.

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

mod capability;
mod config;
mod error;
mod provider;

/// Compatibility version for the AXVORA database contract surface.
pub const DB_CONTRACT_VERSION: &str = "0.1";

pub use capability::{DatabaseCapabilities, DatabaseCapability, DatabaseFamily};
pub use config::{DatabaseCatalog, DatabaseConfig, DatabaseId, DatabaseTlsMode};
pub use error::DatabaseError;
pub use provider::{DatabaseEngine, DatabaseHandle, DatabaseProvider, ProviderRegistry};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
