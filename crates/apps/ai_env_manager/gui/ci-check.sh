# Run from the GUI workspace, on the runner or in the pinned CI image.
set -euo pipefail
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
