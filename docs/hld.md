# High-Level Design (HLD)

**Owner:** Architecture · **Last reviewed:** 2026-11-10 · **Status:** baseline for Phase 0

## 1. Context and goals

UniMount gives a host OS native-feeling read/write access to filesystems it does not
ship support for, plus a safe formatting pipeline for those filesystems.

Goals, in priority order:

1. **Never corrupt user data.** Crash and power-loss consistency outranks throughput.
2. **Native integration.** Mounts appear as normal local volumes; no Finder/Explorer
   workarounds, no SIP or kernel-extension bypass.
3. **macOS-native delivery.** Mounts appear as normal volumes in Finder; no kernel extension,
   no SIP or boot-security changes. The core stays host-agnostic so a future host is additive.
4. **Least privilege.** The user-facing app is sandboxed; raw block access lives in a small,
   audited, separately signed component.
5. **Extensible drivers.** A new filesystem is a new crate implementing one trait, not a fork.

Non-goals: network filesystems, RAID/LVM assembly, full fsck implementations, data recovery,
replacing first-party drivers where the host already provides one, **and Linux/Windows host
applications** (v1 reads and writes Windows/Linux *formats* on macOS).

## 2. System context (C4 level 1)

```mermaid
flowchart LR
  user([User])
  uni[UniMount]
  disk[(External disk)]
  os[Host OS: DiskArbitration / udev / SetupAPI]
  fs[macOS volume subsystem: FSKit / VFS]

  user -->|mount, format, eject| uni
  uni -->|enumerate, claim, read-write sectors| disk
  uni <-->|device notifications| os
  uni -->|publish mounted volume| fs
  fs -->|file operations| uni
```

## 3. Container view (C4 level 2)

```mermaid
flowchart TB
  subgraph Host["Host-native layer"]
    UI[SwiftUI application]
    EXT[Volume provider<br/>FSKit extension / FUSE-T session]
    HLPR[Privileged helper service]
    IPC[[IPC: XPC]]
    UI --> IPC
    EXT --> IPC
    IPC --> HLPR
  end
  subgraph Core["Rust core (shared everywhere)"]
    FFI[unimount-ffi<br/>C-ABI + UniFFI]
    DOM[unimount-core<br/>orchestration + policy]
    BLK[unimount-block<br/>raw I/O]
    PART[unimount-partition]
    FS[Filesystem driver registry]
    DRV[ntfs · fat · exfat · ext · btrfs]
    FMT[unimount-format]
    MNT[unimount-mount]
    INTG[unimount-integrity]
    SEC[unimount-security]
  end
  EXT --> FFI
  HLPR --> FFI
  FFI --> DOM
  DOM --> MNT
  DOM --> FMT
  DOM --> PART
  MNT --> FS
  FMT --> FS
  FS --> DRV
  DRV --> BLK
  MNT --> BLK
  FMT --> BLK
  DRV --> INTG
  BLK --> INTG
  DOM --> SEC
```

| Container | Responsibility | Must not |
| --- | --- | --- |
| UI application | Discovery, device list, mount/format wizard, progress, errors, settings | Open block devices or parse filesystem metadata |
| Volume provider | Translate host VFS callbacks into core read/write calls | Interpret on-disk structures |
| Privileged helper | Device claim, raw I/O, mount registration, helper-side policy check | Render UI, run network I/O |
| `unimount-core` | Session lifecycle state machine, policy, job orchestration, cancellations | Touch `/dev` directly (it goes through `unimount-block`) |
| `unimount-fs-*` | One filesystem: probe, mount, read/write, format | Know about other filesystems or hosts |
| `unimount-integrity` | Journaling/replay, checksums, cache-flush barriers, crash recovery | Decide policy |

## 4. Key runtime flows

1. **Attach:** host notification → device enumeration → probe partitions and signatures →
   driver registry match → UI row with capability badges (read-only / read-write / unsupported).
2. **Mount:** user intent → policy check (read-only default for unverified/foreign metadata) →
   helper claims exclusive device → driver opens with write policy → volume published to VFS.
3. **Write:** VFS call → session read/write → driver metadata + data write → integrity barrier →
   flush → acknowledgment. Ordering is described in [lld.md](lld.md) §6.
4. **Format:** destructive-action confirmation → helper re-probes for identity drift →
   wipe policy → driver `format` → verification read-back → optional initial mount.
5. **Eject / detach:** quiesce writes → flush → unmount → release claim → UI state reset.

Detailed sequence diagrams: [data-flows.md](data-flows.md).

## 5. Deployment view

| Host | UI | Volume provider | Privileged path | Distribution |
| --- | --- | --- | --- | --- |
| macOS 15.6+ (Apple Silicon + Intel) | SwiftUI app (sandboxed), universal2 | FSKit app extension | `SMAppService` daemon + XPC | Developer ID, notarized DMG/PKG (no Mac App Store: sandbox cannot claim raw devices) |
| macOS 12–15.5 (older Intel) | same app, universal2 | FUSE-T fallback provider (kext-free) | same privileged helper | [same artifact; degraded-capability badges] |
| Other hosts | — | — | — | Out of scope |

## 6. Non-functional requirements

| Attribute | Target |
| --- | --- |
| Mount time (cold, 1 TB NTFS) | ≤ 1.5 s to first directory listing |
| Sequential read | ≥ 85% of raw device throughput; no write amplification beyond filesystem journal |
| Metadata latency (readdir/getattr) | ≤ 2 ms p95 on cached tree |
| Memory | ≤ 60 MB resident for idle mounted volume; streaming I/O, no whole-bitmap loads |
| Crash safety | zero torn metadata windows; documented recovery on next mount |
| Format | offline (unmounted), progress-reporting, cancellable before the first metadata write |
| Accessibility | full keyboard navigation, VoiceOver/Narrator/Orca labels on all controls |
| Localisation | externalised strings from day one; English first |

## 7. Architectural constraints

- **macOS ships one universal2 binary** (`arm64` + `x86_64`). FSKit is the primary volume
  provider on 15.6+; the kext-free FUSE-T fallback serves Intel Macs that cannot run it.
  See [ADR-0007](adr/0007-universal-macos-support.md) and
  [macos-platform.md](macos-platform.md).

- Rust core is `no_std`-agnostic in spirit but targets stable std; no `async` runtime inside
  the volume-provider call path (host callbacks are synchronous/thread-pooled).
- The Rust core never links Apple-only frameworks; host specifics live in `apps/*` and
  `platform/*`.
- FFI surface is **explicit, versioned, and allocator-symmetric**: all buffers cross via
  caller-owned slices or explicit free functions.
- No `unsafe` outside `unimount-block`; that crate documents every block with a safety proof.
- Driver crates are independent: no driver may depend on another driver.

## 8. Risks and mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Metadata corruption on detached write | Data loss | Write-ahead journal in `unimount-integrity`, barrier-before-ack, soak + fault-injection suites |
| Formatting the wrong disk | Catastrophic | Double identity check (serial + size + signature hash), typed `FormatTarget` token, no path-based API |
| Privilege escalation via helper | System compromise | Minimal helper API, peer validation (code signature/UID), no shell-outs, fuzzed IPC decoder |
| Third-party driver crate bugs | Corruption or panic | FFI-free trait boundary, fuzz targets per driver, differential tests against `ntfs-3g`/`e2fsprogs` |
| Host API churn (FSKit) | Schedule | Host adapter interfaces pinned in `docs/macos-platform.md`; core independent of host API; FUSE fallback already proves the adapter seam |
| Intel-only regressions (SIMD, paths, assumptions) | Broken Tier 1/2 support | Universal2 CI builds, Intel runner smoke suite, runtime SIMD detection, arch check before notarisation |
| App Store rejection | Distribution | Notarised direct distribution as the supported channel |

## 9. Phase mapping

Phase 0 (this skeleton) → Phase 1 read-only mount → Phase 2 read-write + format →
Phase 3 format coverage + release hardening. Gate criteria: [roadmap.md](roadmap.md).
