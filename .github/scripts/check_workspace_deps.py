#!/usr/bin/env python3
"""Fail when a workspace member is resolved from git/registry instead of a
local path dependency.

ATLAS-RWC-0050 requires that a first-party crate present in the same
workspace resolve locally rather than through a remote source. Cargo does
not enforce this itself: nothing stops a manifest from pinning
`{ git = "...", rev = "..." }` for a crate that also lives under `crates/`
in this same workspace, and the two copies can silently diverge (this
happened for `rusty_lsp` and `rusty_simd` -- see ADR-0002).

Reads `cargo metadata --format-version=1 --all-features` JSON from the path
given as argv[1] and prints one violation per matching non-workspace
package resolved from a git source whose name collides with a workspace
member's name.

It also pins the direct external dependencies of the crates in
`PINNED_EXTERNAL_DEPENDENCIES` (ADR-0002, sovereignty list item 10), and allows
`tracing` and `tracing-*` as direct dependencies of one workspace crate only,
`rusty_log` (`docs/research/TRACING-FACADE-PLAN.md`).
"""
import json
import sys
from pathlib import Path


# Crates whose direct external dependencies (normal or build, any feature;
# dev-dependencies are exempt, ADR-0002) are an explicit list, each with the
# reason it stays. The list only shrinks: a dependency that is not on it is a
# violation, and so is an entry the crate no longer depends on, so finishing
# a migration means deleting its line here.
#
# `rusty_mcp_middleware` (`rusty-mcp` before #876) was Tier T under ADR-0002
# Amendment 1; its last exceptions (the tower adapters' `http`, `tower-*` and
# `tokio`) went with #886.
PINNED_EXTERNAL_DEPENDENCIES: dict[str, dict[str, str]] = {
    # Tier S: the first-party replay parser (rleval/docs/replay-parser-scope.md).
    # boxcars stays a dev-dependency oracle only.
    "rl_replay": {},
    "rusty_mcp_middleware": {},
}

# The tokio family (#686). A workspace crate may depend on these, in any
# dependency kind, only while it has an entry below. Same two-way rule as the
# pinned list: a new edge is a violation, and so is an entry whose edge is
# gone. Each value is the reason, then the card that removes it. Removing the
# edge means deleting its line here in the same PR (docs/research/ASYNC-RUNTIME-INVENTORY.md).
TOKIO_FAMILY = frozenset(
    "tokio futures futures-util futures-core async-stream tokio-util tokio-stream "
    "tokio-test reqwest axum eventsource-stream wiremock".split()
)
TOKIO_FAMILY_ALLOWLIST: dict[str, dict[str, str]] = {
    "a2a-agent-server": {"tokio": "server runtime; #1325"},
    "adk-a2a": {"tokio": "dev: test runtime; #1325"},
    "adk-agui": {"tokio": "adapter runtime and tests; #412"},
    "adk-models": {"futures": "live model streams; #1282", "reqwest": "optional live HTTP clients; #1282", "tokio": "runtime and tests; #1282", "tokio-test": "dev: test helper; #1282"},
    "agui-agent-server": {"tokio": "server runtime; #412"},
    "nexus-acp": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-agent": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-ai": {"futures": "restored Nexus core, D1114 (#1800); removal card: none yet", "reqwest": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-ai-runtime": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio-util": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-audio": {"reqwest": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-collab": {"futures-util": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-comments": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-crdt": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-dap": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-kernel": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio-util": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-linkpreview": {"reqwest": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-lsp": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-memory": {"reqwest": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-memory-hub": {"reqwest": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-notifications": {"reqwest": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-plugins": {"reqwest": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-security": {"reqwest": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-skills": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-terminal": {"tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "nexus-workflow": {"futures": "restored Nexus core, D1114 (#1800); removal card: none yet", "tokio": "restored Nexus core, D1114 (#1800); removal card: none yet"},
    "rk-agui": {"tokio": "aisdk bridge runtime and tests; #1312"},
    "rk-app": {"futures": "optional gateway bridge; #1328", "tokio": "TokioBridge layer; #1328"},
    "rk-compose": {"tokio": "tier C runtime boundary; #1314"},
    "rk-feed": {"reqwest": "feed fetch client; #1312", "tokio": "runtime and tests; #1312"},
    "rk-kernel": {"futures": "aisdk streams; #1312", "tokio": "aisdk runtime and tests; #1312"},
    "rp-providers": {"tokio": "dev: test runtime; #1372", "wiremock": "dev: mock server; #1372"},
    "rp-router": {"tokio": "tokio-postgres connection task and tests; #1305", "wiremock": "dev: mock server; #1372"},
    "rp-server": {"futures-util": "stream combinators; #1257", "reqwest": "JWKS fetch; #1284", "tokio": "TokioBridge layer; #1326", "wiremock": "dev: mock server; #1372"},
    "rusty-db": {"tokio": "dev: sqlx tests need tokio; #413"},
    "rusty-db-core": {"tokio": "sqlx runtime boundary; #413"},
    "rusty-hister-model": {"tokio": "dev: sqlx tests; #1307"},
    "rusty-mcp-demo": {"tokio": "dev: test oracle; #1369"},
    "rusty-search-algolia": {"wiremock": "dev: mock server; #1372"},
    "rusty-search-azure-search": {"wiremock": "dev: mock server; #1372"},
    "rusty-search-elasticsearch": {"wiremock": "dev: mock server; #1372"},
    "rusty-search-meilisearch": {"tokio": "meilisearch-sdk runtime; #1309", "wiremock": "dev: mock server; #1372"},
    "rusty-search-opensearch": {"wiremock": "dev: mock server; #1372"},
    "rusty-search-solr": {"wiremock": "dev: mock server; #1372"},
    "rusty_a2a": {"async-stream": "optional client and server features; #1285 and #1323", "eventsource-stream": "optional client and server features; #1285 and #1323", "futures-core": "optional client and server features; #1285 and #1323", "futures-util": "optional client and server features; #1285 and #1323", "reqwest": "optional client and server features; #1285 and #1323", "tokio": "optional client and server features; #1285 and #1323", "tokio-stream": "optional client and server features; #1285 and #1323", "tokio-util": "optional client and server features; #1285 and #1323"},
    "rusty_axum": {"futures-core": "streamed bodies and Sse; #1253"},
    "rusty_axum_tokio": {"futures-core": "bridge crate; #1330", "tokio": "bridge crate; #1330"},
    "rusty_h2": {"tokio": "dev: h2 oracle; #1370"},
    "rusty_http": {"tokio": "optional foreign-executor feature and tests; #1371"},
    "rusty_hyper": {"tokio": "dev: hyper oracle; #1370"},
    "rusty_mcp_client_native": {"tokio": "dev: test oracle; #1369"},
    "rusty_mcp_server": {"tokio": "dev: test oracle; #1369"},
    "rusty_request": {"tokio": "dev: foreign-executor test; #1371"},
    "rusty_sqlite": {"tokio": "dev: tests; #1307"},
    "rusty_stream": {"futures-core": "optional interop feature; #1201"},
    "rusty_tokio": {"tokio": "dev: parity oracle; #1239"},
    "rusty_tonic": {"futures-core": "dev: oracle; #1370", "tokio": "dev: oracle; #1370"},
    "weather-agent": {"tokio": "reqwest needs tokio; #412"},
}

# The facade itself is the one crate allowed to depend on `tracing` for good.
TRACING_FACADE = "rusty_log"


def _is_tracing(name: str) -> bool:
    return name == "tracing" or name.startswith("tracing-")


def tracing_facade_violations(
    metadata: dict,
    facade: str = TRACING_FACADE,
) -> list[str]:
    """Return sorted descriptions of workspace crates, other than the facade,
    that depend directly on `tracing` or a `tracing-*` crate. Any dependency
    kind counts, and path or registry source does not matter. Only workspace
    members are checked: Nexus is excluded and frozen, and third-party crates
    keep their own `tracing` dependency.
    """
    workspace_ids = set(metadata["workspace_members"])
    violations = []
    for pkg in metadata["packages"]:
        if pkg["id"] not in workspace_ids or pkg["name"] == facade:
            continue
        for name in sorted({d["name"] for d in pkg.get("dependencies", []) if _is_tracing(d["name"])}):
            violations.append(
                f"{pkg['name']}: depends on `{name}` directly; use `{facade}` instead "
                "(docs/research/TRACING-FACADE-PLAN.md)"
            )
    return sorted(violations)


def pinned_dependency_violations(
    metadata: dict,
    pinned: dict[str, dict[str, str]] = PINNED_EXTERNAL_DEPENDENCIES,
) -> list[str]:
    """Return sorted descriptions of pinned crates whose external dependencies
    differ from their allow-list.

    A dependency is external when it has a `source` (a registry or git
    package; path dependencies have none) and its kind is normal or build.
    """
    workspace_ids = set(metadata["workspace_members"])
    violations = []
    for pkg in metadata["packages"]:
        allowed = pinned.get(pkg["name"])
        if allowed is None or pkg["id"] not in workspace_ids:
            continue
        actual = {
            dep["name"]
            for dep in pkg.get("dependencies", [])
            if dep.get("source") and dep.get("kind") in (None, "build")
        }
        for name in sorted(actual - allowed.keys()):
            violations.append(
                f"{pkg['name']}: external dependency `{name}` is not on its allow-list; "
                "remove it, or add it to PINNED_EXTERNAL_DEPENDENCIES with the reason it stays"
            )
        for name in sorted(allowed.keys() - actual):
            violations.append(
                f"{pkg['name']}: `{name}` is on the allow-list but is no longer a dependency; "
                "delete its entry from PINNED_EXTERNAL_DEPENDENCIES"
            )
    return sorted(violations)


def tokio_family_violations(
    metadata: dict,
    allowlist: dict[str, dict[str, str]] = TOKIO_FAMILY_ALLOWLIST,
    family: frozenset[str] = TOKIO_FAMILY,
) -> list[str]:
    """Return sorted descriptions of workspace crates whose tokio-family
    dependencies (any kind, optional or not) differ from `allowlist`, in both
    directions. Allowlist entries naming no workspace crate are stale too.
    """
    workspace_ids = set(metadata["workspace_members"])
    members = {pkg["name"]: pkg for pkg in metadata["packages"] if pkg["id"] in workspace_ids}
    violations = []
    for name, pkg in members.items():
        allowed = allowlist.get(name, {})
        actual = {d["name"] for d in pkg.get("dependencies", []) if d["name"] in family}
        for dep in sorted(actual - allowed.keys()):
            violations.append(
                f"{name}: new dependency on `{dep}`; use rusty_tokio, rusty_stream or rusty_request, "
                "or add it to TOKIO_FAMILY_ALLOWLIST with the reason and the card that removes it"
            )
        for dep in sorted(allowed.keys() - actual):
            violations.append(
                f"{name}: `{dep}` is on TOKIO_FAMILY_ALLOWLIST but is no longer a dependency; "
                "delete its entry"
            )
    for name in sorted(allowlist.keys() - members.keys()):
        violations.append(f"{name}: on TOKIO_FAMILY_ALLOWLIST but is not a workspace crate; delete its entry")
    return sorted(violations)


def git_shadowed_workspace_members(metadata: dict) -> list[str]:
    """Return sorted descriptions of packages that shadow a workspace member.

    A violation is a resolved package that is *not* itself a workspace
    member, whose `source` is a git source, and whose `name` matches a
    workspace member's name -- i.e. a git copy of a crate that also has a
    local, path-resolved copy in this same workspace.
    """
    workspace_ids = set(metadata["workspace_members"])
    workspace_names = {
        pkg["name"] for pkg in metadata["packages"] if pkg["id"] in workspace_ids
    }

    violations = []
    for pkg in metadata["packages"]:
        if pkg["id"] in workspace_ids:
            continue
        source = pkg.get("source") or ""
        if source.startswith("git+") and pkg["name"] in workspace_names:
            violations.append(f"{pkg['name']} (resolved from {source})")

    return sorted(violations)


def main() -> None:
    metadata = json.loads(Path(sys.argv[1]).read_text())
    failed = False

    shadowed = git_shadowed_workspace_members(metadata)
    if shadowed:
        failed = True
        print(
            "ATLAS-RWC-0050 violation: the following crates are both a workspace "
            "member (resolved via a path dependency) and pinned elsewhere as a "
            "git dependency. Point the consuming manifest at the workspace copy "
            "instead (a path dependency, or `crate = { workspace = true }` if it "
            "is also listed under [workspace.dependencies]):",
            file=sys.stderr,
        )
        for violation in shadowed:
            print(f"  - {violation}", file=sys.stderr)

    pinned = pinned_dependency_violations(metadata)
    if pinned:
        failed = True
        print(
            "Pinned external dependencies (ADR-0002, sovereignty list item 10) "
            "differ from the manifests:",
            file=sys.stderr,
        )
        for violation in pinned:
            print(f"  - {violation}", file=sys.stderr)

    facade = tracing_facade_violations(metadata)
    if facade:
        failed = True
        print(
            "Only `rusty_log` may depend on `tracing` directly "
            "(docs/research/TRACING-FACADE-PLAN.md):",
            file=sys.stderr,
        )
        for violation in facade:
            print(f"  - {violation}", file=sys.stderr)

    tokio = tokio_family_violations(metadata)
    if tokio:
        failed = True
        print(
            "Tokio-family dependencies (#686) differ from TOKIO_FAMILY_ALLOWLIST:",
            file=sys.stderr,
        )
        for violation in tokio:
            print(f"  - {violation}", file=sys.stderr)

    if failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
