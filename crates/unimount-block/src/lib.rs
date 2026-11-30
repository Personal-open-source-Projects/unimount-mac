//! Raw block access. The only layer allowed near OS device I/O, and the only crate
//! with `unsafe` (one ioctl, see `device_capacity`).

use std::fs::{File, OpenOptions};
use std::os::unix::fs::{FileExt, FileTypeExt};
use std::path::Path;

use unimount_types::{Error, Result};

/// Device geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub sector_size: u32,
    pub capacity: u64,
}

/// Byte-addressable, sector-oriented device.
pub trait BlockDevice: Send + Sync {
    fn geometry(&self) -> Geometry;
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize>;
    fn write_at(&self, offset: u64, buf: &[u8]) -> Result<usize>;
    fn flush(&self) -> Result<()>;
    fn is_writable(&self) -> bool;
}

/// File or raw-device backend. All access is positional (`pread`/`pwrite`), so it is
/// thread-safe without a cursor lock.
pub struct FileDevice {
    file: File,
    geometry: Geometry,
    writable: bool,
    is_device: bool,
}

impl FileDevice {
    /// Open a disk image or device path.
    pub fn open(path: impl AsRef<Path>, writable: bool) -> Result<Self> {
        let path = path.as_ref();
        let file = OpenOptions::new()
            .read(true)
            .write(writable)
            .open(path)
            .map_err(|e| {
                let mode = if writable { "writing" } else { "reading" };
                Error::Io(format!("cannot open {} for {mode}: {e}", path.display()))
            })?;
        let metadata = file.metadata()?;
        let is_device =
            metadata.file_type().is_block_device() || metadata.file_type().is_char_device();
        let capacity = if is_device {
            device_capacity(&file)?
        } else {
            metadata.len()
        };
        if capacity == 0 {
            return Err(Error::Io(format!(
                "{} has no readable size",
                path.display()
            )));
        }
        Ok(Self {
            file,
            geometry: Geometry {
                sector_size: 512,
                capacity,
            },
            writable,
            is_device,
        })
    }

    fn check(&self, offset: u64, len: usize) -> Result<()> {
        let end = offset
            .checked_add(len as u64)
            .ok_or_else(|| Error::InvalidInput("offset overflow".to_string()))?;
        if end > self.geometry.capacity {
            return Err(Error::InvalidInput(format!(
                "range {offset}..{end} outside device ({} bytes)",
                self.geometry.capacity
            )));
        }
        Ok(())
    }
}

/// Size of a disk device node; `stat` reports 0 for these on macOS.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn device_capacity(file: &File) -> Result<u64> {
    use std::os::fd::AsRawFd;
    // <sys/disk.h>: _IOR('d', 24, uint32_t) and _IOR('d', 25, uint64_t).
    const DKIOCGETBLOCKSIZE: libc::c_ulong = 0x4004_6418;
    const DKIOCGETBLOCKCOUNT: libc::c_ulong = 0x4008_6419;
    let fd = file.as_raw_fd();
    let mut block_size: u32 = 0;
    let mut block_count: u64 = 0;
    // SAFETY: `fd` is an open descriptor owned by `file` for the whole call, and each
    // ioctl writes exactly one value of the pointee's documented type.
    let ok = unsafe {
        libc::ioctl(fd, DKIOCGETBLOCKSIZE, &mut block_size as *mut u32) == 0
            && libc::ioctl(fd, DKIOCGETBLOCKCOUNT, &mut block_count as *mut u64) == 0
    };
    if !ok {
        return Err(std::io::Error::last_os_error().into());
    }
    block_count
        .checked_mul(u64::from(block_size))
        .ok_or_else(|| Error::Io("device size overflows".to_string()))
}

/// Flush a disk device node: `F_FULLFSYNC` (what `sync_all` uses) is refused on
/// device nodes, so flush the buffer cache, then ask the drive to empty its cache.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn device_sync(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    // <sys/disk.h>: _IO('d', 22).
    const DKIOCSYNCHRONIZE: libc::c_ulong = 0x2000_6416;
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is open for the duration of both calls; neither takes a pointer.
    let ok = unsafe { libc::fsync(fd) == 0 && libc::ioctl(fd, DKIOCSYNCHRONIZE) == 0 };
    if !ok {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn device_sync(file: &File) -> Result<()> {
    file.sync_all()?;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn device_capacity(_file: &File) -> Result<u64> {
    Err(Error::Unsupported(
        "raw devices are only supported on macOS".to_string(),
    ))
}

impl BlockDevice for FileDevice {
    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        self.check(offset, buf.len())?;
        self.file.read_exact_at(buf, offset)?;
        Ok(buf.len())
    }

    fn write_at(&self, offset: u64, buf: &[u8]) -> Result<usize> {
        if !self.writable {
            return Err(Error::ReadOnly);
        }
        self.check(offset, buf.len())?;
        self.file.write_all_at(buf, offset)?;
        Ok(buf.len())
    }

    fn flush(&self) -> Result<()> {
        if !self.writable {
            return Ok(()); // nothing to flush, and devices refuse sync ioctls on read-only fds
        }
        if self.is_device {
            return device_sync(&self.file);
        }
        self.file.sync_all()?;
        Ok(())
    }

    fn is_writable(&self) -> bool {
        self.writable
    }
}
