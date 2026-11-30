# Glossary

| Term | Meaning |
| --- | --- |
| **Block device** | Raw sector-addressable device, e.g. `/dev/rdisk4s2` on macOS. |
| **BlockDevice trait** | The only abstraction drivers use for I/O; `unimount-block` implements it. |
| **CapabilitySet** | Data describing what a driver can actually do; drives UI badges and policy. |
| **Driver** | A crate implementing `FilesystemDriver` for one filesystem. |
| **FSKit** | Apple's user-space filesystem framework (macOS 15.4+; we require 15.6). |
| **FUSE-T** | Kext-free user-space filesystem shim for macOS; our Tier 2 fallback provider. |
| **Helper** | The small privileged macOS component (launchd daemon registered via SMAppService). |
| **HLD / LLD** | High-level / low-level design documents in `docs/`. |
| **Identity** | `DeviceIdentity { serial, size_bytes, signature_hash }` — never a device path. |
| **IPC** | App ↔ helper protocol (`docs/api-contracts.md`). |
| **Journal** | `unimount-integrity` write-ahead record store enabling crash recovery. |
| **Oracle** | Established tool (ntfs-3g, e2fsck…) used in tests to verify our output. |
| **Plan token** | Single-use, short-lived token authorising one format of one identity. |
| **Provider** | Volume-provider backend: the FSKit extension (Tier 1) or FUSE-T session (Tier 2). |
| **Session** | One open device + driver instance, with its own state machine. |
| **TDD** | Test-driven development: failing test first (see `docs/quality.md`). |
| **Tier 1/2/3** | macOS support tiers by OS version and hardware (`docs/macos-platform.md`). |
| **Universal2** | `arm64` + `x86_64` in one binary; required for every macOS artifact. |
