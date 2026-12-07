# Run from the GUI workspace, on the runner or in the pinned CI image.
# Canonical-repository PRs, including Dependabot, use the same image;
# external forks run these identical commands with runner-installed packages.
set -euo pipefail
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
