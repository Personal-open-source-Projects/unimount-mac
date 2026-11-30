# macOS Platform

**Owner:** Platform · **Last reviewed:** 2026-11-10

## 1. Support tiers

| Tier | Hardware | macOS | Volume provider | Status |
| --- | --- | --- | --- | --- |
| 1 | Apple Silicon (M1+) | 15.6 – current | FSKit extension | Primary |
| 1 | Intel 2018+ | 15.6 – current | FSKit extension | Supported, same features |
| 2 | Intel Macs capped below 15.6 | 12.x – 15.5 | FUSE-T fallback | Supported with documented limits |
| 3 | Intel | < 12 | — | Unsupported; installer refuses |

Every artifact is **universal2** (`arm64` + `x86_64`); there is no arch-specific download.

FSKit exists from 15.4, but 15.4/15.5 shipped with mount-reliability defects (Apple FB17772372),
so 15.6 is the guaranteed line. At runtime, prefer FSKit when available *and* the module reports
healthy; otherwise fall back.

```text
provider :=
  if macOS 15.6+ and FSKit module enabled and healthy probe → FSKitProvider
  else if FUSE-T present and mountable                   → FuseTProvider  ("Compatibility mode")
  else                                                    → NoProvider     (install guidance)
```

Selection is logged with a reason, and users may force the fallback in Advanced settings.

### Fallback differences (shown in UI)

| Capability | FSKit | FUSE-T |
| --- | --- | --- |
| Mount point in `/Volumes` | native | via NFS shim |
| Read-write | yes | yes |
| xattrs / ACLs | full | partial, best effort |
| `statfs` accuracy | exact | approximate |
| Metadata latency | baseline | ~1.5–3× |
| Finder eject | native | helper-handled |
| SIP / boot-security changes | none | none |

## 2. Targets

| Target | Type | Deployment | Entitlements |
| --- | --- | --- | --- |
| `UniMountApp` | SwiftUI app | macOS 12.0 | sandbox, user-selected files, no network |
| `UniMountFSKitExtension` | `UnaryFileSystemExtension` | macOS 15.6 | sandbox + `com.apple.developer.fskit.fsmodule` |
| `UniMountHelper` | `SMAppService` daemon | macOS 12.0 | hardened runtime, **no** sandbox (raw device access) |
| `UniMountMenuBar` | login item | macOS 12.0 | sandbox, no network |

No temporary-exception or network entitlements anywhere. Any entitlement change needs a security
review (`security.md`).

```text
platform/macos/
├── entitlements/    one .entitlements per target
├── launchd/         com.unimount.helper.plist
├── plists/          Info.plist fragments, FSKit module attributes, PrivacyInfo.xcprivacy
└── notarization/    notarytool profile notes and staple/validate steps (no secrets)
```

launchd plist: `Label=com.unimount.helper`, `MachServices=com.unimount.helper.xpc`,
`BundleProgram=Contents/Helpers/UniMountHelper`, `RunAtLoad=false`, `ProcessType=Interactive`.
No `ProgramArguments`, no shell wrapper, no `KeepAlive` restart loop (a crashing helper must stay
down so the UI can report `ipc.helper_unavailable`).

## 3. Integration behaviour

- **Startup:** check ABI version and helper health; request FSKit extension enablement on first run
  (deep link to System Settings). Until enabled, discovery and formatting work but volumes cannot
  be published through FSKit.
- **Discovery:** DiskArbitration appeared/changed callbacks feed `device.added/removed`. Tag our own
  published volumes to avoid feedback loops.
- **Publish:** `loadResource` → helper `session.mount(identity, mode)` → core. FSKit callbacks map
  1:1 to core calls on a pool thread; `probeResource` completes in < 300 ms or reports "not
  recognised".
- **Eject:** core `drain()` → `DADiskUnmount`/`DADiskEject`. If drain times out, ask before forcing.
- **Failure:** disabled extension → banner, discovery still works; helper missing → mount/format
  disabled with repair action; unplug mid-write → `device.detached`, provider tears down; FSKit
  mount failure → retry once via FUSE-T if present; app under Rosetta → helper refuses to start.

## 4. Build rules (both architectures)

- Rust targets `aarch64-apple-darwin` **and** `x86_64-apple-darwin`; lipo static libs into one
  `UniMountCore.xcframework`. Never build one slice only.
- Swift: `ARCHS = arm64 x86_64`, `ONLY_ACTIVE_ARCH = NO` in Release. Arch gate: `lipo -archs` on
  app, extension, helper, menu bar must print `x86_64 arm64` before notarisation.
- Baseline CPU features only: x86_64 → SSE2, arm64 → NEON. No `target-cpu=native`; SIMD paths use
  runtime detection.
- The helper refuses to run translated (`sysctl.proc_translated`) rather than serving an Intel
  process from an arm64 daemon.
- Do not assume 16 KiB pages, unified memory, `arm64e`, `/opt/homebrew`, or T2-only APIs.
- Intel tests run natively (runner/VM), not through Rosetta.

## 5. Signing and notarisation

Sign inner binaries first (helper → extension) with the same Developer ID, then the app, DMG, PKG.
Hardened runtime on all executables. Then `notarytool submit --wait`, `stapler staple`,
`stapler validate`, `spctl -a -vvv`. Keep the notarisation log id with the release; credentials
live in a keychain profile on the release machine, never in the repo.
