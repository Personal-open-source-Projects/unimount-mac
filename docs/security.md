# Security

**Owner:** Security · **Last reviewed:** 2026-11-10 · **Method:** STRIDE over trust boundaries.

A defect here is not "an app bug": UniMount holds a root-owned raw-disk write primitive and is the
last thing between a user and irrecoverable data loss.

## 1. Assets

| Asset | Impact if compromised |
| --- | --- |
| User data on external media | Loss or corruption, unrecoverable |
| Foreign filesystem metadata | Volume loss; Windows/Linux may refuse to mount it |
| Host integrity (root) | Full system compromise |
| Privileged helper | Persistence, arbitrary raw-disk access |
| Device identity / audit trail | Silent formatting of the wrong disk |
| Filenames and usage | Disclosure via logs or diagnostics |

## 2. Trust boundaries

```text
untrusted: media content, device firmware, user labels
  ── A ──  core parsers (Rust, safe code)
semi-trusted: sandboxed app + FSKit extension
  ── B ──  XPC (typed, authenticated, fuzzed decoder)
trusted: privileged helper (small, audited)
  ── C ──  kernel/OS APIs (FSKit, DiskArbitration, raw I/O)
```

## 3. STRIDE

| Threat | Scenario | Mitigation |
| --- | --- | --- |
| Spoofing | Malicious local process talks to the helper | XPC audit token → code signature + team ID + bundle-ID allow-list; no network transport |
| Spoofing | Cloned device serial | Identity = serial + size + signature hash; mismatch blocks destructive ops |
| Tampering | Crafted image exploits a parser | Safe Rust, bounded reads, full validation, fuzzing |
| Tampering | Disk swapped between preflight and format | Identity re-verified immediately before first write; single-use plan token |
| Tampering | Unclean detach tears metadata | Journal + barrier ordering; idempotent replay; fault-injection suite |
| Repudiation | User denies formatting | Append-only audit event (identity hash, time, result) |
| Info disclosure | Diagnostics leak names/content | Redaction: no names, no paths beyond mount point, no raw bytes; opt-in export |
| Info disclosure | Verbose logs | No filenames above `debug`; tests assert redaction |
| DoS | Hostile image loops or OOMs | Loop bounds on every tree walk, allocation caps, probe timeouts |
| DoS | Format starves the system | I/O priority, progress + cancel, one destructive job per device |
| Elevation | Helper accepts a path | Typed `DeviceIdentity` only; no string paths, no shell |
| Elevation | UI compromise reaches root | Helper exposes only the IPC command set and validates every parameter |
| Elevation | Dynamic-library hijack | Hardened runtime, no rpath injection, signed bundled libs, `DYLD_*` scrubbed |
| Supply chain | Malicious crate or build script | Lockfile, `cargo deny`, vendored third-party, pinned tool versions |

Out of scope: physical disk theft (no encryption), an already-compromised host, BitLocker/LUKS
decryption, drive firmware attacks. The Tier 2 FUSE-T component is accepted with a pinned version,
hash check, and documented degradation.

## 4. Privilege model

Nothing that renders UI or parses untrusted input runs elevated.

| Component | Privilege |
| --- | --- |
| UI app | sandboxed, no device access |
| Volume provider (Tier 1) | FSKit extension sandbox |
| Volume provider (Tier 2) | FUSE-T session inside the helper |
| Helper | launchd daemon (root), hardened runtime, no sandbox |
| CLI | unprivileged; talks to the helper over XPC |

Elevation is required only to open a raw device and to register a mount. Every command passes five
checks: transport auth → action auth (allow-list) → resource eligibility (removable, not the system
disk) → consent (single-use nonce for destructive work) → audit. Failures return `policy.denied` /
`ipc.unauthorized` without revealing whether the device exists.

Lifecycle: register once via `SMAppService` (no `sudo`); no repeated prompts for mounting; format
always requires preflight + consent; helper updates atomically with the app (mismatch refuses to
run); uninstall deregisters the daemon and disables the extension.

Hardening baseline: hardened runtime/no JIT, minimal filesystem access (claimed device + state dir
only), no sockets, no `fork`/`exec` after startup, `DYLD_*` scrubbed, descriptor caps, signed and
notarised binaries.

## 5. Secure coding rules (CI-enforced)

| Rule | Enforcement |
| --- | --- |
| `unsafe` only in `unimount-block`, each with `// SAFETY:` | `#![deny(unsafe_code)]` elsewhere |
| No `unwrap`/`expect`/panic in library code | `clippy::unwrap_used`, `expect_used` (tests exempt) |
| No indexing on untrusted offsets | `get()`/`get_mut()`; `clippy::indexing_slicing` denied in drivers |
| No unchecked disk-field arithmetic | checked ops; `clippy::arithmetic_side_effects` reviewed |
| No `transmute` / struct overlay of on-disk data | review, explicit endian conversion |
| No unbounded loops/allocations from disk values | loop budget helper, allocation caps |
| No `Command`/exec in core or helper | `cargo deny` banned API + review |
| No network crates in core/helper | `cargo tree` gate |
| Panics never cross FFI | `catch_unwind` + test |

Input rules: validate every length/offset/count before allocation; validate names for the target
format and never build host paths from them; cap IPC frames at 1 MiB; validate config against a
schema and reject unknown keys. State files are mode 0600 and contain identities/labels only.
No telemetry by default; diagnostics are opt-in and redacted.

Review checklist for privileged paths: command is in the contract and authorised; parameters typed
(no paths, no shell); identity re-verified after the last user interaction; failure leaves a
replayable volume; audit event emitted; hostile-input test or fuzz target added; threat/privilege
docs updated if anything new is exposed.

## 6. Supply chain

- `Cargo.lock` committed and pinned by checksum; `--locked` builds in clean runners.
- New crate needs: maintenance signal, no network in `build.rs`, licence MIT/Apache-2.0/BSD/ISC
  (copyleft needs an ADR), and an entry in `third_party/README.md`.
- Banned: crates that shell out for privileged work, unmaintained advisories, duplicate crypto.
- Third-party binaries (FUSE-T) pinned by version + SHA-256, installed via the official channel,
  verified at runtime.
- SBOM (CycloneDX) per release; `unimount_build_info()` exposes commit, toolchain, target, SBOM id.
- `cargo audit`/`cargo deny` daily and per PR: fix `high` within 7 days, `medium` within 30.
  A driver can be disabled via compile-time feature flag without reverting the product.
- Signing: Developer ID on every executable, hardened runtime, notarised + stapled DMG, SHA-256
  published per artifact.

## 7. Release security gates

1. `cargo deny` + `cargo audit` clean; `unsafe` count reviewed, never silently growing.
2. Fuzz: 24 h cumulative per driver on the release branch; IPC decoder fuzzed.
3. Fault-injection matrix and soak suite green.
4. Threat model reviewed for any new IPC command, driver, or entitlement.
5. SBOM, signatures, notarisation and single-arch checks all pass.
