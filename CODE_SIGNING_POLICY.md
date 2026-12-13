# Code signing policy

## Project

`media-sorterr` — https://github.com/basraven/media-sorterr

Maintainer: Sebastiaan Raven (`@basraven`).

## What is signed

Only Windows release binaries produced by the GitHub Actions workflow
[`.github/workflows/release-artifacts.yml`](.github/workflows/release-artifacts.yml)
from a tagged commit in this repository are eligible for signing.

The workflow builds `media-sorterr.exe` on a GitHub-hosted Windows runner,
uploads it as a GitHub Actions artifact, submits it to SignPath, and packages the
signed executable. No developer machine or locally built binary is signed.

## Signing service

Signing is provided by [SignPath.io](https://signpath.io) through the
[SignPath Foundation](https://signpath.io/solutions/open-source-community)
program for open-source projects. Private keys are held in SignPath's HSM and are
never exposed to GitHub Actions or contributors.

## Approval

The maintainer (`@basraven`) is the only person authorized to approve signing
requests. SignPath project and signing-policy configuration is restricted to the
maintainer account.

## Reproducibility and origin

- Releases are cut from `main` by release-plz and tagged `vX.Y.Z`.
- The signing workflow runs only for `v*` tags or a manual dispatch of an existing
  tag.
- All jobs run on GitHub-hosted runners.
- Artifacts are built with `cargo build --locked`.

## Reporting

Security issues: see [SECURITY.md](SECURITY.md). Signing incidents should be
reported to the maintainer and to SignPath support.

## SmartScreen

A signature removes "Unknown Publisher". SmartScreen reputation still builds over
time; Microsoft removed the EV instant-trust bypass in August 2024. See
[docs/SIGNING.md](docs/SIGNING.md).
