# rusty_render consumer proof

A standalone gallery app that uses `rusty_render` the way an outside repository (Nexus) will:
a git dependency pinned to one `libs-*` tag (ADR-0013) and a committed `Cargo.lock`. It draws
fixtures only: no transport, no live data, no widgets beyond the tree primitives. Card #1861.

```
cd crates/libs/ui/rusty_render/consumer
cargo run --locked -- gallery.ppm   # prints the fingerprint, writes a PPM to look at
cargo test --locked                 # fixtures render; fingerprint equals the golden
```

CI is a step of the web wasm32 job in `.github/workflows/ci.yml`, selected by the planner when
anything under this directory changes. It is in `required-gate` and fetches the tag over the network.

## What the proof shows

- **It builds from a tag.** Nothing here reaches into the monorepo by path.
- **Theme stays coupled to `rusty_term_core` (D1162).** `rusty_render` re-exports `Theme` from it, so an
  outside app also builds `rusty_term_core` and six small crates (`rusty_font`, `rusty_regx`,
  `rusty_wire`, `rusty_hex`, `rusty_base64`, `unicode-*`). In a release wasm build (opt-level
  `s`, LTO) that coupling costs about 2.5 KB raw and 1.4 KB gzip (218,198 against 215,699 bytes
  raw, 105,821 against 104,413 gzip) compared with building `Chrome` by hand. Decoupling would
  change public API for no size win, so it is deferred until a consumer needs the dependency gone.
- **Token set.** `Chrome` has 16 colour fields plus `thumb`; Nexus uses 168 CSS variables. The
  gap is mapped in the rebuild's token slice, not here.

## API stability per tag

A `libs-*` tag promises nothing beyond "main passed `required-gate` at that commit". Public
items of `rusty_render` may change between tags. A consumer upgrades by bumping its tag,
running `cargo update`, and fixing or re-recording in its own PR (the golden in
`tests/gallery.rs` fails first if rendering changed). A needed fix lands in the monorepo, then
a new tag is cut.
