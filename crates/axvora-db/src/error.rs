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
    #[error("transaction {driver} deadlock detected while {operation}")]
    Deadlock {
        driver: &'static str,
        operation: &'static str,
        /// Original driver failure, preserved for retry decisions.
        /// `Display` stays redacted; do not log the source verbatim.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("transaction {driver} serialization failure; retry may be required")]
    SerializationFailure {
        driver: &'static str,
        operation: &'static str,
        /// Original driver failure, preserved for retry decisions.
        /// `Display` stays redacted; do not log the source verbatim.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("transaction {driver} lock wait timeout exceeded while {operation}")]
    LockWaitTimeout {
        driver: &'static str,
        operation: &'static str,
        /// Original driver failure, preserved for retry decisions.
        /// `Display` stays redacted; do not log the source verbatim.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("transaction {driver} cancellation requested; operation terminated")]
    CancellationRequested {
        driver: &'static str,
        operation: &'static str,
        /// Original driver failure, preserved for retry decisions.
        /// `Display` stays redacted; do not log the source verbatim.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error(
        "transaction {driver} pool-state inconsistency after failure; manual recovery required"
    )]
    PoolStateInconsistency {
        driver: &'static str,
        operation: &'static str,
        /// Original driver failure, preserved for retry decisions.
        /// `Display` stays redacted; do not log the source verbatim.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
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

impl DatabaseError {
    /// Whether a bounded retry may succeed. Deadlocks, serialization
    /// failures, lock-wait timeouts and transient pool/IO failures are
    /// retryable. Cancellation, pool-state inconsistency, configuration
    /// and identity errors are terminal.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Deadlock { .. }
            | Self::SerializationFailure { .. }
            | Self::LockWaitTimeout { .. } => true,
            Self::Provider { source, .. } => provider_source_is_retryable(source.as_ref()),
            _ => false,
        }
    }
}

#[cfg(any(feature = "sqlite", feature = "postgres", feature = "mysql"))]
impl DatabaseError {
    /// Classify a provider error into a transaction-specific error kind,
    /// preserving the original cause as `#[source]`.
    ///
    /// Classification uses typed `sqlx::Error` kinds and provider error
    /// codes (PostgreSQL SQLSTATE, MySQL error numbers). Message matching
    /// is intentionally avoided because driver messages can embed
    /// connection details.
    pub fn classify_provider_error(
        driver: &'static str,
        operation: &'static str,
        source: sqlx::Error,
    ) -> Self {
        let (deadlock, serialization, lock_wait, cancelled) = classify_sqlx_error(driver, &source);
        let boxed: Box<dyn std::error::Error + Send + Sync> = Box::new(source);
        if deadlock {
            return Self::Deadlock {
                driver,
                operation,
                source: boxed,
            };
        }
        if serialization {
            return Self::SerializationFailure {
                driver,
                operation,
                source: boxed,
            };
        }
        if lock_wait {
            return Self::LockWaitTimeout {
                driver,
                operation,
                source: boxed,
            };
        }
        if cancelled {
            return Self::CancellationRequested {
                driver,
                operation,
                source: boxed,
            };
        }
        Self::Provider {
            driver,
            operation,
            source: boxed,
        }
    }
}

impl DatabaseError {
    /// Classify a commit error. A failed commit may or may not have been
    /// applied by the provider, so an unclassified commit failure is
    /// `CommitOutcomeUnknown` and never retryable. Definite pre-commit
    /// classification (deadlock, serialization, lock wait, cancellation)
    /// stays retryable only where the driver reports the commit did not
    /// apply; lock-wait and cancellation on commit are terminal here.
    #[cfg(any(feature = "sqlite", feature = "postgres", feature = "mysql"))]
    pub fn classify_commit_error(driver: &'static str, source: sqlx::Error) -> Self {
        let (deadlock, serialization, lock_wait, cancelled) = classify_sqlx_error(driver, &source);
        if deadlock || serialization {
            return Self::classify_provider_error(driver, "commit", source);
        }
        // Lock wait, cancellation and unclassified commit failures are
        // ambiguous from the caller's perspective.
        let _ = (lock_wait, cancelled);
        Self::CommitOutcomeUnknown {
            driver,
            source: Box::new(source),
        }
    }
}

/// Returns `(deadlock, serialization_failure, lock_wait_timeout, cancelled)`
/// by inspecting typed sqlx error kinds and provider error codes.
#[cfg(any(feature = "sqlite", feature = "postgres", feature = "mysql"))]
fn classify_sqlx_error(driver: &str, source: &sqlx::Error) -> (bool, bool, bool, bool) {
    if let sqlx::Error::Io(io_err) = source
        && io_err.kind() == std::io::ErrorKind::Interrupted
    {
        return (false, false, false, true);
    }
    let Some(code) = sqlx_error_code(source) else {
        return (false, false, false, false);
    };
    // PostgreSQL SQLSTATEs and MySQL error numbers. `code` is a borrowed
    // `Cow<str>` from the driver error; compare while it is alive.
    let code_str: &str = code.as_ref();
    let deadlock = matches!(code_str, "40P01" | "1213");
    let serialization = matches!(code_str, "40001" | "1223" | "1226");
    let mut lock_wait = matches!(code_str, "55P03" | "1205");
    if driver == "sqlite" {
        // `SqliteError::code()` reports the extended result code as a
        // decimal string; mask the low byte for the primary code.
        // `SQLITE_BUSY` is 5 and `SQLITE_LOCKED` is 6.
        if let Ok(primary) = code_str.parse::<u32>() {
            lock_wait |= primary & 0xFF == 5 || primary & 0xFF == 6;
        }
    }
    (deadlock, serialization, lock_wait, false)
}

/// Provider error code from a sqlx database error, when present.
#[cfg(any(feature = "sqlite", feature = "postgres", feature = "mysql"))]
fn sqlx_error_code(source: &sqlx::Error) -> Option<std::borrow::Cow<'_, str>> {
    match source {
        sqlx::Error::Database(db_err) => db_err.code().map(|c| c.into_owned().into()),
        _ => None,
    }
}

/// Walks a provider error chain looking for a transient IO failure.
fn provider_source_is_retryable(source: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(source);
    while let Some(err) = current {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            return matches!(
                io.kind(),
                std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::UnexpectedEof
            );
        }
        current = err.source();
    }
    false
}
