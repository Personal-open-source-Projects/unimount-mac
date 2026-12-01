# Cross-Cutting Test Suites

Crate-local unit tests live next to their code and are what runs today:
`cargo test --workspace` (52 tests, no root, no real disk). The macOS app's checks live in
`apps/macos/UniMountApp/Tests` and run through `tools/scripts/test-macos-app.sh`.

This folder is reserved for suites that span crates or need real images, privileges or time. Every
directory here currently holds only a `.gitkeep` — the suites below are planned, not implemented.

| Folder | Planned purpose | Status |
| --- | --- | --- |
| `integration/` | Core + drivers together on `MemDevice`; FFI and IPC contract tests | empty |
| `compatibility/` | Golden images vs real tools (`ntfs-3g`, `e2fsck`, `fsck.exfat`, `btrfs-progs`) | empty |
| `e2e/` | Through a real host adapter: FSKit mount, NFS loopback mount, format → read on Windows/Linux VMs | empty |
| `fuzz/` | `cargo fuzz` targets for parsers and the IPC decoder | empty |
| `soak/` | Long write sessions, random detach, repeated mount/unmount | empty |
| `perf/` | Budgets from `docs/quality.md` and recorded baselines | empty |
| `golden-images/` | Compressed fixtures plus manifests | empty |

## Rules for new suites

- Every test is deterministic: injected clock, fixed seeds, no network, no dependency on ambient
  filesystem state.
- Integration tests must run without root and without a real disk; use
  `unimount_testkit::MemDevice`.
- Anything requiring a real device takes an explicit opt-in (`UNIMOUNT_ALLOW_REAL_DEVICE=1` by
  convention), prints the device identity before acting, and refuses the boot disk.
- A failing test must reproduce from a committed artifact: image + fault step + seed.
- Add the suite to this table and to the gates in `.github/README.md` when it starts running.
