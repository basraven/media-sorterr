# Contributing

Thanks for taking the time to improve media-sorterr. This project is
safety-focused: analysis must stay read-only, and execution must remain
approval-gated, verified, and reversible.

## Development setup

You need Rust 1.85+ and a C toolchain. For UI work, Node 20+ and a Chromium
binary are enough; there is no frontend build step.

```bash
cargo build
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

Try the fixture dataset:

```bash
cargo run -q -- --config config/test-content.toml serve
# http://127.0.0.1:8888 (config/test-content.toml binds localhost by default)
```

## Commit messages

Releases are automated with [release-plz](https://release-plz.dev), which reads
[Conventional Commits](https://www.conventionalcommits.org/):

| Prefix | Result |
| --- | --- |
| `feat:` | minor version bump |
| `fix:` | patch version bump |
| `feat!:` / `BREAKING CHANGE:` | major version bump |
| `docs:`, `test:`, `chore:`, `refactor:` | no user-facing release note |

Write imperative, user-focused subjects, for example
`feat: add cancel support for running jobs`.

## Pull requests

- Keep changes scoped and explain the safety impact.
- Add or update tests for behavior changes.
- Run the commands above before opening the PR.
- UI changes should include a Playwright screenshot from
  `tests/visual/check.mjs`.
- Update `docs/` when a setting or workflow changes.
- Never commit secrets, real photo paths, or `.local/` state.

The CI workflow checks formatting, clippy, tests, UI syntax, and builds on
Linux, macOS, and Windows.

## Project layout

```text
crates/core    domain types, scanning, clustering, planner, executor, rollback
crates/media   metadata probes, geocoding, inference, filename heuristics
crates/server  axum API, auth, jobs, ntfy, embedded assets
crates/cli     clap entry point (serve/scan/execute/rollback/config)
ui/            dependency-free HTML/CSS/JS console embedded in the binary
tests/visual   Playwright end-to-end and visual checks
docs/          architecture, configuration, security, release guides
```

## Safety invariants

Do not merge changes that:

- write to the landing zone or archive during analysis;
- execute a plan that is not `approved`;
- delete sources before a verified copy exists;
- skip source re-hashing before transfer;
- remove the rollback run record requirement;
- make archive dedup delete instead of quarantine.

## Reporting bugs

Use the issue templates. Include the version (`media-sorterr --version`), platform,
config (redact paths/secrets), and relevant log lines (`RUST_LOG=debug`).

Security issues must go through [SECURITY.md](SECURITY.md), not public issues.

## License

By contributing you agree that your contribution is licensed under the GNU
General Public License, version 3.
