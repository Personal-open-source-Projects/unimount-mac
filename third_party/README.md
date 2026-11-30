# Third-Party Components

Inventory, licence notes, and patches for code we do not own.

| Component | Use | Licence | Notes |
| --- | --- | --- | --- |
| Rust crates | see `Cargo.lock` + SBOM | mostly MIT/Apache-2.0 | Policy in `docs/security.md` |
| FUSE-T | Tier 2 macOS volume provider | as published by upstream | Runtime optional dependency; pinned + hash-verified; never bundled without licence review |
| Apple frameworks | FSKit, DiskArbitration, ServiceManagement | system | No redistribution |
| Test oracles (`ntfs-3g`, `e2fsprogs`, `dosfstools`, `exfatprogs`, `btrfs-progs`) | Tests only | GPL-family | **Never linked or shipped**; used in isolated test containers |

```
third_party/
├── licenses/    copied licence texts for anything vendored or bundled
├── patches/     minimal patches applied to vendored sources, with an upstream link
└── vendor/      cargo vendor snapshot for release builds (generated, not hand-edited)
```

Rules: no GPL code in shipped binaries; an oracle tool may only be invoked from test code paths;
every bundled component appears in the SBOM.
