---
name: release-ops
description: Use when maintaining or debugging this repository's GitHub Actions, release-plz versioning, release PRs, tags, cross-platform artifacts, GHCR images, auto-merge, or RELEASE_PLZ_TOKEN permissions. Trigger when asked about releases, CI failures, version bumps, missing assets, tag errors, dependency auto-merge, or repository automation changes.
---

# Release operations

The canonical policy is `AGENTS.md` and `docs/RELEASING.md`. This skill is the
short runbook.

## First look

```bash
gh run list --limit 10
gh pr list
gh release list --limit 5
gh secret list --repo basraven/media-sorterr
gh release view <tag> --json assets
```

Repository facts: private, SHA-1. Do not convert to SHA-256; release-plz uses
libgit2, which cannot read SHA-256 repositories. Do not change visibility.

## Invariants

- release-plz owns the workspace version, `Cargo.lock`, `CHANGELOG.md`, `vX.Y.Z`
  tags, and GitHub releases. Never edit them by hand.
- Only `feat`, `fix`, `perf`, `refactor`, or `BREAKING CHANGE` opens a release PR.
  The gate is in `.github/workflows/release-plz-pr.yml` and mirrors
  `release-plz.toml` → `release_commits`. Keep both in sync.
- A release merge must not open another release PR; the job-level `if` skips
  `release-plz-` merge commits and `chore: release ...` commits.
- `auto-merge.yml` merges release PRs (merge commit) and Dependabot PRs (squash)
  after CI succeeds for the current head. It uses `RELEASE_PLZ_TOKEN`.
- `RELEASE_PLZ_TOKEN` requires Contents RW, Pull requests RW, Workflows RW.

## Common fixes

**Release job: 403 on `POST /git/refs`**
: The PAT lacks Workflows RW. Add it to the fine-grained token; no secret update
is needed. Re-run the failed release workflow.

**No release PR after a change**
: The gate found no release-worthy commit since the last tag. This is intended
for docs/CI/chore/dependency commits. Check the `Check for release-worthy
commits` step log. Use a `feat:`/`fix:` commit for a real release.

**Release PR CI waits for approval**
: `RELEASE_PLZ_TOKEN` is missing or lacks permissions. Without it, CI on the bot
PR requires manual approval.

**Tag exists but the release has no assets**
: Dispatch the artifact workflow with the tag:
`gh workflow run release-artifacts.yml -f tag=vX.Y.Z`.

**Auto-merge fails with "Base branch was modified"**
: Another merge moved `main`. The workflow serializes merges and retries; if it
still fails, re-run the CI workflow for that PR or wait for a new CI run.

**Suspected release loop**
: Confirm release-merge pushes skip `release-plz-pr.yml` and that no
`chore: release` PR is being reopened. Do not disable the guard.

## After changing workflows

1. Validate YAML: `python3 -c "import yaml; yaml.safe_load(open('<file>'))"`.
2. Keep `.github/workflows/`, `release-plz.toml`, `docs/RELEASING.md`,
   `AGENTS.md`, `CLAUDE.md`, and `.cursor/rules/github-automation.mdc` aligned.
3. Push, then verify: gate log, CI matrix, release PR, release assets, and that
   no extra release PR appeared.
