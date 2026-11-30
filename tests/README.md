# Cross-Cutting Test Suites

Crate-local unit tests live next to their code. This folder holds suites that span crates or
require real images, privileges, or time.

| Folder | Purpose | Runs on |
| --- | --- | --- |
| `integration/` | Core + drivers + formatter together, always on `MemDevice`; FFI contract tests | Every PR |
| `compatibility/` | Golden images vs real tools (`ntfs-3g`, `e2fsck`, `fsck.exfat`, `btrfs-progs`) | Nightly, release |
| `e2e/` | Through a real host adapter: FSKit mount, FUSE-T mount, format → read on Windows/Linux VMs | Nightly, release |
| `fuzz/` | `cargo fuzz` targets for parsers and the IPC decoder | PR smoke, 24 h on release |
| `soak/` | Long write sessions, random detach, repeated mount/unmount | Nightly |
| `perf/` | Budgets from `docs/quality.md` + baselines | Nightly, release |
| `golden-images/` | Compressed fixtures + manifests (see `tools/fixtures`) | Input to above |

## Rules

- Every test is deterministic: injected clock, fixed seeds, no network, no dependency on ambient
  filesystem state.
- Integration tests must run without root and without a real disk.
- Anything requiring a real device requires `UNIMOUNT_ALLOW_REAL_DEVICE=1` and prints the device
  identity before acting.
- A failing test must reproduce from the committed artifact: image + fault step + seed.
