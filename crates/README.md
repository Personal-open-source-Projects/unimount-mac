# Rust Workspace

One crate per bounded module; one crate per filesystem driver. Manifests are added in Phase 1 —
this file is the specification each crate must satisfy.

```text
crates/<name>/
├── src/       implementation (empty until Phase 1)
└── tests/     crate-local tests, written before the implementation
```

## Workspace rules

- Edition 2024, MSRV pinned in `rust-toolchain.toml`; `Cargo.lock` committed.
- Workspace lints: `unsafe_code = deny` (except `unimount-block`), `unwrap_used`/`expect_used`
  deny outside tests, `missing_docs = warn` on public items.
- The dependency graph in `docs/lld.md` §1 is acyclic and CI-enforced. No crate depends on a
  concrete driver, host framework, or `unimount-testkit` outside dev-dependencies.
- Public API is documented and semver-checked (`cargo public-api` diff from Phase 2).
- Tests are written before implementation (`docs/quality.md`).

## Catalog

### `unimount-types` — P1 · no internal deps · no I/O

Vocabulary of the system: `DeviceIdentity {serial, size, signature_hash}`, `FsId`, `ProbeReport`,
`CapabilitySet`, `MountOptions`/`FormatOptions` (`#[non_exhaustive]`, builders), the `Error` enum
with exhaustive `code()` mapping, and injectable `Clock`/`IdSource` traits. No host types, no paths
in public fields.

### `unimount-block` — P1 · **only crate with `unsafe`**

`BlockDevice` trait (`geometry`, `read_at`, `write_at`, `flush`, `discard`), macOS backend on
`/dev/rdisk*` with exclusive claim and aligned bounce buffers, range/alignment validation,
short-I/O normalisation, and explicit "durable after flush" semantics. Every `unsafe` block carries
a `// SAFETY:` justification; the trait is safe and leaks no pointer.

### `unimount-partition` — P1

MBR (4 primaries + bounded EBR chain) and GPT (primary + backup header, CRC checks), signature
hints, whole-device (superfloppy) detection, and `DeviceIdentity` computation (serial + size + hash
of first/last 64 KiB). Never writes partition tables; never replaces driver `probe()`.

### `unimount-fs` — P1

The driver contract: `FilesystemDriver` (`id`, `probe`, `capabilities`, `mount`, `format`,
`check`), `MountedFs` (inode ops), `DriverRegistry` with deterministic priority and per-driver
feature flags, plus bounded-parsing helpers. Format-neutral only.

### `unimount-fs-ntfs` — P1/P2

Boot sector and MFT with fixups, attributes, index B-trees, `$Bitmap`, LFS records, ADS, format.
Ships read-write only after fault injection, `ntfs-3g` differential, and `chkdsk`-clean results at
1,000 crash points. Spec: `docs/filesystems.md` §NTFS.

### `unimount-fs-fat` — P1/P2

BPB/geometry, FAT chains with loop bounds, 8.3 + VFAT names, both FAT copies, FSInfo, format for
all three variants. Read-only with `probe.dirty` when copies disagree.

### `unimount-fs-exfat` — P1/P2

Boot regions + checksums, bitmap windows, up-case table, entry sets, `ValidDataLength`, format.
Detects torn entry sets on remount.

### `unimount-fs-ext` — P1/P2

Superblock/group descriptors with `metadata_csum`, extents, htree, block/inode allocation, `jbd2`
transactions, orphan list, `mmp`, format with a documented default feature set. Unknown `INCOMPAT`
→ refuse; replay failure → fatal, read-only.

### `unimount-fs-btrfs` — P3, read-only

Superblock mirrors, chunk mapping, FS tree traversal, subvolume resolution, decompression, data
checksum verification. Refuses multi-device/RAID. Checksum mismatch returns EIO, never data.

### `unimount-integrity` — P2

Journal staging/commit, barrier helpers, replay, checkpointing/compaction, record checksums.
Invariants: no metadata write before its durable intent; replay is idempotent; a failed barrier is
fatal for the session; a full journal blocks writes, not reads.

### `unimount-mount` — P1

Turns a verified device + driver into a live session: mount-time policy (sticky read-only
fallback), drain/quiesce with bounded timeout, graceful/force/detached unmount, bounded readahead.
Never holds a lock across device I/O.

### `unimount-format` — P2

Preflight → plan token → execute → verify. Identity re-check before the first write, single-use
token, one destructive job per device, cancellation only before metadata writes, verification
read-back, audit event per step.

### `unimount-security` — P2

Policy matrix over `CallerIdentity` + typed request, consent tokens, device eligibility (never the
system disk), audit events, redaction. Transport auth stays in the host adapter.

### `unimount-core` — P1

Session state machine (`Detected → Ready → Preparing → Mounted → Draining`), discovery, job manager
with cancellation, error-code mapping, event bus. No format knowledge, no host types, never blocks
on user interaction.

### `unimount-ipc` — P2

Envelope + command structs, length-prefixed codec (1 MiB cap), strict validation, golden fixtures.
No transport, no file contents, no device paths.

### `unimount-ffi` — P1

Flat C ABI + UniFFI Swift facade: ABI handshake, `u64` handle registry, `catch_unwind` on every
export, caller-owned buffers, event polling. Thin and auditable — no business logic.

### `unimount-telemetry` — P2

`tracing` setup, metrics (mount duration, op latency, journal depth, error codes), redacted
diagnostics bundle (≤ 10 MiB), audit log writer. No network, no names above `debug`.

### `unimount-cli` — P2

`unimount list|probe|mount|unmount|format|check|status|diagnostics|version`, `--json` output with
stable codes, exit codes per error class, `format` requires `--yes` plus a plan token. Never runs
as root; always routes through the helper.

### `unimount-testkit` — P1, dev-dependency only

`MemDevice`, `FaultDevice` (fail/tear/reorder/detach + write journal), `GoldenImage`,
`DriverConformance`, `ClockStub`, `CancellationStub`. Production crates must not depend on it.
