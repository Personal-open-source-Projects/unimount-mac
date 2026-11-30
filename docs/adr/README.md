# Architecture Decision Records

Format: one file per decision, numbered, immutable once accepted (superseding decisions get a
new number). Template:

```
# NNNN — Title
Status: proposed | accepted | superseded by NNNN
Context · Decision · Consequences · Alternatives considered
```

| ID | Decision | Status |
| --- | --- | --- |
| [0001](0001-monorepo-layout.md) | Single monorepo with Rust workspace + host-native app targets | accepted |
| [0002](0002-rust-core-swift-ui.md) | Rust domain core, host-native UI over a versioned FFI | accepted |
| [0003](0003-fskit-over-kext.md) | FSKit user-space extension instead of a kernel extension or micro-VM | accepted |
| [0004](0004-privileged-helper.md) | Small privileged helper behind a narrow, typed XPC surface | accepted |
| [0005](0005-driver-trait-boundary.md) | One crate per filesystem behind a single driver trait | accepted |
| [0006](0006-unsafe-confinement.md) | `unsafe` confined to `unimount-block`; drivers use safe I/O traits | accepted |
| [0007](0007-universal-macos-support.md) | Universal2 binaries; FSKit on macOS 15.6+, kext-free FUSE-T fallback for older Intel | accepted |

Add a new ADR (next free number) rather than editing an accepted one.
