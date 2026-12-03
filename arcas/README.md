# ARCAS — Advanced Relinker for Compatibility, Assembly and Shims

## Identity and boundary

**ARCAS** = **A**dvanced **R**elinker for **C**ompatibility, **A**ssembly and **S**hims.

ARCAS is the Rust rebuild of the launcher's external Toolkit. **Assembly** means assembling the
relinked executable and host-shim bundle, not CPU assembly language. The installed product keeps
the name **Toolkit** and the `ELVORA_TOOLKIT` folder contract; ARCAS changes neither.

ARCAS deliberately parallels **ARCANE** (`Advanced Runtime for Compatibility And Native Execution`)
but is not the runtime. ARCANE owns guest CPU, memory and execution; ARCAS owns toolkit validation
and, later, relinking and shims. This workspace is currently a validation foundation, not a working
relinker, and claims no game compatibility.

## Target

The installed target was identified from the launcher's own toolkit folder:

```text
~/Library/Application Support/Elvora/Toolkits/
  0.2.42-arm-nightly.20261123.1-d035bffef36c/
```

| Fact | Verified value |
| --- | --- |
| `version.txt` | `0.2.42-arm-nightly.20261123.1-d035bffef36c` |
| `relinker --version` | `relinker v0.2.42-arm-nightly.20261123.1` |
| `engineCommit` | `c571d5b80a2fb040d0f22addce166ac38eb67882` |
| `upstreamBase` | `null` |
| `minimumLauncher` | `0.2.15` |
| Manifest files | 419 (plus `toolkit.json` itself) |
| Libraries | 413 `libs/*.prx`, 151,389,452 bytes total |
| Bundle size | 159 MB |
| Relinker | Mach-O x86-64, 1,975,112 bytes |
| Relinker SHA-256 | `50970ae6a419075e965e269fea1e5448a13800eb955438a0529179c9c8a71741` |

The sample `libs/*.prx` files are also **x86-64 Mach-O dylibs**. The toolkit therefore runs under
Rosetta 2 on this Apple-silicon Mac; it is not a native arm64 CPU runtime. The app is macOS 14+
arm64, while the external toolkit is configured as x86_64.

The toolkit's source tree is **not present** in the Elvora repository. The manifest names an engine
commit but no source URL, and `upstreamBase` is null. The launcher's `EngineCheckout` describes an
external `Elvora-ARM` checkout with `core/relinker`, `core/libs` and `tools/macos/patches`, but no
such checkout exists in this workspace. Rebuilding the relinker's internals is blocked until that
source or a compatible source release is supplied.

## What ARCAS is

`arcas-core` independently reads the toolkit contract the launcher uses and verifies it:

- `version.txt` is non-empty and agrees with `toolkit.json`. It may be a local build label.
- Manifest format 0 or 1; `engineCommit` is optional metadata, as in the launcher's decoder.
- A requested launcher version meets the same nightly/git-describe ordering as `Updates.Version`.
  An unreadable launcher such as `dev` does not block, matching `Updates.isNewer`.
- `relinker` exists and is executable.
- `libs/` contains at least one `.prx`.
- All three Vulkan/MoltenVK layout files and the `patches/` folder exist.
- Every file is a plain file, not a symlink; no unlisted file is accepted.
- Every manifest path is relative, non-empty and cannot escape the toolkit root.
- Every manifest SHA-256 is well formed and, with `--full`, recomputed from the file.
- The toolkit is rejected if a manifest entry is missing or an extra file exists.

The `arcas` binary exposes that check as JSON and measures inspection time. It is a foundation for
the launcher and a reproducible baseline, not a new relinker.

`valid:true` means the folder is internally consistent with its manifest. It is **not** proof of
authenticity: this CLI does not verify a release signature or a trusted `SHA256SUMS`. Install from a
signed release first; run this after that signature check. A caller must also not keep using paths
after inspecting a folder another process can modify.

## Commands

```sh
cd arcas

cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Structure and exact version/manifest agreement; no full hashing.
cargo run --release -p arcas -- inspect "$ELVORA_TOOLKIT"

# Recompute all 419 manifest hashes and reject any extra file or link.
cargo run --release -p arcas -- inspect "$ELVORA_TOOLKIT" --full

# Compare against the launcher version.
cargo run --release -p arcas -- inspect "$ELVORA_TOOLKIT" --launcher 0.1.16

# Repeatable inspection benchmark; not a relinker conversion benchmark.
cargo run --release -p arcas -- bench "$ELVORA_TOOLKIT" --iterations 10
```

`ELVORA_TOOLKIT` should point at the installed folder above. The CLI uses JSON on stdout and exits 1
for an invalid toolkit, 2 for bad arguments.

## Verified boundary

ARCAS is currently **validation**, not conversion. It does not parse PS5
executables, write Mach-O, relink modules, apply patches, load Vulkan, or execute a guest. Those
requirements belong to the relinker/library engine whose source is missing, or to the separate
ARCANE runtime. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and
[docs/BASELINE.md](docs/BASELINE.md).
