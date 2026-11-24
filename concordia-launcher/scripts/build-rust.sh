#!/bin/sh
# Builds the Rust relink supervisor the launcher's unlock pipeline uses.
#
#     scripts/build-rust.sh
#
# The helper is a release binary; bundle.sh copies it into Concordia.app's Resources.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
cargo build --release --manifest-path "$root/rust/unlocker/Cargo.toml"
printf '%s\n' "$root/rust/unlocker/target/release/concordia-unlocker"
