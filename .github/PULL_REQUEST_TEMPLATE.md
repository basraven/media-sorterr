## Summary

<!-- What changed and why. -->

## Safety impact

- [ ] Analysis remains read-only
- [ ] Execution still requires an approved plan and verified sources
- [ ] Rollback/run record behavior unchanged or covered by tests

## Testing

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] UI screenshot / Playwright check (if UI changed)

## Docs

- [ ] Configuration or workflow docs updated (if needed)
- [ ] Changelog is handled by release-plz (no manual version bump)
