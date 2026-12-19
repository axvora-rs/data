use super::config::DatabaseId;
use std::fmt;
use thiserror::Error;

/// Errors deliberately avoid embedding provider messages because those may
/// contain connection URLs or credentials.
#[derive(Error)]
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
    CommitOutcomeUnknown {
        driver: &'static str,
        /// Original commit failure, preserved for classification. Its
        /// message must not be logged verbatim: driver errors can embed
        /// connection details.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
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
        /// Original driver failure, preserved as `source` for classification
        /// and retry decisions. `Display` stays redacted; callers must not
        /// log the source verbatim because driver errors can embed
        /// connection details.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl fmt::Debug for DatabaseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Provider sources may contain connection details; keep Debug redacted
        // while Error::source() remains available for typed inspection.
        formatter
            .debug_tuple("DatabaseError")
            .field(&self.to_string())
            .finish()
    }
}
