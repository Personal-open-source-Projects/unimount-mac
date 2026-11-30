# CI/CD

Workflows are added in Phase 1; this note fixes the gates first so pipelines cannot drift.

| Workflow (planned) | Trigger | Gates |
| --- | --- | --- |
| `pr-fast.yml` | PR | fmt, clippy, unit + integration, fuzz smoke, `cargo deny`, docs links |
| `pr-macos.yml` | PR touching `apps/`, `crates/`, `proto/` | Swift build arm64 + x86_64, universal2 arch gate, smoke mount |
| `nightly.yml` | schedule | compatibility suite, fault-injection matrix, 10 min fuzz per target, perf |
| `release.yml` | tag | 24 h fuzz, soak, signed universal2 DMG/PKG, notarisation, SBOM, checksums |

Rules: pin third-party actions by commit SHA; `permissions: contents: read` by default and elevate
per job only; credentials in protected environments with required reviewers (never in PR workflows);
caches keyed on toolchain + lockfile; path filters keep core-only PR feedback under 10 minutes;
never bypass a red gate with `continue-on-error` — fix or quarantine with an issue and expiry date;
upload the failure bundle (image + seed + fault step) with artifacts; no destructive disk operations
on shared runners.
