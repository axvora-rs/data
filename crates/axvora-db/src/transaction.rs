//! Provider-neutral transaction lifecycle with a provider-native connection.

use std::any::Any;

use async_trait::async_trait;

use crate::DatabaseError;

/// Opaque identity of a `DatabaseHandle` pool. It is used to prevent a
/// transaction from another pool using the same driver from crossing
/// transaction-scoped storage boundaries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DatabaseIdentity(pub(crate) usize);

/// Requested transaction isolation level.
///
/// Providers may provide stronger isolation than requested, never weaker.
/// A provider that cannot honor the request must return
/// [`DatabaseError::UnsupportedCapability`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransactionIsolation {
    /// Uncommitted changes from other transactions may be visible.
    ReadUncommitted,
    /// Only committed changes from other transactions are visible.
    ReadCommitted,
    /// Repeated reads of the same rows agree with the snapshot taken at the
    /// start of the transaction.
    RepeatableRead,
    /// Transactions behave as if executed serially.
    Serializable,
}

impl TransactionIsolation {
    /// Lowercase, space-separated name used in diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadUncommitted => "read uncommitted",
            Self::ReadCommitted => "read committed",
            Self::RepeatableRead => "repeatable read",
            Self::Serializable => "serializable",
        }
    }
}

/// A transaction that owns one physical connection until it is completed.
///
/// The native connection remains available for typed driver APIs. It is valid
/// only for the lifetime of this transaction; repositories must not reacquire
/// a pool connection for work that belongs to the transaction.
#[async_trait]
pub trait DatabaseTransaction: Send {
    /// Identifier of the provider that opened this transaction.
    fn provider_id(&self) -> &'static str;

    /// Returns the originating handle identity when the transaction was
    /// started through `DatabaseHandle::begin_transaction`.
    fn database_identity(&self) -> Option<DatabaseIdentity> {
        None
    }

    /// Returns the transaction-bound native connection for driver-specific SQL.
    fn native_connection(&mut self) -> &mut dyn Any;

    /// Creates a savepoint inside this transaction.
    async fn savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        let _ = name;
        Err(DatabaseError::UnsupportedCapability {
            driver: self.provider_id(),
            capability: "savepoints",
        })
    }

    /// Releases a savepoint, keeping the work performed since it was created.
    async fn release_savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        let _ = name;
        Err(DatabaseError::UnsupportedCapability {
            driver: self.provider_id(),
            capability: "savepoints",
        })
    }

    /// Rolls back to a savepoint, discarding the work performed since it was
    /// created while keeping the outer transaction usable.
    async fn rollback_to_savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        let _ = name;
        Err(DatabaseError::UnsupportedCapability {
            driver: self.provider_id(),
            capability: "savepoints",
        })
    }

    /// Commits the transaction. An error means the commit outcome may be
    /// unknown; callers must not blindly retry non-idempotent work.
    async fn commit(self: Box<Self>) -> Result<(), DatabaseError>;

    /// Explicitly rolls back the transaction.
    async fn rollback(self: Box<Self>) -> Result<(), DatabaseError>;
}

/// Validates a savepoint name before it is interpolated into SQL.
///
/// Savepoint identifiers cannot be bound as parameters, so the accepted
/// grammar is deliberately narrow: ASCII letters, digits and underscores,
/// starting with a letter or underscore, at most 63 bytes (the PostgreSQL
/// identifier limit).
#[cfg(any(feature = "sqlite", feature = "postgres", feature = "mysql"))]
pub(crate) fn validate_savepoint_name(name: &str) -> Result<(), DatabaseError> {
    let mut bytes = name.bytes();
    let valid_start = matches!(bytes.next(), Some(b) if b.is_ascii_alphabetic() || b == b'_');
    let valid_rest = bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if name.is_empty() || name.len() > 63 || !valid_start || !valid_rest {
        return Err(DatabaseError::InvalidSavepointName);
    }
    Ok(())
}

#[cfg(any(feature = "sqlite", feature = "postgres", feature = "mysql"))]
pub(crate) struct SqlxTransaction<DB: sqlx::Database> {
    transaction: sqlx::Transaction<'static, DB>,
    driver: &'static str,
}

#[cfg(any(feature = "sqlite", feature = "postgres", feature = "mysql"))]
impl<DB: sqlx::Database> SqlxTransaction<DB>
where
    for<'c> &'c mut DB::Connection: sqlx::Executor<'c, Database = DB>,
    DB::Arguments: sqlx::IntoArguments<DB>,
{
    pub(crate) fn new(transaction: sqlx::Transaction<'static, DB>, driver: &'static str) -> Self {
        Self {
            transaction,
            driver,
        }
    }

    async fn savepoint_statement(
        &mut self,
        name: &str,
        keyword: &'static str,
        operation: &'static str,
    ) -> Result<(), DatabaseError> {
        validate_savepoint_name(name)?;
        // The name passed the strict identifier grammar above, so the
        // interpolated statement contains no user-controlled SQL syntax.
        let statement = format!("{keyword} {name}");
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(&mut *self.transaction)
            .await
            .map(|_| ())
            .map_err(|source| DatabaseError::Provider {
                driver: self.driver,
                operation,
                source: Box::new(source),
            })
    }
}

#[cfg(any(feature = "sqlite", feature = "postgres", feature = "mysql"))]
#[async_trait]
impl<DB> DatabaseTransaction for SqlxTransaction<DB>
where
    DB: sqlx::Database,
    DB::Connection: Send,
    for<'c> &'c mut DB::Connection: sqlx::Executor<'c, Database = DB>,
    DB::Arguments: sqlx::IntoArguments<DB>,
{
    fn provider_id(&self) -> &'static str {
        self.driver
    }

    fn native_connection(&mut self) -> &mut dyn Any {
        &mut *self.transaction
    }

    async fn savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        self.savepoint_statement(name, "SAVEPOINT", "create savepoint")
            .await
    }

    async fn release_savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        self.savepoint_statement(name, "RELEASE SAVEPOINT", "release savepoint")
            .await
    }

    async fn rollback_to_savepoint(&mut self, name: &str) -> Result<(), DatabaseError> {
        self.savepoint_statement(name, "ROLLBACK TO SAVEPOINT", "roll back to savepoint")
            .await
    }

    async fn commit(self: Box<Self>) -> Result<(), DatabaseError> {
        let Self {
            transaction,
            driver,
        } = *self;
        transaction
            .commit()
            .await
            .map_err(|source| DatabaseError::CommitOutcomeUnknown {
                driver,
                source: Box::new(source),
            })
    }

    async fn rollback(self: Box<Self>) -> Result<(), DatabaseError> {
        let Self {
            transaction,
            driver,
        } = *self;
        transaction
            .rollback()
            .await
            .map_err(|source| DatabaseError::Provider {
                driver,
                operation: "rollback transaction",
                source: Box::new(source),
            })
    }
}
