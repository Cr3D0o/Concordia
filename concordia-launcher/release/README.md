# Releases

Concordia updates come from this repository's GitHub releases. A release carries three files:
`Concordia-macOS.zip`, `SHA256SUMS` and `SHA256SUMS.sig`. The launcher checks the Ed25519
signature against the keys in `../Sources/ConcordiaCore/ReleaseKeys.swift` before it installs
anything.

## Publishing

One-time setup:

```sh
brew install gh
gh auth login
```

`gh` stores the token in the login Keychain; after that the browser is not involved.

Every update:

```sh
git commit ...
scripts/publish-release.sh 0.1.2
```

`publish-release.sh` refuses a dirty working tree, builds and signs the app, checks that the
embedded keys match `release-signing.pub`, creates tag `v0.1.2` on the current commit, uploads
the three assets and marks the release latest. Add `--notes notes.md` to replace the default
release notes.

Without `gh`, `scripts/make-release.sh 0.1.2` builds the same three files in
`dist/releases/0.1.2/` for uploading by hand.

## The signing key

- Private key: `../.release/release-signing.key`, 32 raw bytes, mode 0600, gitignored.
  It is the only copy. Back it up encrypted somewhere outside this repository and keep it
  offline: if it is lost, installed launchers will refuse every future update signed with it.
- Public key: `release-signing.pub`. It must be identical to the `ed25519 ...` line in
  `../Sources/ConcordiaCore/ReleaseKeys.swift`; `make-release.sh` refuses to build otherwise.
- Make a key: `scripts/release-signing.swift generate release-2026-11`.
- Sign arbitrary sums: `scripts/release-signing.swift sign SHA256SUMS`.

## Rotating a key

1. Add the new public key line to both `release-signing.pub` and `ReleaseKeys.swift`.
2. Sign one release with both keys: run `release-signing.swift sign SHA256SUMS` once per key
   and concatenate the output into `SHA256SUMS.sig`.
3. Ship that release. Launchers that trust only the old key accept it and gain the new key.
4. After that, remove the old key line from both files and sign with the new key alone.
