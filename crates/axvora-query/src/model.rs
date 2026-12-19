use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Default page size used by query specifications.
pub const DEFAULT_LIMIT: u32 = 20;
/// Maximum page size accepted by a query specification.
pub const MAX_LIMIT: u32 = 500;
/// Maximum offset accepted by every supported SQL backend.
///
/// PostgreSQL represents `OFFSET` as a signed 64-bit integer; using the same
/// bound keeps compiled fragments portable across providers.
pub const MAX_OFFSET: u64 = i64::MAX as u64;
/// Maximum number of filters accepted in one request.
pub const MAX_FILTERS: usize = 32;
/// Maximum number of sort clauses accepted in one request.
pub const MAX_SORTS: usize = 8;
/// Maximum total bound SQL parameters emitted by one compiled query.
///
/// This stays below SQLite's historical default host-parameter limit while
/// bounding placeholder expansion for every provider.
pub const MAX_PARAMETERS: usize = 900;
/// PostgreSQL uses only the first 63 bytes of an identifier. A shared limit
/// prevents distinct allow-listed names from resolving to the same column.
pub const MAX_FIELD_NAME_BYTES: usize = 63;

/// The logical type of a filterable field.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    Text,
    Integer,
    Float,
    Boolean,
    Timestamp,
    Uuid,
}

/// The operations a client may request for a field.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterOp {
    Eq,
    Ne,
    Lt,
    Lte,
    Gt,
    Gte,
    In,
    /// Matches a literal substring. SQL `LIKE` metacharacters are escaped.
    Contains,
    /// Matches a literal prefix. SQL `LIKE` metacharacters are escaped.
    StartsWith,
}

impl FilterOp {
    /// Returns the SQL operator for scalar comparisons.
    pub(crate) fn scalar_sql(self) -> Option<&'static str> {
        match self {
            Self::Eq => Some("="),
            Self::Ne => Some("<>"),
            Self::Lt => Some("<"),
            Self::Lte => Some("<="),
            Self::Gt => Some(">"),
            Self::Gte => Some(">="),
            Self::Contains => Some("LIKE"),
            Self::StartsWith => Some("LIKE"),
            Self::In => None,
        }
    }

    pub(crate) fn requires_text(self) -> bool {
        matches!(self, Self::Contains | Self::StartsWith)
    }

    pub(crate) fn requires_ordered(self) -> bool {
        matches!(self, Self::Lt | Self::Lte | Self::Gt | Self::Gte)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Ne => "ne",
            Self::Lt => "lt",
            Self::Lte => "lte",
            Self::Gt => "gt",
            Self::Gte => "gte",
            Self::In => "in",
            Self::Contains => "contains",
            Self::StartsWith => "starts_with",
        }
    }
}

impl fmt::Display for FilterOp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// A field name proven safe for direct SQL identifier use.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FieldName(String);

impl FieldName {
    pub fn new(value: impl Into<String>) -> Result<Self, QueryError> {
        let value = value.into();
        if value.len() > MAX_FIELD_NAME_BYTES {
            return Err(QueryError::InvalidIdentifier(value));
        }
        let mut bytes = value.bytes();
        let first_ok = bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase() || byte == b'_');
        let rest_ok =
            bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
        if !first_ok || !rest_ok {
            return Err(QueryError::InvalidIdentifier(value));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for FieldName {
    type Error = QueryError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<FieldName> for String {
    fn from(value: FieldName) -> Self {
        value.0
    }
}

impl fmt::Display for FieldName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// An explicit allow-list of fields and their types.
#[derive(Clone, Debug, Default)]
pub struct QuerySchema {
    fields: BTreeMap<FieldName, FieldType>,
}

impl QuerySchema {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one filterable and sortable field.
    pub fn with_field(
        mut self,
        name: impl Into<String>,
        field_type: FieldType,
    ) -> Result<Self, QueryError> {
        let name = FieldName::new(name)?;
        self.fields.insert(name, field_type);
        Ok(self)
    }

    /// Returns the declared type for a field.
    pub fn field_type(&self, name: &FieldName) -> Result<FieldType, QueryError> {
        self.fields
            .get(name)
            .copied()
            .ok_or_else(|| QueryError::UnknownField(name.to_string()))
    }

    pub fn contains(&self, name: &FieldName) -> bool {
        self.fields.contains_key(name)
    }

    pub fn fields(&self) -> impl Iterator<Item = (&FieldName, FieldType)> {
        self.fields.iter().map(|(name, kind)| (name, *kind))
    }
}

/// One requested filter. Field validation happens at compile time.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    pub field: String,
    pub op: FilterOp,
    pub value: Value,
}

impl fmt::Debug for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Filter")
            .field("op", &self.op)
            .finish_non_exhaustive()
    }
}

/// Sort direction for an allow-listed column.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    pub(crate) fn sql(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }
}

/// One requested sort clause.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Sort {
    pub field: String,
    pub direction: SortDirection,
}

impl fmt::Debug for Sort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sort")
            .field("direction", &self.direction)
            .finish_non_exhaustive()
    }
}

/// A complete, untrusted query request.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct QuerySpec {
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub sort: Vec<Sort>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub offset: u64,
}

impl fmt::Debug for QuerySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuerySpec")
            .field("filter_count", &self.filters.len())
            .field("sort_count", &self.sort.len())
            .field("limit", &self.limit)
            .field("offset", &self.offset)
            .finish_non_exhaustive()
    }
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

impl Default for QuerySpec {
    fn default() -> Self {
        Self {
            filters: Vec::new(),
            sort: Vec::new(),
            limit: DEFAULT_LIMIT,
            offset: 0,
        }
    }
}

/// A bound SQL parameter. No value is ever embedded in the emitted fragment.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SqlParameter {
    Text(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Null,
}

impl fmt::Debug for SqlParameter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SqlParameter(..)")
    }
}

/// Placeholder dialect used when compiling a query.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaceholderStyle {
    /// `?` for SQLite and MySQL. Identifiers use backtick quotes, supported by
    /// both engines.
    Question,
    /// `$1`, `$2`, ... for PostgreSQL.
    Dollar,
}

/// A compiled query fragment and its bound parameters.
#[derive(Clone, PartialEq)]
pub struct CompiledQuery {
    pub fragment: String,
    pub parameters: Vec<SqlParameter>,
}

impl fmt::Debug for CompiledQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledQuery")
            .field("parameter_count", &self.parameters.len())
            .finish_non_exhaustive()
    }
}

/// Errors raised while validating or compiling a query.
#[derive(Clone, Eq, PartialEq, thiserror::Error)]
pub enum QueryError {
    #[error("unknown or non-filterable field")]
    UnknownField(String),
    #[error("unsafe SQL identifier")]
    InvalidIdentifier(String),
    #[error("operator `{op}` is not supported for this field")]
    UnsupportedOperator { field: String, op: FilterOp },
    #[error("value does not match the field's declared type")]
    TypeMismatch { field: String },
    #[error("field appears more than once")]
    DuplicateField(String),
    #[error("at most {MAX_FILTERS} filters and {MAX_SORTS} sort clauses are allowed")]
    TooManyClauses,
    #[error("at most {MAX_PARAMETERS} bound SQL parameters are allowed per query")]
    TooManyParameters,
    #[error("limit must be between 1 and {MAX_LIMIT}")]
    InvalidLimit,
    #[error("offset must not exceed {MAX_OFFSET}")]
    InvalidOffset,
}

impl fmt::Debug for QueryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Field names can originate in untrusted requests. Keep them out of
        // diagnostics while retaining them for callers matching the variant.
        formatter
            .debug_tuple("QueryError")
            .field(&self.to_string())
            .finish()
    }
}
