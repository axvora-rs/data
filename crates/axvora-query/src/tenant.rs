//! Tenant-bound report queries.
//!
//! [`TenantReport`] owns the tenant context and exposes only the
//! tenant-scoped compilation path. Report code therefore cannot accidentally
//! call the unscoped [`QuerySpec::compile`] on tenant-owned data.

use axvora_tenancy::TenantContext;

use crate::{CompiledQuery, PlaceholderStyle, QueryError, QuerySchema, QuerySpec};

/// A report query bound to one tenant context.
pub struct TenantReport {
    context: TenantContext,
    spec: QuerySpec,
}

impl TenantReport {
    pub fn new(context: TenantContext, spec: QuerySpec) -> Self {
        Self { context, spec }
    }

    pub fn context(&self) -> &TenantContext {
        &self.context
    }

    pub fn spec(&self) -> &QuerySpec {
        &self.spec
    }

    /// Compiles with an enforced tenant equality predicate.
    ///
    /// The tenant field must exist in the schema and callers may not also
    /// supply a filter for it.
    pub fn compile(
        &self,
        schema: &QuerySchema,
        tenant_field: &str,
        style: PlaceholderStyle,
    ) -> Result<CompiledQuery, QueryError> {
        self.spec
            .compile_for_tenant(schema, tenant_field, self.context.tenant(), style)
    }
}

#[cfg(test)]
mod tests {
    use axvora_tenancy::TenantId;
    use serde_json::json;

    use super::*;
    use crate::{FieldType, Filter, FilterOp, QuerySchema, QuerySpec, SqlParameter};

    fn schema() -> Result<QuerySchema, QueryError> {
        QuerySchema::new()
            .with_field("tenant_id", FieldType::Text)
            .and_then(|schema| schema.with_field("name", FieldType::Text))
    }

    fn context(tenant: &str) -> Result<TenantContext, axvora_tenancy::TenancyError> {
        Ok(TenantContext::new(TenantId::new(tenant)?))
    }

    fn spec() -> QuerySpec {
        QuerySpec {
            filters: vec![Filter {
                field: "name".to_owned(),
                op: FilterOp::Eq,
                value: json!("orders"),
            }],
            sort: Vec::new(),
            limit: 10,
            offset: 0,
        }
    }

    #[test]
    fn the_same_report_is_bound_to_each_tenant() -> Result<(), Box<dyn std::error::Error>> {
        let schema = schema()?;
        let spec = spec();
        let acme = TenantReport::new(context("acme")?, spec.clone());
        let globex = TenantReport::new(context("globex")?, spec);
        let acme = acme.compile(&schema, "tenant_id", PlaceholderStyle::Dollar)?;
        let globex = globex.compile(&schema, "tenant_id", PlaceholderStyle::Dollar)?;
        assert_eq!(acme.fragment, globex.fragment);
        assert!(
            acme.parameters
                .contains(&SqlParameter::Text("acme".to_owned()))
        );
        assert!(
            globex
                .parameters
                .contains(&SqlParameter::Text("globex".to_owned()))
        );
        assert!(
            !acme
                .parameters
                .contains(&SqlParameter::Text("globex".to_owned()))
        );
        Ok(())
    }

    #[test]
    fn a_caller_supplied_tenant_filter_is_rejected() -> Result<(), Box<dyn std::error::Error>> {
        let schema = schema()?;
        let spec = QuerySpec {
            filters: vec![Filter {
                field: "tenant_id".to_owned(),
                op: FilterOp::Eq,
                value: json!("globex"),
            }],
            sort: Vec::new(),
            limit: 10,
            offset: 0,
        };
        let report = TenantReport::new(context("acme")?, spec);
        assert_eq!(
            report
                .compile(&schema, "tenant_id", PlaceholderStyle::Question)
                .err(),
            Some(QueryError::DuplicateField("tenant_id".to_owned()))
        );
        Ok(())
    }
}
