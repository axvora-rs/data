//! Typed query filters with an explicit field allow-list.
//!
//! Capabilities must never interpolate untrusted input into SQL. This crate
//! validates every field against a [`QuerySchema`], coerces values to the
//! declared [`FieldType`], and emits placeholders plus a separate parameter
//! list. Identifiers are restricted to an unambiguous SQL-safe subset.

use std::collections::BTreeMap;
use std::fmt;

use axvora_tenancy::TenantId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// Default page size used by query specifications.
pub const DEFAULT_LIMIT: u32 = 20;
/// Maximum page size accepted by a query specification.
pub const MAX_LIMIT: u32 = 500;
/// Maximum number of filters accepted in one request.
pub const MAX_FILTERS: usize = 32;
/// Maximum number of sort clauses accepted in one request.
pub const MAX_SORTS: usize = 8;
/// Maximum total bound SQL parameters emitted by one compiled query.
///
/// This stays below SQLite's historical default host-parameter limit while
/// bounding placeholder expansion for every provider.
pub const MAX_PARAMETERS: usize = 900;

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
    Contains,
    StartsWith,
}

impl FilterOp {
    /// Returns the SQL operator for scalar comparisons.
    fn scalar_sql(self) -> Option<&'static str> {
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

    fn requires_text(self) -> bool {
        matches!(self, Self::Contains | Self::StartsWith)
    }

    fn requires_ordered(self) -> bool {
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    pub field: String,
    pub op: FilterOp,
    pub value: Value,
}

/// Sort direction for an allow-listed column.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    fn sql(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }
}

/// One requested sort clause.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sort {
    pub field: String,
    pub direction: SortDirection,
}

/// A complete, untrusted query request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SqlParameter {
    Text(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Null,
}

/// Placeholder dialect used when compiling a query.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaceholderStyle {
    /// `?` for SQLite and MySQL.
    Question,
    /// `$1`, `$2`, ... for PostgreSQL.
    Dollar,
}

/// A compiled query fragment and its bound parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledQuery {
    pub fragment: String,
    pub parameters: Vec<SqlParameter>,
}

/// Errors raised while validating or compiling a query.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum QueryError {
    #[error("unknown or non-filterable field `{0}`")]
    UnknownField(String),
    #[error("unsafe SQL identifier `{0}`")]
    InvalidIdentifier(String),
    #[error("operator `{op}` is not supported for field `{field}`")]
    UnsupportedOperator { field: String, op: FilterOp },
    #[error("value for field `{field}` does not match its declared type")]
    TypeMismatch { field: String },
    #[error("field `{0}` appears more than once")]
    DuplicateField(String),
    #[error("at most {MAX_FILTERS} filters and {MAX_SORTS} sort clauses are allowed")]
    TooManyClauses,
    #[error("at most {MAX_PARAMETERS} bound SQL parameters are allowed per query")]
    TooManyParameters,
    #[error("limit must be between 1 and {MAX_LIMIT}")]
    InvalidLimit,
}

impl QuerySpec {
    /// Compiles a query with an enforced tenant equality predicate.
    ///
    /// The tenant field must be part of the schema and cannot also be supplied
    /// by the untrusted query. All query filters are joined with `AND`.
    pub fn compile_for_tenant(
        &self,
        schema: &QuerySchema,
        tenant_field: &str,
        tenant: &TenantId,
        style: PlaceholderStyle,
    ) -> Result<CompiledQuery, QueryError> {
        let tenant_field = FieldName::new(tenant_field.to_owned())?;
        if schema.field_type(&tenant_field)? != FieldType::Text {
            return Err(QueryError::TypeMismatch {
                field: tenant_field.to_string(),
            });
        }
        if self
            .filters
            .iter()
            .any(|filter| filter.field == tenant_field.as_str())
        {
            return Err(QueryError::DuplicateField(tenant_field.to_string()));
        }

        let mut scoped = self.clone();
        scoped.filters.push(Filter {
            field: tenant_field.to_string(),
            op: FilterOp::Eq,
            value: Value::String(tenant.as_str().to_owned()),
        });
        scoped.compile(schema, style)
    }

    /// Validates the specification and compiles it to a parameterized SQL
    /// fragment. The fragment starts with `WHERE` when filters exist and always
    /// includes validated `LIMIT`/`OFFSET` integers.
    pub fn compile(
        &self,
        schema: &QuerySchema,
        style: PlaceholderStyle,
    ) -> Result<CompiledQuery, QueryError> {
        if self.filters.len() > MAX_FILTERS || self.sort.len() > MAX_SORTS {
            return Err(QueryError::TooManyClauses);
        }
        if self.limit == 0 || self.limit > MAX_LIMIT {
            return Err(QueryError::InvalidLimit);
        }

        let mut parameters = Vec::new();
        let mut clauses = Vec::with_capacity(self.filters.len());
        let mut seen = std::collections::BTreeSet::new();
        for filter in &self.filters {
            let field = FieldName::new(filter.field.clone())?;
            if !seen.insert(field.clone()) {
                return Err(QueryError::DuplicateField(field.to_string()));
            }
            let field_type = schema.field_type(&field)?;
            let clause = compile_filter(&field, field_type, filter, style, &mut parameters)?;
            if parameters.len() > MAX_PARAMETERS {
                return Err(QueryError::TooManyParameters);
            }
            clauses.push(clause);
        }

        let mut fragment = String::new();
        if !clauses.is_empty() {
            fragment.push_str("WHERE ");
            fragment.push_str(&clauses.join(" AND "));
        }

        let mut sort_parts = Vec::with_capacity(self.sort.len());
        let mut sort_seen = std::collections::BTreeSet::new();
        for sort in &self.sort {
            let field = FieldName::new(sort.field.clone())?;
            if !sort_seen.insert(field.clone()) {
                return Err(QueryError::DuplicateField(field.to_string()));
            }
            schema.field_type(&field)?;
            sort_parts.push(format!("\"{}\" {}", field.as_str(), sort.direction.sql()));
        }
        if !sort_parts.is_empty() {
            if !fragment.is_empty() {
                fragment.push(' ');
            }
            fragment.push_str("ORDER BY ");
            fragment.push_str(&sort_parts.join(", "));
        }

        if !fragment.is_empty() {
            fragment.push(' ');
        }
        // Limits and offsets are validated integers, never caller-provided text.
        fragment.push_str(&format!("LIMIT {} OFFSET {}", self.limit, self.offset));

        Ok(CompiledQuery {
            fragment,
            parameters,
        })
    }
}

fn placeholder(style: PlaceholderStyle, index: usize) -> String {
    match style {
        PlaceholderStyle::Question => "?".to_owned(),
        PlaceholderStyle::Dollar => format!("${index}"),
    }
}

fn compile_filter(
    field: &FieldName,
    field_type: FieldType,
    filter: &Filter,
    style: PlaceholderStyle,
    parameters: &mut Vec<SqlParameter>,
) -> Result<String, QueryError> {
    if filter.op.requires_text() && field_type != FieldType::Text {
        return Err(QueryError::UnsupportedOperator {
            field: field.to_string(),
            op: filter.op,
        });
    }
    if filter.op.requires_ordered()
        && !matches!(
            field_type,
            FieldType::Integer | FieldType::Float | FieldType::Timestamp
        )
    {
        return Err(QueryError::UnsupportedOperator {
            field: field.to_string(),
            op: filter.op,
        });
    }

    let column = format!("\"{}\"", field.as_str());
    match filter.op {
        FilterOp::In => {
            let values = filter
                .value
                .as_array()
                .ok_or_else(|| QueryError::TypeMismatch {
                    field: field.to_string(),
                })?;
            if values.is_empty() {
                return Err(QueryError::TypeMismatch {
                    field: field.to_string(),
                });
            }
            if values.len() > MAX_PARAMETERS.saturating_sub(parameters.len()) {
                return Err(QueryError::TooManyParameters);
            }
            let mut placeholders = Vec::with_capacity(values.len());
            for value in values {
                parameters.push(coerce(field, field_type, value)?);
                placeholders.push(placeholder(style, parameters.len()));
            }
            Ok(format!("{column} IN ({})", placeholders.join(", ")))
        }
        FilterOp::Contains | FilterOp::StartsWith => {
            let text = filter
                .value
                .as_str()
                .ok_or_else(|| QueryError::TypeMismatch {
                    field: field.to_string(),
                })?;
            let pattern = match filter.op {
                FilterOp::Contains => format!("%{text}%"),
                _ => format!("{text}%"),
            };
            parameters.push(SqlParameter::Text(pattern));
            Ok(format!(
                "{column} LIKE {}",
                placeholder(style, parameters.len())
            ))
        }
        op => {
            let operator = op.scalar_sql().ok_or(QueryError::UnsupportedOperator {
                field: field.to_string(),
                op,
            })?;
            parameters.push(coerce(field, field_type, &filter.value)?);
            Ok(format!(
                "{column} {operator} {}",
                placeholder(style, parameters.len())
            ))
        }
    }
}

fn coerce(
    field: &FieldName,
    field_type: FieldType,
    value: &Value,
) -> Result<SqlParameter, QueryError> {
    let mismatch = || QueryError::TypeMismatch {
        field: field.to_string(),
    };
    match field_type {
        FieldType::Text => value
            .as_str()
            .map(|text| SqlParameter::Text(text.to_owned()))
            .ok_or_else(mismatch),
        FieldType::Integer => value
            .as_i64()
            .map(SqlParameter::Integer)
            .ok_or_else(mismatch),
        FieldType::Float => value.as_f64().map(SqlParameter::Float).ok_or_else(mismatch),
        FieldType::Boolean => value
            .as_bool()
            .map(SqlParameter::Boolean)
            .ok_or_else(mismatch),
        FieldType::Timestamp => {
            let text = value.as_str().ok_or_else(mismatch)?;
            text.parse::<Timestamp>().map_err(|_| mismatch())?;
            Ok(SqlParameter::Text(text.to_owned()))
        }
        FieldType::Uuid => {
            let text = value.as_str().ok_or_else(mismatch)?;
            Uuid::parse_str(text).map_err(|_| mismatch())?;
            Ok(SqlParameter::Text(text.to_owned()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> QuerySchema {
        QuerySchema::new()
            .with_field("name", FieldType::Text)
            .and_then(|schema| schema.with_field("age", FieldType::Integer))
            .and_then(|schema| schema.with_field("created_at", FieldType::Timestamp))
            .unwrap_or_else(|error| panic!("{error}"))
    }

    fn spec(filters: Vec<Filter>, sort: Vec<Sort>) -> QuerySpec {
        QuerySpec {
            filters,
            sort,
            limit: 10,
            offset: 5,
        }
    }

    #[test]
    fn compiles_filters_with_bound_parameters() {
        let spec = spec(
            vec![Filter {
                field: "name".to_owned(),
                op: FilterOp::Eq,
                value: json!("alice' OR 1=1"),
            }],
            vec![Sort {
                field: "age".to_owned(),
                direction: SortDirection::Desc,
            }],
        );
        let compiled = spec
            .compile(&schema(), PlaceholderStyle::Dollar)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            compiled.fragment,
            "WHERE \"name\" = $1 ORDER BY \"age\" DESC LIMIT 10 OFFSET 5"
        );
        assert_eq!(
            compiled.parameters,
            vec![SqlParameter::Text("alice' OR 1=1".to_owned())]
        );
        assert!(!compiled.fragment.contains("alice"));
    }

    #[test]
    fn tenant_compilation_forces_a_bound_tenant_predicate() {
        let schema = schema()
            .with_field("tenant_id", FieldType::Text)
            .unwrap_or_else(|error| panic!("{error}"));
        let query = spec(
            vec![Filter {
                field: "name".to_owned(),
                op: FilterOp::Eq,
                value: json!("invoice"),
            }],
            Vec::new(),
        );
        let tenant =
            axvora_tenancy::TenantId::new("acme").unwrap_or_else(|error| panic!("{error}"));
        let compiled = query
            .compile_for_tenant(&schema, "tenant_id", &tenant, PlaceholderStyle::Dollar)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            compiled.fragment,
            "WHERE \"name\" = $1 AND \"tenant_id\" = $2 LIMIT 10 OFFSET 5"
        );
        assert_eq!(
            compiled.parameters,
            vec![
                SqlParameter::Text("invoice".to_owned()),
                SqlParameter::Text("acme".to_owned())
            ]
        );

        let spoofed = spec(
            vec![Filter {
                field: "tenant_id".to_owned(),
                op: FilterOp::Eq,
                value: json!("globex"),
            }],
            Vec::new(),
        );
        assert_eq!(
            spoofed.compile_for_tenant(&schema, "tenant_id", &tenant, PlaceholderStyle::Question,),
            Err(QueryError::DuplicateField("tenant_id".to_owned()))
        );
    }

    #[test]
    fn rejects_unknown_fields_and_injection_attempts() {
        let unknown = spec(
            vec![Filter {
                field: "password".to_owned(),
                op: FilterOp::Eq,
                value: json!("x"),
            }],
            Vec::new(),
        );
        assert!(matches!(
            unknown.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::UnknownField(_))
        ));

        let injection = spec(
            vec![Filter {
                field: "name; DROP TABLE users".to_owned(),
                op: FilterOp::Eq,
                value: json!("x"),
            }],
            Vec::new(),
        );
        assert!(matches!(
            injection.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::InvalidIdentifier(_))
        ));

        let injection_sort = spec(
            Vec::new(),
            vec![Sort {
                field: "name desc; DROP TABLE users".to_owned(),
                direction: SortDirection::Asc,
            }],
        );
        assert!(matches!(
            injection_sort.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::InvalidIdentifier(_))
        ));
    }

    #[test]
    fn in_operator_expands_placeholders() {
        let spec = spec(
            vec![Filter {
                field: "age".to_owned(),
                op: FilterOp::In,
                value: json!([1, 2, 3]),
            }],
            Vec::new(),
        );
        let compiled = spec
            .compile(&schema(), PlaceholderStyle::Dollar)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            compiled.fragment,
            "WHERE \"age\" IN ($1, $2, $3) LIMIT 10 OFFSET 5"
        );
        assert_eq!(compiled.parameters.len(), 3);
    }

    #[test]
    fn in_operator_rejects_unbounded_value_lists() {
        let spec = spec(
            vec![Filter {
                field: "age".to_owned(),
                op: FilterOp::In,
                value: Value::Array((0..=MAX_PARAMETERS).map(|value| json!(value)).collect()),
            }],
            Vec::new(),
        );

        assert_eq!(
            spec.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::TooManyParameters)
        );
    }

    #[test]
    fn in_operator_accepts_the_maximum_number_of_bound_values() {
        let spec = spec(
            vec![Filter {
                field: "age".to_owned(),
                op: FilterOp::In,
                value: Value::Array((0..MAX_PARAMETERS).map(|value| json!(value)).collect()),
            }],
            Vec::new(),
        );

        let compiled = spec
            .compile(&schema(), PlaceholderStyle::Question)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(compiled.parameters.len(), MAX_PARAMETERS);
    }

    #[test]
    fn query_caps_total_bound_values_across_filters() {
        let spec = spec(
            vec![
                Filter {
                    field: "age".to_owned(),
                    op: FilterOp::In,
                    value: Value::Array((0..MAX_PARAMETERS).map(|value| json!(value)).collect()),
                },
                Filter {
                    field: "name".to_owned(),
                    op: FilterOp::Eq,
                    value: json!("alice"),
                },
            ],
            Vec::new(),
        );

        assert_eq!(
            spec.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::TooManyParameters)
        );
    }

    #[test]
    fn text_operators_add_like_patterns() {
        let spec = spec(
            vec![Filter {
                field: "name".to_owned(),
                op: FilterOp::Contains,
                value: json!("lic"),
            }],
            Vec::new(),
        );
        let compiled = spec
            .compile(&schema(), PlaceholderStyle::Question)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            compiled.parameters,
            vec![SqlParameter::Text("%lic%".to_owned())]
        );
    }

    #[test]
    fn type_mismatches_are_rejected() {
        let spec = spec(
            vec![Filter {
                field: "age".to_owned(),
                op: FilterOp::Eq,
                value: json!("not a number"),
            }],
            Vec::new(),
        );
        assert!(matches!(
            spec.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::TypeMismatch { .. })
        ));
    }

    #[test]
    fn timestamps_are_validated() {
        let invalid = spec(
            vec![Filter {
                field: "created_at".to_owned(),
                op: FilterOp::Gte,
                value: json!("yesterday"),
            }],
            Vec::new(),
        );
        assert!(matches!(
            invalid.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::TypeMismatch { .. })
        ));

        let valid = spec(
            vec![Filter {
                field: "created_at".to_owned(),
                op: FilterOp::Gte,
                value: json!("2026-01-01T00:00:00Z"),
            }],
            Vec::new(),
        );
        assert!(valid.compile(&schema(), PlaceholderStyle::Question).is_ok());
    }

    #[test]
    fn enforces_limits_and_duplicate_fields() {
        let invalid = QuerySpec {
            limit: 0,
            ..QuerySpec::default()
        };
        assert!(matches!(
            invalid.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::InvalidLimit)
        ));

        let duplicate = spec(
            vec![
                Filter {
                    field: "name".to_owned(),
                    op: FilterOp::Eq,
                    value: json!("a"),
                },
                Filter {
                    field: "name".to_owned(),
                    op: FilterOp::Ne,
                    value: json!("b"),
                },
            ],
            Vec::new(),
        );
        assert!(matches!(
            duplicate.compile(&schema(), PlaceholderStyle::Question),
            Err(QueryError::DuplicateField(_))
        ));
    }
}
