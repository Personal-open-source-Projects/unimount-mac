# Quality: TDD, Testing, Performance

**Owner:** Engineering · **Last reviewed:** 2026-11-10

## 1. TDD workflow

Every change is test-first. This is how the skeleton gets filled in, not a preference.

```text
1 Red      write the smallest failing test that states the behavior
2 Green    minimum implementation that passes; no speculative abstraction
3 Refactor structure improves, tests stay green, behavior unchanged
4 Verify   focused test → crate suite → lint/deny
5 Commit   test + implementation together; message states the behavior
```

Never commit a red test to `main`. A bug fix starts with a failing regression test.

**Naming:** `test_<behavior>_<condition>_<expected>`, e.g.
`test_probe_ntfs_with_truncated_boot_sector_returns_no_signature`. Test names are the spec.

**Required tests by change type**

| Change | Minimum |
| --- | --- |
| New driver operation | unit + cross-crate integration + one compatibility case |
| New IPC command | contract test (allowed + denied) + fuzz seed |
| Parser change | regression test with the offending image + corpus update |
| Write-path change | fault injection at each write step |
| Format change | format → verify → mount round-trip + read-back on Windows/Linux |
| UI behavior | Swift view-model test (no pixel tests) |
| Performance change | before/after measurement in the PR |

**Test doubles** (`unimount-testkit`, dev-dependency only): `MemDevice` (in-memory device),
`FaultDevice` (fail/tear/reorder/detach at a step, with a write journal), `GoldenImage`,
`ClockStub`, `CancellationStub`, `DriverConformance`. Production code takes these through traits
(`BlockDevice`, `Clock`, `IdSource`) — never `#[cfg(test)]` branches.

**Coverage and gates**

| Gate | Threshold |
| --- | --- |
| Line coverage, `unimount-core` | ≥ 80% |
| Branch coverage, format pipeline | 100% of decision points |
| Branch coverage, drivers | ≥ 85% |
| `cargo clippy -- -D warnings`, `cargo fmt --check`, `cargo deny check` | clean |
| Fuzz smoke (60 s/target) per PR | no crash; 24 h cumulative on release |
| Fault-injection matrix | every write step covered |

Coverage via `cargo llvm-cov`; fails on regression. Any `#[ignore]`d test needs an issue and an
expiry date. Reviewers read tests first.

## 2. Testing pyramid and suites

```text
        e2e / host provider   (few, slow: FSKit/FUSE-T on runners and VMs)
      compatibility + faults  (real images, differential oracles)
    cross-crate integration   (many, MemDevice, no privileges)
  unit + property + fuzz      (very many, seconds, no I/O)
```

| Location | Contents | Runs |
| --- | --- | --- |
| `crates/*/src` + `crates/*/tests` | unit and crate-local tests | every PR |
| `tests/integration` | core + drivers + formatter, FFI contract | every PR |
| `tests/compatibility` | golden images vs `ntfs-3g`, `e2fsck`, `fsck.exfat`, `btrfs-progs` | nightly/release |
| `tests/e2e` | real provider mounts; format read back on Windows/Linux VMs | nightly/release |
| `tests/fuzz` | `cargo fuzz` targets | PR smoke, 24 h release |
| `tests/soak` | long writes, random detach, repeated mount/unmount | nightly |
| `tests/perf` | budgets + baselines | nightly/release |

Rules: deterministic (injected clock, fixed seeds), no network, no dependency on ambient state.
Integration tests run without root or a real disk. Real-device tests require
`UNIMOUNT_ALLOW_REAL_DEVICE=1` and print the device identity first. A failure must reproduce from
the committed artifact: image + fault step + seed.

**Fixtures:** small (8–64 MiB) images created by real tools (`mkntfs`, `mkfs.ext4`, `mkfs.exfat`,
`mkfs.vfat`, `mkfs.btrfs`) plus Windows/macOS-created variants, with a generator script, `sha256`,
and a `tree.json` manifest. Compressed in `tests/golden-images/`, restored by
`tools/scripts/fetch-fixtures.sh`. All content synthetic — never user data.

**Property + differential:** `proptest` for codecs (any valid name encodes/decodes identically,
emitted metadata re-parses); oracles cross-check our writes and their output is asserted, not logged.

**Fault injection:** every step in `lld.md` §6 × {fail, tear, reorder, detach}. Each run ends in a
clean mount, a successful replay, or a documented read-only degradation — never silent corruption.
Release blocker.

**Fuzz targets:** `fuzz_ntfs_mft`, `fuzz_ext_superblock`, `fuzz_fat_bpb`, `fuzz_exfat_dir`,
`fuzz_btrfs_node`, `fuzz_partition_table`, `fuzz_ipc_frame`.

**Host (macOS):** Swift unit tests over a fake core client; FSKit mount on a 15.6+ runner (arm64
and native Intel); Tier 2 FUSE-T mount on 13/14; universal2 `lipo` gate.

**CI tiers:** PR fast (< 10 min: fmt, clippy, unit, integration, fuzz smoke, deny, docs links);
PR macOS matrix (both arch builds + arch gate); nightly (compatibility, full fault matrix, 10 min
fuzz/target, perf); release (24 h fuzz, soak, packaging, notarisation dry run, SBOM).

## 3. Performance budgets

Reference: USB 3.2 SSD, 1 TB NTFS/ext4 images; measured on an M-series Mac **and** the slowest
supported Intel machine. A budget is a release gate; regressions need justification.

| Path | Budget |
| --- | --- |
| Sequential read (1 MiB) | ≥ 85% of raw device |
| Sequential write | ≥ 70% of raw device |
| Random 4 KiB read (QD16) | ≥ 60% of raw device |
| Metadata ops (create+write+close, 1 KiB) | ≥ 2,000 ops/s |

| Operation | p95 |
| --- | --- |
| `probe()` per partition | ≤ 300 ms |
| `lookup` cold / warm | ≤ 10 ms / ≤ 2 ms |
| `readdir` 1k entries | ≤ 30 ms |
| Mount → first listing (1 TB) | ≤ 1.5 s |
| Format 64 GiB (quick) | ≤ 30 s |

| Resource | Budget |
| --- | --- |
| Resident memory, idle mount | ≤ 60 MB (≤ 16 MB caches) |
| Resident memory, format job | ≤ 120 MB |
| FDs per session / threads per mount | ≤ 32 / ≤ 8 |
| Idle CPU | < 1% of one core |
| App launch → device list | ≤ 800 ms |

Measurement rules: `criterion` benches, baselines committed as JSON in `tests/perf/baselines/`,
always report commit, host, arch, OS, provider, device. Compare on the same machine class. No
optimisation without before/after numbers. Perf suites run nightly and on release branches.
