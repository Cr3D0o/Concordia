# ARCAS 0.1.0 — source-only validation foundation

**ARCAS** (Advanced Relinker for Compatibility, Assembly and Shims) is the standalone Rust
validation foundation for Elvora's external Toolkit. This first release is **source-only** and is
marked as a pre-release.

## Included

- `arcas-core`: independent validation of the installed Toolkit layout, manifest, version agreement,
  SHA-256 hashes, symlinks, extra files, and launcher compatibility.
- `arcas`: the `inspect` and `bench` CLI.
- 27 core contract tests and 4 CLI integration tests.
- A real-toolkit check that validates all **419/419** manifest hashes.
- Bounded reads and no-follow file handling, including rejection of FIFOs and symlinks.

## Not included

ARCAS does **not** contain a relinker, ELF/SELF-to-Mach-O conversion, CPU/JIT, graphics, audio,
input, PS5 module graph, or game compatibility. This is not a replacement for the installed
Toolkit, and it is not integrated into the Elvora app. No app binaries or toolkit binaries are
attached to this release.

## Verify locally

```sh
cd arcas
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cargo run --release -p arcas -- inspect "$ELVORA_TOOLKIT" --full
```

`valid:true` means the folder is internally consistent with its manifest. It is not proof of
authenticity; run it only after the signed-release checks. See
[`arcas/README.md`](https://github.com/Cr3D0o/Elvora/tree/arcas-v0.1.0/arcas) for the boundary and commands.

## Licence

The repository's source-available licence applies. This is not an open-source release, and the
licence remains a proposed draft for legal review.
