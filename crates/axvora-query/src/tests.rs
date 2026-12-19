use super::*;
use serde_json::{Value, json};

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
    let tenant = axvora_tenancy::TenantId::new("acme").unwrap_or_else(|error| panic!("{error}"));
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
fn query_errors_redact_field_names_from_diagnostics() {
    let name = "secret-marker".to_owned();
    let errors = [
        QueryError::UnknownField(name.clone()),
        QueryError::InvalidIdentifier(name.clone()),
        QueryError::UnsupportedOperator {
            field: name.clone(),
            op: FilterOp::Eq,
        },
        QueryError::TypeMismatch {
            field: name.clone(),
        },
        QueryError::DuplicateField(name),
    ];
    for error in &errors {
        assert!(!format!("{error} {error:?} {error:#?}").contains("secret-marker"));
    }
    assert!(matches!(&errors[0], QueryError::UnknownField(field) if field == "secret-marker"));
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
fn text_operators_treat_like_metacharacters_as_literals() {
    let spec = spec(
        vec![Filter {
            field: "name".to_owned(),
            op: FilterOp::Contains,
            value: json!("%_!lic"),
        }],
        Vec::new(),
    );
    let compiled = spec
        .compile(&schema(), PlaceholderStyle::Question)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        compiled.parameters,
        vec![SqlParameter::Text("%!%!_!!lic%".to_owned())]
    );
    assert_eq!(
        compiled.fragment,
        "WHERE `name` LIKE ? ESCAPE '!' LIMIT 10 OFFSET 5"
    );
}

#[test]
fn starts_with_escapes_like_metacharacters_too() {
    let spec = spec(
        vec![Filter {
            field: "name".to_owned(),
            op: FilterOp::StartsWith,
            value: json!("a_b%"),
        }],
        Vec::new(),
    );
    let compiled = spec
        .compile(&schema(), PlaceholderStyle::Question)
        .unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(
        compiled.parameters,
        vec![SqlParameter::Text("a!_b!%%".to_owned())]
    );
    assert_eq!(
        compiled.fragment,
        "WHERE `name` LIKE ? ESCAPE '!' LIMIT 10 OFFSET 5"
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
