# UniMount NTFS Read/Write Driver Specification

## Goal

Build UniMount so that an NTFS volume mounted from the app is **read/write in Finder** for any user who installs the app. Dragging and dropping a file into the mounted NTFS volume in Finder must create or update that file successfully.

This is **not** achievable by changing mount options alone. macOS’s built-in NTFS driver is read-only. UniMount must provide an OS-level filesystem provider backed by a Rust NTFS read/write implementation.

## Current State

- `apps/macos/UniMountApp` is an AppKit/Objective-C app.
- Volume enumeration, mount, unmount, and eject use DiskArbitration.
- FAT/exFAT volumes mount read/write through macOS.
- NTFS volumes are detected and shown as read-only because macOS mounts them read-only.
- `crates/unimount-fs-ntfs` only probes NTFS boot sectors. It does not mount, read, or write.
- The Rust backend can read/write FAT images, but it is not exposed to Finder.

## Required Outcome

When a user selects an NTFS volume and chooses **Read & Write**:

1. UniMount mounts the volume through its own provider.
2. Finder shows the mount as writable.
3. Creating, modifying, renaming, and deleting files through Finder succeeds.
4. Unmounting drains and flushes data.
5. Re-running `fsck`/NTFS consistency checks reports no corruption.
6. The user is asked for any required permission, but UniMount does not silently change macOS settings.

## Recommended Architecture

Use a **FUSE-based provider** first. It is the smallest practical path to a standalone app with a Rust driver.

### Components

1. **Rust NTFS read/write driver**
   - Replace or extend `crates/unimount-fs-ntfs`.
   - Reuse or adapt `rust-fs-ntfs` if its license and API fit.
   - Implement:
     - boot/MFT parsing
     - directory listing
     - file read
     - file create
     - file write/truncate
     - rename
     - delete
     - metadata/stat
     - flush/sync
   - Add crash-safety and dirty-volume handling.
   - Keep all parsing bounds-checked and path-traversal safe.

2. **FUSE mount provider**
   - Add a Rust binary, e.g. `crates/unimount-fuse` or `crates/unimount-mountd`.
   - Use `fuser` to implement a FUSE filesystem.
   - Accept a block device path or image path plus mount point.
   - Run as a helper process owned by UniMount.
   - Handle signals, unmount, and cleanup.
   - Log mount failures with actionable errors.

3. **macFUSE runtime handling**
   - Detect whether macFUSE is installed.
   - If missing, show an in-app installation/permission flow.
   - Do not install anything silently.
   - Provide a clear fallback: read-only native mount or exFAT.

4. **App integration**
   - Add a mount provider selector:
     - Native macOS (default, read-only for NTFS)
     - UniMount read/write (FUSE)
   - For NTFS + Read & Write:
     - verify macFUSE is available
     - request user confirmation
     - launch the FUSE provider
     - wait for mount readiness
     - open the mount point in Finder
   - Track provider process lifetime.
   - On unmount/eject, terminate the provider and wait for cleanup.
   - Show provider status in the UI.

5. **Security**
   - Validate BSD device names strictly (`disk[0-9]+s[0-9]+`).
   - Never build shell commands from user input.
   - Use argument arrays for any process invocation.
   - Run the provider with least privilege possible.
   - Audit mount/unmount/write operations.
   - Refuse to run under Rosetta if required.

6. **Packaging**
   - Build universal Rust binaries.
   - Bundle the FUSE provider in `Contents/MacOS` or `Contents/Helpers`.
   - Document macFUSE dependency.
   - Ad-hoc sign initially; later add Developer ID signing and notarization.

## Files Likely to Change

- `crates/unimount-fs-ntfs/*`
- New crate: `crates/unimount-fuse/*` or `crates/unimount-mountd/*`
- `crates/unimount-core/*` if shared driver traits change
- `apps/macos/UniMountApp/Sources/UMDiskStore.*`
- `apps/macos/UniMountApp/Sources/UMAppDelegate.*`
- `apps/macos/UniMountApp/Sources/main.m`
- `tools/scripts/build-macos-app.sh`
- `docs/ntfs-readwrite-driver-spec.md`

## Acceptance Criteria

- A clean macOS machine with UniMount and macFUSE installed can mount an NTFS volume.
- The mounted volume appears in Finder.
- Dragging and dropping a file into the volume creates the file.
- Editing and deleting files works.
- Unmount succeeds and flushes data.
- A consistency check after use reports no corruption.
- If macFUSE is missing, the app explains this and offers native read-only mount or installation guidance.
- No OS settings are changed without explicit user confirmation.

## Non-Goals for First Milestone

- FSKit extension
- Apple Developer signing/notarization
- NTFS compression or advanced features
- Network/remote volumes

## Suggested Milestones

1. Implement NTFS read/write on image files in Rust.
2. Add FUSE provider and mount/unmount lifecycle.
3. Integrate provider detection and launch into the macOS app.
4. Add E2E tests using a real NTFS image and Finder-level file creation.
5. Package and document the macFUSE dependency.