# Security policy

## Supported versions

Security fixes are made on the latest release (`0.2.x`). Older builds are not maintained.

## Reporting a vulnerability

Please do not open a public issue for a security problem.

Use GitHub's private reporting flow: **Security → Report a vulnerability** on
[github.com/Cr3D0o/Elvora](https://github.com/Cr3D0o/Elvora/security/advisories/new). This opens a
private advisory visible only to the maintainers.

Include, when you can:

- the Elvora version and macOS version,
- what the issue is and what an attacker could do with it,
- the smallest reproduction you can share,
- any relevant log lines, with paths and personal data removed.

**Never attach game dumps, decrypted executables, keys, saves, profiles or `.Elvora` stores.** A
description and a log are enough.

## Scope

In scope:

- the Elvora launcher and its Rust helper binaries,
- the ARCANE engine crates (built into the launcher),
- the Xbox tools (built into the launcher),
- the release pipeline (signing, checksums, update checks).

Out of scope:

- modified builds, or builds not published by this repository,
- problems that require a jailbroken or already-compromised Mac,
- game-specific compatibility failures (open a normal issue for those).

## What to expect

Reports are acknowledged as soon as possible and handled on a best-effort basis by a small
maintainer team. Please give a reasonable window to ship a fix before publishing details.
