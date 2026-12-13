# Security policy

## Supported versions

Security fixes land on the latest release line. Pre-1.0 releases may introduce
behavioral changes, but safety fixes are backported to the most recent minor
release when practical.

| Version | Supported |
| --- | --- |
| latest 0.x | ✅ |
| older 0.x | ❌ |

## Reporting a vulnerability

Please **do not open a public issue** for security problems.

Use GitHub's private reporting flow:

1. Go to **Security → Advisories → Report a vulnerability** in this repository.
2. Include affected version, platform, a minimal reproduction, and impact.
3. Expect an acknowledgement within a few days. We will coordinate disclosure
   and credit unless you prefer otherwise.

## Scope

In scope:

- authentication and authorization bypasses (dev/forward-auth modes);
- path traversal or writes outside the landing zone/archive;
- approval-gate or run record bypasses;
- transferring or deleting files without verification;
- embedded console XSS or CSRF;
- secret leakage through logs or API responses.

Out of scope:

- misconfiguration that exposes an unauthenticated dev-mode console to a
  network (documented; use forward-auth);
- reports requiring local filesystem or admin access;
- denial of service from intentionally huge local datasets;
- third-party services (Nominatim, ntfy, Authentik).

## Default posture

- `media-sorterr serve` binds loopback and uses `auth.mode=dev` unless configured
  otherwise.
- Non-loopback dev binds require `auth.dev_bypass_confirm=true`.
- `/api/config` and `/api/settings` redact secret values.
- Analysis never opens source files for writing; execution requires an approved
  plan and re-hashes sources first.
- Rollback requires a run record and verifies hashes before changing files.

See [docs/SECURITY.md](docs/SECURITY.md) for the deployment threat model and
hardening checklist.
