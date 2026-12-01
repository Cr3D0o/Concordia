#!/bin/sh
# Builds the Rust programs that are part of the launcher: the relink supervisor, the conversion
# backend, the ARCANE engine and the Xbox preflight.
#
#     scripts/build-rust.sh
#
# They all come from the launcher's one Rust workspace (rust/); bundle.sh copies them into
# Elvora.app's Resources.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
cargo build --release --manifest-path "$root/rust/Cargo.toml" \
    -p elvora-unlocker -p elvora-backend -p arcane
# Only the preflight ships; the other Xbox tools are built on demand with `cargo build -p xbox-detect`.
cargo build --release --manifest-path "$root/rust/Cargo.toml" -p xbox-detect --bin xbox-compat
printf '%s\n' \
    "$root/rust/target/release/elvora-unlocker" \
    "$root/rust/target/release/elvora-backend" \
    "$root/rust/target/release/arcane" \
    "$root/rust/target/release/xbox-compat"
