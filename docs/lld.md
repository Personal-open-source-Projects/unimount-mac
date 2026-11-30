# Low-Level Design (LLD)

**Owner:** Architecture · **Last reviewed:** 2026-11-10 · **Status:** baseline for Phase 0

Companion to [hld.md](hld.md). This document fixes module boundaries, traits, error and
concurrency models, and on-disk write ordering. Per-crate detail is in
[`crates/README.md`](../crates/README.md).

## 1. Crate dependency graph

Arrows mean "depends on". The graph is acyclic and enforced in CI (`cargo tree` check).

```mermaid
flowchart TD
  types[unimount-types]
  core[unimount-core]
  block[unimount-block]
  part[unimount-partition]
  fstrait[unimount-fs]
  drv[unimount-fs-ntfs / fat / exfat / ext / btrfs]
  fmt[unimount-format]
  mnt[unimount-mount]
  intg[unimount-integrity]
  sec[unimount-security]
  ipc[unimount-ipc]
  ffi[unimount-ffi]
  tel[unimount-telemetry]
  cli[unimount-cli]
  kit[unimount-testkit]

  core --> types
  core --> fstrait
  core --> mnt
  core --> fmt
  core --> part
  core --> sec
  core --> tel
  fstrait --> types
  drv --> fstrait
  drv --> intg
  drv --> block
  mnt --> fstrait
  mnt --> block
  fmt --> fstrait
  fmt --> part
  fmt --> block
  part --> block
  part --> types
  block --> types
  intg --> types
  sec --> types
  ipc --> types
  ffi --> core
  ffi --> ipc
  ffi --> types
  cli --> core
  cli --> ffi
  kit --> fstrait
  kit --> block
```

Layering rules (CI-enforced):

- `unimount-types` depends on nothing internal and contains no I/O.
- `unimount-block` is the only crate allowed `unsafe`; it exposes safe trait objects.
- Drivers may depend on `unimount-fs`, `unimount-integrity`, `unimount-block` — never on
  `unimount-core`, each other, or host crates.
- `unimount-core` never depends on a concrete driver; it resolves them through the registry.

## 2. Core traits (contracts, not code)

```text
trait BlockDevice          // unimount-block
  fn geometry() -> Geometry              // sector size, capacity, logical/physical
  fn read_at(offset, buf) -> Result<usize>
  fn write_at(offset, buf) -> Result<usize>
  fn flush() -> Result<()>               // barrier: durable after return
  fn discard(range) -> Result<()>        // advisory
  fn is_writable() -> bool

trait FilesystemDriver     // unimount-fs
  fn id() -> FsId
  fn probe(dev: &dyn BlockDevice) -> ProbeReport      // Cheap, read-only, bounded reads
  fn capabilities() -> CapabilitySet                  // rw, journal, resize, trim, case, xattr
  fn mount(dev, opts: &MountOptions) -> Result<Box<dyn MountedFs>>
  fn format(dev, opts: &FormatOptions) -> Result<FormatReport>
  fn check(dev, mode: CheckMode) -> Result<CheckReport>

trait MountedFs            // unimount-fs
  fn lookup(parent: Inode, name: &[u8]) -> Result<Entry>
  fn readdir(inode: Inode) -> Result<DirStream>
  fn read(inode, offset, buf) -> Result<usize>
  fn write(inode, offset, buf) -> Result<usize>
  fn create / unlink / rename / setattr / statfs …
  fn sync() -> Result<()>
  fn unmount(force: bool) -> Result<()>

trait JournalTarget        // unimount-integrity
  fn stage(record: MetadataRecord) -> Result<()>
  fn commit() -> Result<()>
  fn replay(dev) -> Result<ReplayReport>
```

`MountOptions` and `FormatOptions` are plain data in `unimount-types`, `#[non_exhaustive]`
with builder-style constructors, so new fields are not breaking changes across FFI.

## 3. Session state machine (`unimount-core`)

```text
Detected ──probe ok──▶ Ready ──mount(req)──▶ Preparing ──▶ Mounted ──▶ Draining ──▶ Ready
   │                     │                        │                      │
   │                     └─format(req)─▶ Confirming ──▶ Formatting ──▶ Verifying ──▶ Ready
   │                                                               
   └─probe fail─▶ Unsupported / Unreadable (terminal until re-probe)
```

Rules:

- Every transition is a method on `Session` returning `Result<State>`; illegal transitions
  return `Error::InvalidTransition`, never panic.
- `Draining` rejects new writes, waits for in-flight I/O with a bounded timeout, flushes,
  then flushes the journal. Forced unmount is a distinct, logged operation.
- A session is keyed by `DeviceIdentity { serial, size_bytes, signature_hash }` — not by
  `/dev/diskXsY` path, which is not stable across replug.
- Formatting requires a `FormatTarget` token minted only by `Session::begin_format()`,
  which re-verifies identity immediately before the first destructive write.

## 4. Threading and I/O model

| Layer | Model |
| --- | --- |
| Host VFS callbacks | Blocking per-request, dispatched on a bounded thread pool (core count, min 4, max 32) |
| Driver internal I/O | Synchronous `pread`/`pwrite`-style via `BlockDevice`; optional per-inode readahead |
| Long jobs (format, check, wipe) | Dedicated worker thread + progress channel; cancellable at checkpoint boundaries |
| Journal | Single-writer thread; commits batched, fsync-like barrier on `commit()` |
| Locking | `parking_lot`-style mutexes; lock order documented per driver: superblock → group → inode |

No lock is held across an `BlockDevice::read_at`/`write_at` call where avoidable; the
block layer's own mutex only serialises overlapping metadata regions.

## 5. Error model

Single error enum per layer, converted at boundaries; no `anyhow` in library crates,
no `unwrap`/`expect` outside tests (lint-enforced).

```text
Error
 ├─ Device    { NotFound, Busy, Permission, Io(io::ErrorKind), Timeout, Detached }
 ├─ Probe     { NoSignature, Ambiguous(Vec<FsId>), UnsupportedVersion, Dirty }
 ├─ Open      { ReadOnly, Corrupt { region }, UnsupportedFeature }
 ├─ Io        { ShortWrite, ReadOnlyVolume, QuotaExceeded, NameTooLong }
 ├─ Format    { IdentityChanged, TooSmall, InUse, VerifyFailed, Cancelled }
 ├─ Integrity { JournalFull, ReplayFailed { offset }, InvalidRecord }
 ├─ Policy    { Denied(reason), ConsentRequired }
 └─ Internal  { Invariant(&'static str) }
```

- Errors carry a stable `code` string for IPC/UI mapping: see [api-contracts.md](api-contracts.md).
- `Internal::Invariant` is a bug: it logs at `error` and is reported as a diagnostic bundle.
- Panics are caught at the FFI boundary and converted to `Error::Internal`; no panic crosses
  the C ABI.

## 6. Write-ordering contract (data integrity)

For every namespace mutation:

1. Build the new metadata image in memory.
2. Write the **intent record** to the journal area (or filesystem's native journal via driver).
3. Barrier (flush) — the intent must be durable before its target sectors change.
4. Write data blocks (data-before-metadata for file growth).
5. Write metadata blocks.
6. Barrier.
7. Mark journal record committed.
8. Return success to the caller.

Recovery on mount: if a committed record exists with an incomplete metadata write, replay it;
if uncommitted, discard. A driver that cannot provide this must advertise
`CapabilitySet::crash_safe = false` and be forced read-only in production builds.

Fault-injection tests (`tests/fuzz`, `unimount-testkit` `FaultDevice`) drop writes at every
step boundary and assert the mounted volume re-opens cleanly.

## 7. FFI boundary

- `unimount-ffi` exposes a flat, versioned C ABI plus a UniFFI-generated Swift facade.
- Handles are opaque `u64` IDs mapped to `Arc<Session>` in a registry; no raw pointers escape.
- Every exported function takes an explicit `AbiVersion` and returns `FfiResult<T>` with
  `code`, `message`, `detail_json`.
- Strings cross as UTF-8 `(ptr, len)`; buffers are caller-owned. Free functions exist for all
  allocations. Contract: [api-contracts.md](api-contracts.md).

## 8. Host adapters

| Host | Adapter responsibility | Design |
| --- | --- | --- |
| macOS 15.6+ | FSKit extension maps `FSVolume` ops → `MountedFs`; helper owns device claim, XPC | [macos-platform.md](macos-platform.md) |
| macOS 12–15.5 (older Intel) | FUSE-T session inside the helper, same core and IPC | [macos-platform.md](macos-platform.md) |

The adapter contains only translation, lifecycle, and authorisation. Any logic that decides
"what to do with a filesystem" belongs in `unimount-core`. macOS is the only host.

## 9. Observability

- `tracing` spans keyed by `session_id`, `device_identity`, `driver_id`.
- Structured logs only; no raw disk content, no filenames above `debug`.
- Metrics: mount duration, op latency histogram, journal depth, bytes read/written, errors by code.
- Diagnostics bundle: versions, host build, driver list, last 5000 log lines, no user data.

## 10. Test seams (TDD contract)

Every module must be testable without a real disk:

| Seam | Provided by |
| --- | --- |
| In-memory block device | `unimount-testkit::MemDevice` |
| Fault-injecting device | `unimount-testkit::FaultDevice` |
| Synthetic disk images | `tests/golden-images` + `tools/fixtures` |
| Clock and ID generation | `unimount-types::Clock`, `IdSource` traits |
| Progress and cancellation | `JobHandle` with injectable cancellation token |
| Host adapter fakes | `apps/macos/*/Tests` fakes for the XPC transport |

See [quality.md](quality.md) for the red-green-refactor loop
and coverage gates.
