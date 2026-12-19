use axvora_query::{CompiledQuery, Filter, FilterOp, QuerySpec, Sort, SortDirection, SqlParameter};
use serde_json::json;

#[test]
fn debug_omits_untrusted_fields_and_bound_values() {
    let query = QuerySpec {
        filters: vec![Filter {
            field: "private-filter".into(),
            op: FilterOp::Eq,
            value: json!(["private-value"]),
        }],
        sort: vec![Sort {
            field: "private-sort".into(),
            direction: SortDirection::Asc,
        }],
        ..QuerySpec::default()
    };
    let compiled = CompiledQuery {
        fragment: "private-fragment".into(),
        parameters: vec![
            SqlParameter::Text("private-text".into()),
            SqlParameter::Integer(987654),
            SqlParameter::Float(987654.5),
            SqlParameter::Boolean(true),
            SqlParameter::Null,
        ],
    };
    for item in [
        &query as &dyn std::fmt::Debug,
        &query.filters[0],
        &query.sort[0],
        &compiled,
        &compiled.parameters,
    ] {
        for output in [format!("{item:?}"), format!("{item:#?}")] {
            assert!(!output.contains("private-"));
            assert!(!output.contains("987654"));
            assert!(!output.contains("true"));
        }
    }
    assert_eq!(
        json!(query)["filters"][0]["value"],
        json!(["private-value"])
    );
    assert_eq!(
        json!(compiled.parameters),
        json!(["private-text", 987654, 987654.5, true, null])
    );
}
