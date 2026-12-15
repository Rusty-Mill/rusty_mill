use rusty_json::Value;
use rusty_vmd::{DocPath, DocSource, DocStore, Error, MemStore, Query, Source, Vmd};

fn store() -> MemStore {
    let mut s = MemStore::new();
    for (path, body) in [("notes/b.md", "b"), ("notes/a.md", "a"), ("x.md", "x")] {
        s.write(&DocPath::parse(path).unwrap(), body, None, 7)
            .unwrap();
    }
    s
}

fn args(prefix: &str) -> Value {
    let mut a = Value::object();
    a.insert("prefix", prefix);
    a
}

#[test]
fn lists_heads_sorted_without_bodies() {
    let s = store();
    let rows = DocSource(&s).query("list", &args("notes/")).unwrap();
    let paths: Vec<_> = rows
        .iter()
        .filter_map(|r| r.get("path")?.as_str())
        .collect();
    assert_eq!(paths, ["notes/a.md", "notes/b.md"]);
    assert_eq!(rows[0].get("rev").and_then(Value::as_u64), Some(1));
    assert_eq!(rows[0].get("at").and_then(Value::as_u64), Some(7));
    assert!(rows[0].get("body").is_none());
    let all = DocSource(&s).query("list", &Value::object()).unwrap();
    assert_eq!(all.len(), 3);
}

#[test]
fn refuses_unknown_ops_and_arguments() {
    let s = store();
    let source = DocSource(&s);
    let mut extra = Value::object();
    extra.insert("limit", 1);
    let mut wrong_type = Value::object();
    wrong_type.insert("prefix", 1);
    for bad in [Value::Null, extra, wrong_type] {
        assert!(matches!(source.query("list", &bad), Err(Error::Source(_))));
    }
    assert!(matches!(
        source.query("read", &Value::object()),
        Err(Error::Source(_))
    ));
}

#[test]
fn refreshes_a_report_from_stored_documents() {
    let docs = store();
    let mut vmd = Vmd::new(MemStore::new(), MemStore::new());
    let query = Query {
        source: "docs".into(),
        op: "list".into(),
        args: args("notes/"),
    };
    vmd.refresh(&DocSource(&docs), &query, 9).unwrap();
}
