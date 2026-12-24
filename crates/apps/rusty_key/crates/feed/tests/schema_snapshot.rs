//! Pins the name + JSON schema every built-in and web tool advertises to the
//! model, so replacing the schema source (aisdk `#[tool]`) cannot change what
//! the model sees. Regenerate with `UPDATE_SNAPSHOT=1 cargo test -p rk-feed`.

use std::sync::Arc;

use rk_constrain::{Policy, PolicyError, ToolDispatch};
use rk_feed::{register_builtins, register_web_tools, ToolRegistry};
use serde_json::Value;

const SNAPSHOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tool_schemas.snap.json");

struct AllowAll;

#[async_trait::async_trait]
impl Policy for AllowAll {
    async fn before_tool(&self, _name: &str, _args: &Value) -> Result<(), PolicyError> {
        Ok(())
    }
}

fn current() -> String {
    let mut registry = ToolRegistry::new(Arc::new(AllowAll));
    register_builtins(&mut registry, std::env::temp_dir());
    register_web_tools(&mut registry);
    let schemas: Vec<Value> = registry
        .schemas()
        .into_iter()
        .map(|(name, schema)| serde_json::json!({ "name": name, "schema": schema }))
        .collect();
    serde_json::to_string_pretty(&schemas).unwrap_or_default() + "\n"
}

#[test]
fn advertised_tool_schemas_match_snapshot() {
    let now = current();
    if std::env::var_os("UPDATE_SNAPSHOT").is_some() {
        std::fs::write(SNAPSHOT, &now).expect("write snapshot");
        return;
    }
    let pinned = std::fs::read_to_string(SNAPSHOT).expect("snapshot present");
    assert_eq!(pinned, now, "tool schemas drifted from {SNAPSHOT}");
}
