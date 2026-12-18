# Project Instructions for AI Agents

This file is the entry point for Claude-based agents. The canonical, always-on
agent instructions live in [`AGENTS.md`](AGENTS.md); read it before changing CI,
releases, versions, or repository settings.

## Build and test

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
node --check ui/assets/app.js
```

Playwright UI/visual checks (server must be running with at least one plan):

```bash
cd tests/visual
npm ci
MEDIA_SORTER_URL=http://127.0.0.1:8888 \
CHROMIUM_EXECUTABLE=/usr/bin/chromium \
npm test
```

Use `cargo run -q -- --config config/test-content.toml serve` for the fixture
dataset (`.local/`, `test-content/`, `target/` are gitignored).

## Architecture

- `crates/core` — config, scanner, clustering, planner, executor, rollback.
- `crates/media` — metadata probes, inference, geocoding, filename heuristics.
- `crates/server` — axum API/auth/jobs/ntfy, embedded console assets.
- `crates/cli` — `serve`, `scan`, `scan-archive`, `approve`, `execute`,
  `rollback`, `config`.
- `ui/` — dependency-free HTML/CSS/JS embedded in the binary; no build step.
- State: plans and caches live in a disposable work directory; run records and UI
  settings live in `<archive>/.media-sorterr/`. There is no database.
- Safety invariants: analysis is read-only, execution requires an approved plan,
  sources are re-hashed before transfer, archives are quarantined not deleted.

## Conventions

- Rust 2021, MSRV 1.85. Keep clippy clean.
- Use `bd` (beads) for task tracking; do not use markdown TODO lists.
- Conventional Commits: `feat`, `fix`, `perf`, `refactor` produce releases;
  `docs`, `ci`, `test`, `chore`, `build(deps)` do not.
- Do not commit secrets, real photo paths, `.local/` state, or generated plans.

## GitHub automation (must preserve)

Repository: `github.com/basraven/media-sorterr` — **private**, **SHA-1**. Do not
convert it to SHA-256 (release-plz/libgit2 cannot read SHA-256 repos) and do not
change visibility without an explicit user request.

- `release-plz` owns version bumps, `CHANGELOG.md`, `vX.Y.Z` tags, and GitHub
  releases. **Never edit versions, changelogs, tags, or releases by hand.**
- `.github/workflows/ci.yml` runs fmt/clippy/tests/UI syntax and builds on
  Ubuntu, macOS, and Windows.
- `release-plz-pr.yml` opens the release PR only when a release-worthy commit is
  present; it must also skip `release-plz-` merge commits and `chore: release ...`
  commits, or releases loop forever.
- `release-plz-release.yml` creates the tag/release after a release PR merges and
  dispatches `release-artifacts.yml` when no PAT is configured.
- `release-artifacts.yml` builds Linux x86_64/arm64/i686 (musl), macOS Intel/ARM, and
  Windows x64 archives, `SHA256SUMS`, and the GHCR multi-arch image.
- `auto-merge.yml` merges release PRs (merge commit) and Dependabot PRs (squash)
  after a successful CI run for the PR's current head. It serializes merges and
  retries when the base branch moves. It must use `RELEASE_PLZ_TOKEN`, because
  merges made with `GITHUB_TOKEN` do not trigger follow-up workflows.

Required repository secret `RELEASE_PLZ_TOKEN` (fine-grained PAT):

- Contents: read and write
- Pull requests: read and write
- Workflows: read and write — required to tag a non-HEAD release commit; without
  it GitHub returns `403 Resource not accessible by personal access token` on
  `POST /git/refs`.

Never print, commit, or log the token. Repository Actions settings: default
workflow permissions = read; "Allow GitHub Actions to create and approve pull
requests" = enabled. Windows signing is SignPath-first (`SIGNPATH_*` secrets/variables); PFX secrets
are a fallback. Unsigned builds trigger SmartScreen; EV no longer bypasses it.
Winget automation (`winget.yml`) needs `WINGET_TOKEN` after the first manual
`BasRaven.MediaSorterr` submission.
History rewrites/force-pushed tags require an explicit user privacy/security
request and must preserve uncommitted work.

When changing automation, keep `.github/workflows/`, `release-plz.toml`,
`docs/RELEASING.md`, `AGENTS.md`, and this file consistent. Validate workflow YAML
before pushing and verify with `gh run list`, `gh pr list`, and
`gh release view <tag> --json assets`. Full details and recovery steps:
[`AGENTS.md`](AGENTS.md) and [`docs/RELEASING.md`](docs/RELEASING.md).
