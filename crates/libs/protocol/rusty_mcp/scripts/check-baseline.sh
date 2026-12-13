#!/usr/bin/env bash
#
# Fail if docs/mcp/BASELINE.md disagrees with the source: spec revision,
# Skills extension id, or any listed crate version. See that file to refresh.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
doc=$root/docs/mcp/BASELINE.md
proto=$root/crates/libs/protocol
fail=0

need() { # label, expected, actual
  [[ $2 == "$3" ]] && return
  echo "baseline drift: $1: doc has '$2', source has '$3'" >&2
  fail=1
}

latest=$(grep -o 'V_[0-9_]*: &.static str = "[0-9-]*"' "$proto/rusty_mcp_proto/src/version.rs" | tail -1 | grep -o '"[0-9-]*"' | tr -d '"')
need "spec revision" "$(grep -m1 'MCP spec revision' "$doc" | grep -o '`[0-9-]*`' | head -1 | tr -d '`')" "$latest"

ext=$(grep -m1 'pub const EXTENSION_ID' "$proto/rusty_mcp_proto/src/skill.rs" | grep -o '"[^"]*"' | tr -d '"')
need "extension id" "$(grep -m1 'Extension' "$doc" | grep -o '`[^`]*/skills`' | tr -d '`')" "$ext"

for dir in rusty_mcp_proto rusty_mcp_server rusty_mcp_client_native rusty_mcp_middleware rusty_mcp/crates/rusty-mcp-client; do
  name=$(grep -m1 '^name' "$proto/$dir/Cargo.toml" | cut -d'"' -f2)
  src=$(grep -m1 '^version' "$proto/$dir/Cargo.toml" | cut -d'"' -f2)
  need "$name version" "$(grep -m1 "^| \`$name\` |" "$doc" | awk -F'|' '{gsub(/ /,"",$3); print $3}')" "$src"
done
exit $fail
