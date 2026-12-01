# Third-Party Components

Inventory, licence notes, and patches for code we do not own.

| Component | Use | Licence | Notes |
| --- | --- | --- | --- |
| `rust-fs-ntfs` | NTFS engine | MIT/Apache-2.0 | Crate dependency, not vendored |
| `rust-fs-ext4` | ext2/3/4 engine | MIT | Vendored in `vendor/rust-fs-ext4`, excluded from the workspace; provenance in its `PROVENANCE.md` |
| `nfsserve`, `tokio`, `libc` and other crates | NFS loopback server, CLI, syscalls | mostly MIT/Apache-2.0 | See `Cargo.lock` |
| Apple frameworks | FSKit, DiskArbitration, AppKit | system | No redistribution |
| FUSE-T | Tier 2 macOS volume provider (planned) | as published by upstream | Not integrated yet; would be pinned and hash-verified, never bundled without licence review |
| Test oracles (`ntfs-3g`, `e2fsprogs`, `dosfstools`, `exfatprogs`, `btrfs-progs`) | Planned compatibility tests only | GPL-family | **Never linked or shipped** |

```
third_party/
├── licenses/    copied licence texts for anything vendored or bundled   (empty)
├── patches/     minimal patches applied to vendored sources             (empty)
└── vendor/      cargo vendor snapshot for release builds                (empty)
```

All three directories currently hold only `.gitkeep`. The one vendored component today lives in the
top-level `vendor/rust-fs-ext4` directory, with its own licence and provenance files.

Rules: no GPL code in shipped binaries; an oracle tool may only be invoked from test code paths;
every bundled component appears in the SBOM.
