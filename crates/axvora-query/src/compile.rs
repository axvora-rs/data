use jiff::Timestamp;
use serde_json::Value;
use uuid::Uuid;

use axvora_tenancy::TenantId;

use crate::model::{
    CompiledQuery, FieldName, FieldType, Filter, FilterOp, MAX_FILTERS, MAX_LIMIT, MAX_OFFSET,
    MAX_PARAMETERS, MAX_SORTS, PlaceholderStyle, QueryError, QuerySchema, QuerySpec, SqlParameter,
};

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
        if self.offset > MAX_OFFSET {
            return Err(QueryError::InvalidOffset);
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
            sort_parts.push(format!(
                "{} {}",
                quote_identifier(&field, style),
                sort.direction.sql()
            ));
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

fn quote_identifier(field: &FieldName, style: PlaceholderStyle) -> String {
    let quote = match style {
        PlaceholderStyle::Question => '`',
        PlaceholderStyle::Dollar => '"',
    };
    format!("{quote}{}{quote}", field.as_str())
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

    let column = quote_identifier(field, style);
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
            let escaped = escape_like_text(text);
            let pattern = match filter.op {
                FilterOp::Contains => format!("%{escaped}%"),
                _ => format!("{escaped}%"),
            };
            parameters.push(SqlParameter::Text(pattern));
            Ok(format!(
                "{column} LIKE {} ESCAPE '!'",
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

fn escape_like_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '!' | '%' | '_') {
            escaped.push('!');
        }
        escaped.push(character);
    }
    escaped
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
