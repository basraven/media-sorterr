# Agent Instructions

This project uses **bd** (beads) for issue tracking. Run `bd prime` for full workflow context.

## GitHub automation (read before touching CI, releases, or versions)

Repository: `github.com/basraven/media-sorterr` — **private**, **SHA-1**.
Do not convert it to SHA-256: release-plz uses libgit2, which cannot open SHA-256
repositories, and `actions/checkout` support is still uneven. Do not change
repository visibility without an explicit user request.

Automation lives in `.github/workflows/`:

| Workflow | Responsibility |
| --- | --- |
| `ci.yml` | fmt, clippy, tests, UI syntax, builds on Ubuntu/macOS/Windows |
| `release-plz-pr.yml` | opens/updates the release PR, gated on release-worthy commits |
| `release-plz-release.yml` | tags and publishes a GitHub release when a release PR merges |
| `release-artifacts.yml` | builds Linux x86_64/arm64/i686 musl, macOS Intel/ARM, Windows x64, checksums, GHCR image |
| `auto-merge.yml` | merges release PRs and Dependabot PRs after successful CI |

### Non-negotiable release rules

- **Never bump versions or edit releases by hand.** release-plz owns the workspace
  version, `Cargo.lock`, root `CHANGELOG.md`, `vX.Y.Z` tags, and GitHub releases.
- **Never delete, retag, or force-push release tags.** Releases are immutable.
- **Never merge a release PR with `GITHUB_TOKEN`.** Events from it do not trigger
  follow-up workflows. `auto-merge.yml` uses `RELEASE_PLZ_TOKEN` for this reason.
- **Do not merge with `--admin`** and do not bypass the CI gate.
- **Only `feat`, `fix`, `perf`, `refactor`, or a `BREAKING CHANGE` opens a release
  PR.** The gate lives in `release-plz-pr.yml` and mirrors
  `release-plz.toml` → `release_commits`. Keep both in sync when changing the
  policy.
- A release PR merge must not open the next release PR; the job-level `if`
  excludes `release-plz-` merge commits and `chore: release ...` commits. Do not
  remove that guard, or releases loop forever.

### Required secret and permissions

`RELEASE_PLZ_TOKEN` is a fine-grained PAT for this repository with:

- **Contents: Read and write**
- **Pull requests: Read and write**
- **Workflows: Read and write** — required because release-plz tags the release
  PR commit, not `main` HEAD. Without it GitHub returns
  `403 Resource not accessible by personal access token` on `POST /git/refs`.

The token must never be printed, committed, or placed in logs. Repository Actions
settings: default workflow permissions = read, "Allow GitHub Actions to create and
approve pull requests" = enabled. Without the secret, release PRs run with
`GITHUB_TOKEN`: CI needs manual approval and artifacts require `workflow_dispatch`.

Windows signing is SignPath-first: `SIGNPATH_API_TOKEN` plus the
`SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`,
`SIGNPATH_SIGNING_POLICY_SLUG`, and `SIGNPATH_ARTIFACT_CONFIGURATION_SLUG`
variables. The PFX secrets (`WINDOWS_CERTIFICATE` base64 +
`WINDOWS_CERTIFICATE_PASSWORD`) are a fallback. Without either the executable is
unsigned and SmartScreen warns; do not "fix" that by disabling checks. Microsoft
removed the EV SmartScreen bypass in 2024. Winget updates run through
`winget.yml` and require `WINGET_TOKEN` after the first manual
`BasRaven.MediaSorterr` submission.

Signing is optional by design: without SignPath/PFX the release build must still
succeed and ship unsigned. SignPath declined the first application because the
project is new; the documented plan is to reapply after more release history
("recertify later"). Do not make signing a build requirement.

History rewrites and force-pushed tags are forbidden except on an explicit
privacy/security request from the user. When doing one: preserve uncommitted work,
remove the sensitive paths from every branch and tag, force-push `main` and the
affected tags, and verify a fresh clone has no copies. Mention that GitHub may
retain unreachable objects until Support purges cached views.

### Merge behavior

`auto-merge.yml` runs on `workflow_run` after a successful `ci` run and merges only:

- `release-plz-*` branches with the `release` label, using a **merge commit**;
- `dependabot/*` branches authored by `app/dependabot`, using **squash**.

It verifies CI ran for the PR's current head, serializes merges (`concurrency:
auto-merge`), and retries when the base branch moves. CI failures leave the PR open.

### When changing automation

1. Validate YAML before pushing, for example:
   `python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))"`.
2. Keep `.github/workflows/`, `release-plz.toml`, `docs/RELEASING.md`,
   `docs/CONFIGURATION.md`, and this section consistent.
3. After pushing, inspect with `gh run list`, `gh pr list`, and
   `gh release view <tag> --json assets`.
4. Release assets expected per tag:
   `media-sorterr-<version>-{x86_64,aarch64,i686}-unknown-linux-musl.tar.gz`,
   `media-sorterr-<version>-{x86_64,aarch64}-apple-darwin.tar.gz`,
   `media-sorterr-<version>-x86_64-pc-windows-msvc.zip`, `SHA256SUMS`.
5. If a release job fails on `POST /git/refs`, verify the Workflows permission on
   the PAT. If auto-merge fails with "Base branch was modified", the retry logic
   should handle it; do not switch to `GITHUB_TOKEN`.

Useful commands:

```bash
gh secret list --repo basraven/media-sorterr
gh run list --workflow=release-plz-pr.yml --limit 5
gh run list --workflow=release-artifacts.yml --limit 5
gh release view <tag> --json assets
gh pr view <n> --json state,mergeable,statusCheckRollup
```

> **Architecture in one line:** Issues live in a local Dolt database
> (`.beads/dolt/`); cross-machine sync uses `bd dolt push/pull` (a
> git-compatible protocol), stored under `refs/dolt/data` on your git
> remote — separate from `refs/heads/*` where your code lives.
> `.beads/issues.jsonl` is a passive export, not the wire protocol.
>
> See [sync-concepts](https://github.com/gastownhall/beads/blob/main/docs/core-concepts/sync-concepts.md)
> for the one-screen overview and anti-patterns (don't treat JSONL as the
> source of truth; don't `bd import` during normal operation; don't
> reach for third-party Dolt hosting before trying the default).

## Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work atomically
bd close <id>         # Complete work
bd dolt push          # Push beads data to remote
```

## Non-Interactive Shell Commands

**ALWAYS use non-interactive flags** with file operations to avoid hanging on confirmation prompts.

Shell commands like `cp`, `mv`, and `rm` may be aliased to include `-i` (interactive) mode on some systems, causing the agent to hang indefinitely waiting for y/n input.

**Use these forms instead:**
```bash
# Force overwrite without prompting
cp -f source dest           # NOT: cp source dest
mv -f source dest           # NOT: mv source dest
rm -f file                  # NOT: rm file

# For recursive operations
rm -rf directory            # NOT: rm -r directory
cp -rf source dest          # NOT: cp -r source dest
```

**Other commands that may prompt:**
- `scp` - use `-o BatchMode=yes` for non-interactive
- `ssh` - use `-o BatchMode=yes` to fail instead of prompting
- `apt-get` - use `-y` flag
- `brew` - use `HOMEBREW_NO_AUTO_UPDATE=1` env var

<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:6ffdf896 -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` to see full workflow context and commands.

### Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work
bd close <id>         # Complete work
```

### Rules

- Use `bd` for ALL task tracking — do NOT use TodoWrite, TaskCreate, or markdown TODO lists
- Run `bd prime` for detailed command reference and session close protocol
- Use `bd remember` for durable project facts — not per-tool memory files, which fragment across accounts; keep per-operator preferences in your harness's own memory

**Architecture in one line:** issues live in a local Dolt DB; sync uses `refs/dolt/data` on your git remote; `.beads/issues.jsonl` is a passive export. See https://github.com/gastownhall/beads/blob/main/docs/core-concepts/sync-concepts.md for details and anti-patterns.

## Agent Context Profiles

The managed Beads block is task-tracking guidance, not permission to override repository, user, or orchestrator instructions.

- **Conservative (default)**: Use `bd` for task tracking. Do not run git commits, git pushes, or Dolt remote sync unless explicitly asked. At handoff, report changed files, validation, and suggested next commands.
- **Minimal**: Keep tool instruction files as pointers to `bd prime`; use the same conservative git policy unless active instructions say otherwise.
- **Team-maintainer**: Only when the repository explicitly opts in, agents may close beads, run quality gates, commit, and push as part of session close. A current "do not commit" or "do not push" instruction still wins.

## Session Completion

This protocol applies when ending a Beads implementation workflow. It is subordinate to explicit user, repository, and orchestrator instructions.

1. **File issues for remaining work** - Create beads for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **Handle git/sync by active profile**:
   ```bash
   # Conservative/minimal/default: report status and proposed commands; wait for approval.
   git status

   # Team-maintainer opt-in only, unless current instructions forbid it:
   git pull --rebase
   bd dolt push
   git push
   git status
   ```
5. **Hand off** - Summarize changes, validation, issue status, and any blocked sync/commit/push step

**Critical rules:**
- Explicit user or orchestrator instructions override this Beads block.
- Do not commit or push without clear authority from the active profile or the current user request.
- If a required sync or push is blocked, stop and report the exact command and error.
<!-- END BEADS INTEGRATION -->

<!-- BEGIN BEADS CODEX SETUP: generated by bd setup codex -->
## Beads Issue Tracker

Use Beads (`bd`) for durable task tracking in repositories that include it. Use the `beads` skill at `.agents/skills/beads/SKILL.md` (project install) or `~/.agents/skills/beads/SKILL.md` (global install) for Beads workflow guidance, then use the `bd` CLI for issue operations.

### Quick Reference

```bash
bd ready                # Find available work
bd show <id>            # View issue details
bd update <id> --claim  # Claim work
bd close <id>           # Complete work
bd prime                # Refresh Beads context
```

### Rules

- Use `bd` for all task tracking; do not create markdown TODO lists.
- Run `bd prime` when Beads context is missing or stale. Codex 0.129.0+ can load Beads context automatically through native hooks; use `/hooks` to inspect or toggle them.
- Keep durable project facts in Beads via `bd remember` rather than in per-tool memory files, which fragment across accounts; per-operator preferences belong in your harness's own memory.

**Architecture in one line:** issues live in a local Dolt DB; sync uses `refs/dolt/data` on your git remote; `.beads/issues.jsonl` is a passive export. See https://github.com/gastownhall/beads/blob/main/docs/core-concepts/sync-concepts.md for details and anti-patterns.
<!-- END BEADS CODEX SETUP -->
