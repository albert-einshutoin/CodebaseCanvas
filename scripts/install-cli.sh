#!/bin/sh
# Run from a trusted CodebaseCanvas checkout, never from the analyzed project.
set -eu
cd "$(dirname "$0")/.."
root=${CARGO_INSTALL_ROOT:-${CARGO_HOME:-"$HOME/.cargo"}}
cargo install --locked --path crates/analyzer --bin codebasecanvas --root "$root"
binary="$root/bin/codebasecanvas"
"$binary" --version
if [ "$(command -v codebasecanvas || true)" != "$binary" ]; then
    printf 'Check PATH before use. Installed executable: %s\n' "$binary" >&2
fi
printf '%s\n' 'In a trusted project, preview with codebasecanvas init . --client both, or check existing hooks with codebasecanvas doctor .'
