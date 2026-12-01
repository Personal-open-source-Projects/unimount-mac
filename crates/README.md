# Rust Workspace

One crate per bounded module; one crate per filesystem driver.

```text
crates/<name>/
├── src/       implementation
└── tests/     crate-local tests
```

| State | Crates |
| --- | --- |
| Implemented | `unimount-types`, `unimount-block`, `unimount-fs`, `unimount-fs-fat`, `unimount-fs-ntfs`, `unimount-fs-ext`, `unimount-core`, `unimount-nfs`, `unimount-cli`, `unimount-testkit` |
| Placeholder (directory only, no manifest) | `unimount-partition`, `unimount-format`, `unimount-security`, `unimount-ipc`, `unimount-ffi`, `unimount-integrity`, `unimount-telemetry`, `unimount-fs-exfat`, `unimount-fs-btrfs` |

## Workspace rules

- Edition 2021, MSRV 1.83 declared in the root `Cargo.toml`; `Cargo.lock` is committed. There is
  no `rust-toolchain.toml` — the MSRV is the contract.
- Lints: the workspace sets `unsafe_code = "forbid"` and denies clippy `unwrap_used` /
  `expect_used`. `unimount-block` lowers `unsafe` to `deny` for a single documented ioctl.
- The vendored `rust-fs-ext4` engine lives in `vendor/` and is excluded from the workspace; it is
  built as a path dependency and tested on its own.
- Production crates must not depend on `unimount-testkit` (dev-dependencies only).
- The dependency graph stays acyclic; no crate depends on a concrete host framework.
- New behaviour lands with tests that run without root and without a real disk
  (`docs/quality.md`).

## Catalog

### `unimount-types` — implemented

Vocabulary shared by everything: `FsId`, `Error` with stable `code()` strings, `ProbeReport`,
`CapabilitySet`, `MountOptions` (read-only by default), `FormatOptions`, `FormatReport`,
`DirEntry`, `Metadata`, `FsStats`. No I/O, no host types, no paths in public fields.

### `unimount-block` — implemented · **only crate with `unsafe`**

`BlockDevice` (`geometry`, `read_at`, `write_at`, `flush`, `is_writable`) and `FileDevice`, which
opens an image file or a `/dev/rdiskN` node and uses positional `pread`/`pwrite`, so it is
thread-safe without a cursor lock. Sector size and capacity for device nodes come from
`DKIOCGETBLOCKSIZE` / `DKIOCGETBLOCKCOUNT` ioctls, and flushing also issues `DKIOCSYNCHRONIZE` —
the crate's only `unsafe` blocks, each with a `// SAFETY:` justification. Discard and exclusive
claim handling are not implemented yet.

### `unimount-fs` — implemented

Driver contract: `FilesystemDriver` (`id`, `capabilities`, `probe`, `mount`, `format`),
`MountedFs` (list, metadata, read, statfs, sync, unmount, plus write operations whose defaults
return `Unsupported`), and `split_path`, which rejects traversal and illegal names.

### `unimount-fs-fat` — implemented (read-write)

FAT12/16/32: BPB/geometry parsing, FAT chains with loop bounds, 8.3 + VFAT long names, file
create/read/write/delete, and FAT32 format with read-back verification. Directory creation, rename
and truncate fall back to the trait's `Unsupported` errors.

### `unimount-fs-ntfs` — implemented (read-write)

Adapter over `rust-fs-ntfs` (MIT/Apache-2.0): boot-sector parsing for probing, an adapter from
`BlockDevice` to the engine's `BlockIo`, journal replay and a dirty-volume refusal before
read-write mounting, and full file operations including directory create/remove, rename and
truncate. Formatting returns `Unsupported`.

### `unimount-fs-ext` — implemented (read-write)

Adapter over the vendored `rust-fs-ext4` (MIT): superblock probe, `BlockDevice` bridge, `MountedFs`
operations, new files inheriting their parent directory's owner. The engine owns extents, htree
directories, `metadata_csum` and JBD2 replay. Formatting returns `Unsupported`.

### `unimount-core` — implemented

`Backend` driver registry (FAT → NTFS → ext probe priority), mount and format entry points, and the
`Session` that owns a mounted volume. Formatting refuses to overwrite an existing filesystem unless
`force` is set.

### `unimount-nfs` — implemented

NFSv3 loopback server (`nfsserve`) that publishes a mounted volume, used by `unimount serve` so the
volume appears in Finder.

### `unimount-cli` — implemented

The `unimount` binary: `probe`, `info`, `ls`, `cat`, `put`, `rm`, `format` and `serve`. Writes open
the device read-write; `format` requires `--yes`. Exit status is non-zero on any error, and errors
print their stable code.

### `unimount-testkit` — implemented · dev-dependency only

`MemDevice` — an in-memory `BlockDevice` built from a size or a byte image, with a `snapshot()` for
assertions. Fault-injection devices are not implemented yet.

### Placeholders

These directories exist to fix the contract; they have no `Cargo.toml` and no code yet:
`unimount-partition` (MBR/GPT parsing), `unimount-format` (preflight → plan token → verify),
`unimount-security` (policy, consent, audit), `unimount-ipc` (envelope and codec),
`unimount-ffi` (flat C ABI / UniFFI facade), `unimount-integrity` (journal and barriers),
`unimount-telemetry` (tracing, metrics, redacted diagnostics), `unimount-fs-exfat` and
`unimount-fs-btrfs` (drivers). The intended contract for each is in `docs/lld.md` and
`docs/filesystems.md`.
