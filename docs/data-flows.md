# Data Flows and Sequence Diagrams

**Owner:** Architecture · **Last reviewed:** 2026-11-10

All diagrams are Mermaid so they render in review and diff cleanly.

## 1. Device attach → capability report

```mermaid
sequenceDiagram
  participant OS as Host OS
  participant UI
  participant Core as unimount-core
  participant Part as unimount-partition
  participant Reg as driver registry
  participant Drv as unimount-fs-*

  OS->>UI: device added (BSD name / udev event / WM_DEVICECHANGE)
  UI->>Core: enumerate_devices()
  Core->>Part: read partition table (MBR/GPT)
  Part-->>Core: partitions + signatures
  Core->>Reg: match(signature)
  Reg->>Drv: probe(dev)
  Drv-->>Reg: ProbeReport { fs, version, dirty, features }
  Reg-->>Core: driver + capabilities
  Core-->>UI: DeviceView { identity, fs, rw_capable, warnings }
```

Bounded work: probing reads at most 4 MiB per partition and never writes. Unrecognised
filesystems are reported as `Unsupported`, never guessed.

## 2. Mount (read-write) on macOS

```mermaid
sequenceDiagram
  participant U as User
  participant App as SwiftUI app
  participant Ext as FSKit extension
  participant Helper as Privileged helper
  participant Core as unimount-core
  participant Blk as unimount-block

  U->>App: Mount read-write
  App->>Helper: XPC mount(identity, mode=rw)
  Helper->>Helper: verify client signature + consent
  Helper->>Core: Session::mount(FormatTarget-less MountRequest)
  Core->>Blk: open(device, exclusive)
  Core->>Core: state Ready→Preparing
  Core->>Ext: publish volume handle
  Ext-->>App: volume URL
  App-->>U: mounted at /Volumes/…
  Note over Ext,Core: file ops flow through MountedFs
```

Failure modes: device busy → `Device::Busy` before any write; dirty journal → mount
read-only with warning; identity mismatch → abort with `Policy::Denied`.

## 3. Write path and durability barrier

```mermaid
sequenceDiagram
  participant VFS as Host VFS
  participant Ext as Volume provider
  participant Mnt as unimount-mount
  participant Drv as driver
  participant J as unimount-integrity
  participant Dev as BlockDevice

  VFS->>Ext: write(inode, offset, buf)
  Ext->>Mnt: MountedFs::write
  Mnt->>Drv: write
  Drv->>J: stage(metadata record)
  J->>Dev: write intent blocks
  J->>Dev: flush()  %% durability barrier
  Drv->>Dev: write data blocks
  Drv->>Dev: write metadata blocks
  Drv->>J: commit()
  J->>Dev: flush()
  Drv-->>VFS: bytes written
```

Ordering guarantees are normative; see [lld.md](lld.md) §6.

## 4. Format pipeline

```mermaid
sequenceDiagram
  participant U as User
  participant App
  participant Helper as Privileged helper
  participant Core
  participant Fmt as unimount-format
  participant Drv as driver

  U->>App: Format as exFAT, label "BACKUP"
  App->>Helper: XPC format_preflight(identity)
  Helper->>Core: probe + identity re-check
  Core-->>App: FormatPlan { fs, size, warnings, irreversible: true }
  U->>App: type label + confirm
  App->>Helper: XPC format_execute(plan_token, consent_nonce)
  Helper->>Fmt: run(plan) on worker thread
  Fmt->>Drv: format(dev, opts)
  Fmt->>Fmt: verify (re-read geometry, root dir, label)
  Fmt-->>App: progress events + FormatReport
  App-->>U: success, offer mount
```

Guarantees: unmounted-only, exclusive claim, plan token is single-use and expires in 120 s,
cancellation is only honoured before the first metadata write, and every step emits a
structured audit event.

## 5. Eject / surprise removal

```mermaid
sequenceDiagram
  participant OS
  participant UI
  participant Core
  participant Drv

  OS->>UI: device about to disappear
  UI->>Core: drain(session)
  Core->>Drv: sync(), then unmount(force=false)
  Drv-->>Core: flushed + journal clean
  Core-->>UI: SafeToRemove
  Note over Core,Drv: on timeout → forced unmount, log WARN, mark volume "unclean" for next mount
```

A surprise removal at any point must leave the volume mountable (possibly after journal
replay). This is asserted in `tests/soak` with random detach timings.
