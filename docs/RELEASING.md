# Releasing

Version bumps, changelogs, tags, binaries, checksums, and container images are
automated. Maintainers merge conventional commits and approve the release PR;
they do not edit versions by hand.

## How it works

```text
merge feature/fix PRs to main
        │
        ▼
release-plz PR workflow  →  opens "chore: release" PR
        │                    (bumps workspace version + Cargo.lock + CHANGELOG.md)
        ▼
merge release PR
        │
        ▼
release-plz release workflow  →  pushes vX.Y.Z tag + GitHub release
        │
        ▼
release artifacts workflow
   ├─ Linux x86_64 (musl)          ┐
   ├─ Linux arm64 (musl, cross)    │  archives + SHA256SUMS
   ├─ Linux i686 (musl, cross)     │  attached to the release
   ├─ macOS Intel                  │
   ├─ macOS Apple Silicon          │
   ├─ Windows x64                  ┘
   └─ GHCR image (amd64 + arm64)
```

Workflow files:

| File | Purpose |
| --- | --- |
| `.github/workflows/release-plz-pr.yml` | Opens/updates the version-bump PR |
| `.github/workflows/release-plz-release.yml` | Creates the tag and GitHub release |
| `.github/workflows/release-artifacts.yml` | Builds binaries, checksums, and the container image |
| `release-plz.toml` | Version/changelog/tag configuration |

## Commit conventions

release-plz reads [Conventional Commits](https://www.conventionalcommits.org):

| Commit | Version impact |
| --- | --- |
| `fix: ...` | patch |
| `feat: ...` | minor |
| `feat!: ...` or `BREAKING CHANGE:` | major |
| `docs:`, `test:`, `chore:`, `ci:`, `build(deps):` | no release PR (still merged) |
| `refactor: ...` | patch |

The workspace keeps one shared version; the CLI package owns the `vX.Y.Z` tag
while internal crates share the same version without separate releases.

`release-plz-pr.yml` also gates on the same rule before it runs release-plz:
only a commit matching `^(feat|fix|perf|refactor)(\([^)]*\))?!?:` or containing
`BREAKING CHANGE` can open or update a release PR. This keeps documentation, CI,
dependency, and chore pushes from producing patch releases. The regex is mirrored
in `release-plz.toml` (`release_commits`); update both together.

## One-time repository setup

> **Repository format:** use a SHA-1 repository. GitHub's SHA-256 repositories
> are still a preview and release-plz (libgit2) cannot open them yet.


1. **Allow Actions to open pull requests**  
   Settings → Actions → General → Workflow permissions:
   - *Read and write permissions*
   - enable *Allow GitHub Actions to create and approve pull requests*

2. **Create a fine-grained personal access token** (recommended)  
   Repository access: this repository. Permissions:
   - Contents: read and write
   - Pull requests: read and write
   - Workflows: read and write

   Save it as the repository secret `RELEASE_PLZ_TOKEN`.

   `Workflows: read and write` is required because release-plz tags the release
   PR commit, which is not the current `main` HEAD. A fine-grained PAT with only
   `Contents: write` can tag the head commit, but non-head tags fail with
   `403 Resource not accessible by personal access token` on `POST /git/refs`.

   Why a PAT? Events created with the default `GITHUB_TOKEN` do not trigger other
   workflows. With the PAT, CI runs on the release PR automatically and the tag
   push starts the artifact build. Without it:
   - CI on the release PR may wait for manual approval;
   - the tag is created but `release-artifacts` must be dispatched manually.

3. **Windows code signing**  
   Preferred: apply to [SignPath Foundation](https://signpath.io/solutions/open-source-community)
   and set `SIGNPATH_API_TOKEN` plus the `SIGNPATH_*` repository variables. See
   [SIGNING.md](SIGNING.md).  
   Fallback: `WINDOWS_CERTIFICATE` (base64 PFX) and
   `WINDOWS_CERTIFICATE_PASSWORD`.  
   SmartScreen reputation builds for OV and EV alike; Microsoft removed the EV
   bypass in August 2024. Unsigned builds keep warning. Signing is optional in the
   workflow: missing secrets never fail the build. The project plans to reapply to
   SignPath after more release history ("recertify later").

4. **Enable private vulnerability reporting**  
   Settings → Security → Advisories.

5. Optionally protect `main` and require the CI check before merging.

## Automatic merging

`auto-merge.yml` listens for successful CI runs on pull requests and merges:

- **release PRs** from `release-plz-*` branches that carry the `release` label,
  using a merge commit;
- **Dependabot PRs** from `dependabot/*` branches authored by `dependabot[bot]`,
  using a squash merge.

It only runs when `RELEASE_PLZ_TOKEN` is configured, because merges performed
with the default `GITHUB_TOKEN` would not trigger the release workflow. It also
checks that CI ran for the PR's current head commit, so force-pushed or updated
PRs wait for their own green run. Merges are serialized (`concurrency:
auto-merge`) and retried briefly when another merge moved the base branch.
Major dependency updates are not special-cased: they merge only if the full CI
matrix passes.

## First release

1. Merge at least one `feat:` or `fix:` commit to `main`.
2. The **release-plz PR** workflow opens `chore: release`.
3. Review the version and `CHANGELOG.md`, then merge.
4. The **release-plz release** workflow tags `vX.Y.Z` and creates the release.
5. The artifact workflow attaches:

   ```text
   media-sorterr-<version>-x86_64-unknown-linux-musl.tar.gz
   media-sorterr-<version>-aarch64-unknown-linux-musl.tar.gz
   media-sorterr-<version>-i686-unknown-linux-musl.tar.gz
   media-sorterr-<version>-x86_64-apple-darwin.tar.gz
   media-sorterr-<version>-aarch64-apple-darwin.tar.gz
   media-sorterr-<version>-x86_64-pc-windows-msvc.zip
   SHA256SUMS
   ```

   and publishes `ghcr.io/<owner>/media-sorterr:<version>` and `:latest`.

Without a PAT, the release workflow dispatches `release-artifacts.yml` itself
after tagging, so binaries are still built automatically. If that dispatch ever
fails, open **Actions → release artifacts → Run workflow**, enter the tag (for
example `v0.2.0`), and run it.

## Winget

The first `mediasorterr.MediaSorterr` version must be submitted manually; see
[`packaging/winget/README.md`](../packaging/winget/README.md). After that,
`.github/workflows/winget.yml` publishes each release automatically when the
`WINGET_TOKEN` secret is configured. Winget verifies hashes but does not bypass
SmartScreen or Mark-of-the-Web.

## Manual checks before merging a release PR

- CI is green on the release branch.
- The changelog reads well and does not contain internal noise.
- Breaking changes are called out.
- Docker build still succeeds (the artifact workflow enforces it).

## Rolling back a bad release

1. Do not delete the tag if the container image was already pulled.
2. Mark the GitHub release as a pre-release or edit the notes.
3. Fix forward with a `fix:` commit; release-plz will bump the patch version.
4. If the binary is unusable, publish a new patch release and update `latest`.

## Making the repository public later

The repository is currently private. Before switching visibility:

- Confirm `RELEASE_PLZ_TOKEN` and Actions permissions are set. Public repos get
  free standard runners; arm64 Linux is built with `cross`, so no paid arm64
  runner is required.
- Verify no secrets or personal paths are committed:
  `git log -p | rg -i 'token|secret|password'` and check `config/`.
- Enable private vulnerability reporting and Dependabot alerts.
- Add repository description, topics (`rust`, `self-hosted`, `photo-manager`,
  `media-organizer`, `axum`), and the README screenshot.
- Check that badges resolve and the license is detected as GPL-3.0.
- Keep `main` protected with CI required.
