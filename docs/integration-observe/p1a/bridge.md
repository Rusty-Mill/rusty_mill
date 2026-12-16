# Offline P1A read bridge

Home: this path on main after integration. Follow-up to draft #2419; no production
route, caller, credential or permission is installed.

`integration_board_bridge.BoardProjectionBridge(read).reader()` supplies the
existing `MillBoardReads` with card and projection reads through one privileged
application port. That port must bind existing `card_get(history=all)` and the
unregistered `api::pr_source_model` library read to the same authenticated identity.
The bridge can send only a model read with `update=None`; its default port is
unavailable. Files and JSON cannot install it. This is source wiring for an
authenticated library handoff, not a newly exposed RPC endpoint.

The projection must match the exact native PR/repository identity, source head,
explicit full base, card UUID/revision and complete bounded history. A legacy
unscoped base supplies no clearance through this bridge. Existing P1A history,
hold and dependency checks remain in `board_projection`, followed by a closing
card-content/revision read. The existing adapter's later end fence remains in
place. Changed revision, omitted comments, incomplete history, wrong identity or
base fails closed. No declaration, grant or source history is synthesized.

The Unix Rust integration test creates a disposable SQLite Board, uses the
existing authenticated writer only to seed synthetic source facts, then reads
through an identity with an empty capability set. That identity cannot append a
declaration. The actual Rust projection/card pass through this bridge, the service
entry, existing owner fixture boundary, evaluator and ledger. Ordinary Python
discovery independently covers full and partial cases. No live service is used.

```sh
cargo test -p rusty_mill_board --test pr_source
cargo clippy -p rusty_mill_board --all-targets -- -D warnings
python3 -m unittest discover -s .github/scripts -p 'test_integration_board_bridge.py' -v
```

Production transport authentication, access scope and retention still require
separate qualification. The bridge exposes no write port and does not activate
the unregistered model on MCP, HTTP, CLI, a queue or a scheduler.
