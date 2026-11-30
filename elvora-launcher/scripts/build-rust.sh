#!/bin/sh
# Builds the Rust programs the launcher uses: the relink supervisor and the conversion backend.
#
#     scripts/build-rust.sh
#
# Both are release binaries; bundle.sh copies them into Elvora.app's Resources.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
cargo build --release --manifest-path "$root/rust/unlocker/Cargo.toml"
cargo build --release --manifest-path "$root/rust/core/Cargo.toml"
printf '%s\n' "$root/rust/unlocker/target/release/elvora-unlocker"
printf '%s\n' "$root/rust/core/target/release/elvora-backend"
