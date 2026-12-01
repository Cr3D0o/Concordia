# Contributing to Elvora

Thanks for helping. Elvora is a macOS project: one SwiftUI launcher with its ARCANE Rust engine and read-only Xbox tooling built in. This guide covers how to build it, what to test, and the few rules that matter.

## Before you start

- Open an issue before a large change, so the approach can be agreed first.
- Small fixes, documentation and test improvements can go straight to a pull request.
- Never include game dumps, decrypted executables, keys, saves, profiles or `.Elvora` stores in an issue, a pull request or a test fixture. Describe the problem and attach a log instead.

## Requirements

- macOS 14+ on Apple silicon
- Xcode 15+ (Swift 5.9+)
- Stable Rust with `rustup`
- `cmake` and `ninja` only when building an external toolkit

## Build and test

Launcher:

```sh
cd elvora-launcher
swift build
swift test --filter ElvoraTests
scripts/bundle.sh
```

The launcher's Rust workspace (conversion backend, unlock supervisor, ARCANE engine and Xbox tools):

```sh
cd elvora-launcher/rust
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

If a check cannot run on your machine, say so in the pull request rather than skipping it silently.

## Code style

- Rust: `cargo fmt`, no new Clippy warnings. Prefer explicit errors over panics in loader, memory and file-facing code.
- Swift: match the surrounding file; keep the separation between `Sources/Elvora` (UI) and `Sources/ElvoraCore` (no UI).
- Comments explain why, not what. State limitations honestly instead of claiming compatibility that is not tested.
- New behaviour needs a test that fails without it.

## Commits and pull requests

- Keep commits focused and write the message in the imperative mood: `Fix TLS block cleanup on thread join`.
- A pull request should say what changed, why, and what you ran to verify it.
- Update the README or the documents under `docs/` when behaviour or the compatibility boundary changes.
- Do not force-push a branch that is under review.

## Licensing

Elvora is source-available under the proposed **Elvora Source-Available Licence 1.0** in [LICENSE](LICENSE); it is not open source and has not had legal review. By contributing, you:

- keep copyright in your contribution;
- grant the project copyright holder a perpetual, irrevocable, worldwide, royalty-free licence to use, modify, publish, sublicense and relicense your contribution, including under a future version of the Elvora licence; and
- confirm you have the right to grant that licence.

Do not paste code from another project unless its licence allows this use and you preserve its notices. Third-party material stays under its own licence; see [elvora-launcher/THIRD_PARTY_NOTICES.md](elvora-launcher/THIRD_PARTY_NOTICES.md).

This contribution grant is intended to keep the project's licensing coherent. It is not a copyright assignment. Have a lawyer review it before relying on it for material contributions.
