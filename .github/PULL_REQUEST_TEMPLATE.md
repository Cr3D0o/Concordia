## Summary

<!-- What changed and why. Link the issue it closes, if any. -->

## Verification

<!-- Commands you ran and what they printed. Say plainly what was not tested. -->

- [ ] `cd elvora-engine && cargo test --workspace`
- [ ] `cd elvora-engine && cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cd elvora-launcher && swift test --filter ElvoraTests`
- [ ] `cd xbox-reader && cargo test`
- [ ] Not applicable / explained below

## Checklist

- [ ] No game dumps, decrypted executables, keys, saves, profiles or `.Elvora` stores are included.
- [ ] New behaviour has a test that fails without the change.
- [ ] README or `docs/` updated when behaviour or the compatibility boundary changed.
- [ ] The change is licensed under GPL-2.0-only, and no incompatible code was copied in.
