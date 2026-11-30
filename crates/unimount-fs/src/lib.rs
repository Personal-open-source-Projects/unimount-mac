//! Filesystem driver contract and path rules.

use std::sync::Arc;

use unimount_block::BlockDevice;
use unimount_types::{
    CapabilitySet, DirEntry, Error, FormatOptions, FormatReport, FsId, FsStats, Metadata,
    MountOptions, ProbeReport, Result,
};

/// One mounted filesystem instance. Implementations must be safe to call from
/// several VFS threads and must not hold locks across device I/O.
pub trait MountedFs: Send + Sync {
    fn label(&self) -> Option<&str>;
    fn list(&self, path: &str) -> Result<Vec<DirEntry>>;
    fn metadata(&self, path: &str) -> Result<Metadata>;
    fn read_file(&self, path: &str, offset: u64, buf: &mut [u8]) -> Result<usize>;
    fn statfs(&self) -> Result<FsStats>;
    fn sync(&self) -> Result<()>;
    fn unmount(&self) -> Result<()>;

    fn write_file(&self, _path: &str, _offset: u64, _buf: &[u8]) -> Result<usize> {
        Err(Error::Unsupported(
            "this volume is mounted read-only".to_string(),
        ))
    }
    fn create_file(&self, _path: &str) -> Result<()> {
        Err(Error::Unsupported(
            "this volume is mounted read-only".to_string(),
        ))
    }
    fn remove_file(&self, _path: &str) -> Result<()> {
        Err(Error::Unsupported(
            "this volume is mounted read-only".to_string(),
        ))
    }
    fn create_dir(&self, _path: &str) -> Result<()> {
        Err(Error::Unsupported(
            "directory creation is not supported on this volume".to_string(),
        ))
    }
    /// Removes an empty directory.
    fn remove_dir(&self, _path: &str) -> Result<()> {
        Err(Error::Unsupported(
            "directory removal is not supported on this volume".to_string(),
        ))
    }
    /// POSIX `rename(2)`: an existing destination file is replaced.
    fn rename(&self, _from: &str, _to: &str) -> Result<()> {
        Err(Error::Unsupported(
            "rename is not supported on this volume".to_string(),
        ))
    }
    /// Truncates or zero-extends a file to `len` bytes.
    fn set_len(&self, _path: &str, _len: u64) -> Result<()> {
        Err(Error::Unsupported(
            "resizing files is not supported on this volume".to_string(),
        ))
    }
}

/// Filesystem driver.
pub trait FilesystemDriver: Send + Sync {
    fn id(&self) -> FsId;
    fn capabilities(&self) -> CapabilitySet;
    fn probe(&self, device: &dyn BlockDevice) -> Result<ProbeReport>;
    fn mount(
        &self,
        device: Arc<dyn BlockDevice>,
        options: &MountOptions,
    ) -> Result<Box<dyn MountedFs>>;
    fn format(&self, device: &dyn BlockDevice, options: &FormatOptions) -> Result<FormatReport>;
}

/// Split a portable volume path into components. Rejects traversal and empty names.
pub fn split_path(path: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(Error::InvalidInput(
                "path traversal is not allowed".to_string(),
            ));
        }
        if part.contains('\\') || part.contains('\0') {
            return Err(Error::InvalidInput("illegal character in path".to_string()));
        }
        out.push(part.to_string());
    }
    Ok(out)
}

/// Case-insensitive comparison used by FAT.
pub fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}
