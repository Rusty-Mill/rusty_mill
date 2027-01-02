#!/bin/sh
# Run the same pure views without the native window, filesystem or SQLite.
set -eu
cd "$(dirname "$0")/../../../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
target=wasm32-wasip1
out="$CARGO_TARGET_DIR/$target/debug"
cargo build --locked -j1 --target "$target" -p rusty_ui -p rusty_render
rustc --edition=2021 --test --target "$target" \
    -L "dependency=$out/deps" \
    --extern "rusty_ui=$out/librusty_ui.rlib" \
    --extern "rusty_render=$out/librusty_render.rlib" \
    crates/apps/rusty_wiki/src/ui/rich.rs -o "$out/wiki-rich.wasm"
node crates/libs/ui/rusty_render/tests/wasi_run.mjs "$out/wiki-rich.wasm"
