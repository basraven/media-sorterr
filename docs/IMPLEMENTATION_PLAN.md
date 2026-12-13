# Implementation plan

> v0.1 implements phases 0–8 below. Open follow-ups: native Authentik OIDC
> (`media-sorterr-4wt`) and local ONNX execution providers (`media-sorterr-bap`).

Work is tracked in Beads (`bd list`, `bd ready`). This file is the human-readable
plan; the issue IDs below are the durable source of truth.

| Phase | Bead | Deliverable |
| --- | --- | --- |
| 0 | `media-sorterr-9gi` | Architecture, config schema, workspace, core types, settling, store |
| 1 | `media-sorterr-iuv` | EXIF/MP4/filename metadata, GPS/time/device enrichment, optional geocoding |
| 2 | `media-sorterr-n64` | Read-only scanner, settling loop, time/spatial clustering, confidence |
| 3 | `media-sorterr-vs5` | Plan builder, templates/sanitization, SHA-256 + dHash dedupe, archive index |
| 4 | `media-sorterr-zpm` | Approval-gated executor, EXDEV fallback, run record, rollback |
| 4b | `media-sorterr-tkw` | Read-only archive dedup scan + approved quarantine cleanup, keeper policy, rollback |
| 5 | `media-sorterr-m0z` | axum API, embedded GUI, review/edit/approve/execute |
| 6 | `media-sorterr-0m4` | Background jobs, ntfy, forward-auth + explicit dev bypass |
| 7 | `media-sorterr-9qy` | Inference trait, local CPU visual features, remote worker stub, cpu/gpu config |
| 8 | `media-sorterr-732` | Tests, test-content run, Dockerfile, README, security review |
| later | `media-sorterr-4wt` | Native Authentik OIDC (PKCE, cookie sessions, groups) |
| later | `media-sorterr-bap` | Optional ONNX backend with CPU/CUDA/TensorRT/DirectML |

## Sequencing

1. **Foundation (done in scaffold)**
   - Workspace, dependency policy, `Config` defaults/validation/env overlay.
   - Domain types for metadata, plans, clusters, decisions, run records.
   - Atomic JSON store, archive index, event log.
   - Persisted settling guard and read-only scanner.
   - Template token expansion + Windows/Linux sanitization + collision suffixes.
   - SHA-256 streaming helper.

2. **Media + planning**
   - Probe JPEG/TIFF via `kamadak-exif`; MP4/MOV via `mp4parse` + `mvhd` reader.
   - Filename timestamp fallback; mtime last resort.
   - Visual features + dHash CPU backend; remote worker client.
   - Cluster by time gap (+ optional spatial split); extrapolate time/GPS/device
     from cluster neighbors; optional cached reverse geocoding.
   - Build target paths, dedupe within plan and archive, save draft plan.

3. **Execution**
   - Approval gate; source re-verification; atomic copy; EXDEV move fallback.
   - Per-item run record updates; archive index; plan completion status.
   - Rollback with hash verification and per-entry outcomes.
   - Archive dedup: keeper policy + approved moves into quarantine, recorded and
     reversible; quarantine excluded from scans/indexes.

4. **GUI + API**
   - Analyze/execute as background jobs; progress polling.
   - Plan review with cluster and item editing, approve/deny, destination tree,
     low-confidence/duplicate badges, transfer mode per item/cluster/batch.
   - ntfy on approval-needed and job completion.
   - Forward-auth and explicit dev bypass; fail closed on ambiguous config.

5. **Validation**
   - Unit tests: sanitization, templates, settling, clustering, approval gate,
     run record rollback, collision handling, EXDEV simulation where practical.
   - End-to-end run against `./test-content` in **copy** mode into a temp archive,
     then rollback, asserting sources are untouched.
   - `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`.
   - Docker build (Alpine/musl, no external runtime deps beyond CA certs/tzdata).

## Explicit non-goals (v0.1)

* Mount management (SMB/NFS) — host responsibility.
* Multi-user concurrent writers — single planner/executor process owns the work dir and archive metadata.
* Mandatory FFmpeg or model downloads — optional features only.
* Video perceptual dedupe without the optional FFmpeg feature.
* Metadata write-back before the dedicated writer lands — policy + config only.
