//! Drift guard for the Wheelhouse tab's writes (card #1809, G2): the tab builds
//! `card_comment`, `card_move`, `card_approve` and `inbox_act` arguments itself, so both
//! crates read the same golden calls. Each call must name an op `api::ops()`
//! has, set no field its schema lacks, set every required field, and set each
//! with the type the schema gives. A board rename or a new required field
//! fails here. No HTTP or service runs.

use rusty_mill_board::api::ops;
use serde_json::Value;

const CALLS: &str = include_str!("../../../libs/ui/rusty_board_ui/src/testdata/write_calls.json");

/// Whether `v` has the JSON type `ty` names (`integer`, `string`, ...).
fn is(ty: &str, v: &Value) -> bool {
    match ty {
        "string" => v.is_string(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => false,
    }
}

/// A property's declared types: none when the schema gives none (a `$ref`
/// to an enum or the like), which only the board's own parse can judge.
fn types(prop: &Value) -> Vec<&str> {
    match prop.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    }
}

#[test]
fn the_wheelhouse_write_calls_fit_the_boards_schemas() {
    let calls: Vec<Value> = serde_json::from_str(CALLS).expect("fixture is a JSON list");
    let all = ops();
    let mut seen = std::collections::BTreeSet::new();
    for call in &calls {
        let name = call["op"].as_str().expect("op");
        seen.insert(name.to_owned());
        let op = all
            .iter()
            .find(|o| o.name == name)
            .unwrap_or_else(|| panic!("the board has no op `{name}`"));
        let args = call["args"].as_object().expect("args are an object");
        // A flattened enum (`inbox_act`'s `action`) puts its fields in `oneOf`.
        let mut props = op.schema["properties"]
            .as_object()
            .expect("schema properties")
            .clone();
        for v in ["oneOf", "anyOf"] {
            for p in op.schema[v].as_array().into_iter().flatten() {
                props.extend(p["properties"].as_object().cloned().unwrap_or_default());
            }
        }
        for (k, v) in args {
            let prop = props
                .get(k)
                .unwrap_or_else(|| panic!("{name}: the board has no argument `{k}`"));
            let want = types(prop);
            assert!(
                want.is_empty() || want.iter().any(|t| is(t, v)),
                "{name}.{k}: the board wants {want:?}, got {v}"
            );
        }
        for r in op.schema["required"].as_array().into_iter().flatten() {
            let r = r.as_str().expect("required name");
            assert!(args.contains_key(r), "{name}: the board requires `{r}`");
        }
    }
    let want = ["card_approve", "card_comment", "card_move", "inbox_act"];
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        want,
        "one call per op"
    );
}
