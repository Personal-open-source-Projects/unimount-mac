//! ext2/ext3/ext4 read/write driver.
//!
//! Adapter over `rust-fs-ext4` (MIT), which owns the on-disk format: extents and
//! indirect blocks, htree directories, `metadata_csum`, and JBD2 journaling with
//! replay on mount. This module only:
//!
//! - probes the superblock magic,
//! - bridges `unimount_block::BlockDevice` to the engine's device trait,
//! - maps `MountedFs` operations onto the engine and its errors onto ours,
//! - gives new files and folders the owner of their parent folder, so a drive
//!   shared with Linux stays writable by its Linux user.

use std::sync::{Arc, Mutex};

use rust_fs_ext4::block_io::BlockDevice as ExtBlockDevice;
use rust_fs_ext4::Filesystem;
use unimount_block::BlockDevice;
use unimount_fs::{split_path, FilesystemDriver, MountedFs};
use unimount_types::{
    CapabilitySet, DirEntry, Error, FormatOptions, FormatReport, FsId, FsStats, Metadata,
    MountOptions, ProbeReport, Result,
};

/// Superblock lives at byte 1024; `s_magic` is at offset 0x38 within it.
const MAGIC_OFFSET: u64 = 1024 + 0x38;
const EXT_MAGIC: u16 = 0xEF53;

#[derive(Debug, Default)]
pub struct ExtDriver;

impl ExtDriver {
    pub fn new() -> Self {
        Self
    }
}

impl FilesystemDriver for ExtDriver {
    fn id(&self) -> FsId {
        FsId::Ext
    }

    fn capabilities(&self) -> CapabilitySet {
        CapabilitySet {
            read: true,
            write: true,
            format: false,
            crash_safe: true,
            max_name_bytes: 255,
        }
    }

    fn probe(&self, device: &dyn BlockDevice) -> Result<ProbeReport> {
        let mut magic = [0u8; 2];
        device.read_at(MAGIC_OFFSET, &mut magic)?;
        if u16::from_le_bytes(magic) != EXT_MAGIC {
            return Err(Error::Corrupt("missing ext superblock magic".to_string()));
        }
        Ok(ProbeReport {
            fs: FsId::Ext,
            label: None,
            dirty: false,
            notes: Vec::new(),
        })
    }

    fn mount(
        &self,
        device: Arc<dyn BlockDevice>,
        options: &MountOptions,
    ) -> Result<Box<dyn MountedFs>> {
        let writable = !options.read_only && device.is_writable();
        let bridge: Arc<dyn ExtBlockDevice> = Arc::new(Bridge { device, writable });
        // A writable mount replays a dirty journal first, as Linux does.
        let fs = Filesystem::mount(bridge).map_err(map_engine)?;
        let label =
            Some(fs.sb.volume_name.trim_end_matches('\0').to_string()).filter(|l| !l.is_empty());
        Ok(Box::new(ExtVolumeFs {
            fs: Mutex::new(Some(fs)),
            read_only: !writable,
            label,
        }))
    }

    fn format(&self, _device: &dyn BlockDevice, _options: &FormatOptions) -> Result<FormatReport> {
        Err(Error::Unsupported(
            "ext formatting is not implemented in this build".to_string(),
        ))
    }
}

/// `unimount_block::BlockDevice` as the engine's device.
struct Bridge {
    device: Arc<dyn BlockDevice>,
    writable: bool,
}

fn engine_io(err: Error) -> rust_fs_ext4::Error {
    rust_fs_ext4::Error::Io(std::io::Error::other(err.to_string()))
}

impl ExtBlockDevice for Bridge {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> rust_fs_ext4::Result<()> {
        self.device
            .read_at(offset, buf)
            .map(|_| ())
            .map_err(engine_io)
    }

    fn size_bytes(&self) -> u64 {
        self.device.geometry().capacity
    }

    fn write_at(&self, offset: u64, buf: &[u8]) -> rust_fs_ext4::Result<()> {
        if !self.writable {
            return Err(rust_fs_ext4::Error::ReadOnly);
        }
        self.device
            .write_at(offset, buf)
            .map(|_| ())
            .map_err(engine_io)
    }

    fn flush(&self) -> rust_fs_ext4::Result<()> {
        self.device.flush().map_err(engine_io)
    }

    fn is_writable(&self) -> bool {
        self.writable
    }
}

fn map_engine(err: rust_fs_ext4::Error) -> Error {
    use rust_fs_ext4::Error as E;
    let message = err.to_string();
    match err {
        E::NotFound => Error::NotFound(message),
        E::AlreadyExists => Error::Exists(message),
        E::DirectoryNotEmpty => Error::NotEmpty(message),
        E::NoSpaceLeftOnDevice => Error::NoSpace,
        E::ReadOnly | E::JournalNotReplayed => Error::ReadOnly,
        E::NotADirectory | E::IsADirectory | E::NameTooLong | E::InvalidArgument(_) => {
            Error::InvalidInput(message)
        }
        E::UnsupportedIncompat(_) | E::UnsupportedRoCompat(_) | E::Unsupported(_) => {
            Error::Unsupported(message)
        }
        E::BadMagic { .. }
        | E::BadChecksum { .. }
        | E::CorruptExtentTree(_)
        | E::CorruptDirEntry(_)
        | E::Corrupt(_) => Error::Corrupt(message),
        _ => Error::Io(message),
    }
}

struct ExtVolumeFs {
    /// `None` once unmounted; `Filesystem::finish` consumes the handle.
    fs: Mutex<Option<Filesystem>>,
    read_only: bool,
    label: Option<String>,
}

/// Engine paths are absolute: "/", "/a/b".
fn engine_path(path: &str) -> Result<String> {
    Ok(format!("/{}", split_path(path)?.join("/")))
}

fn parent_path(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((parent, _)) => parent,
    }
}

impl ExtVolumeFs {
    fn with_fs<T>(&self, f: impl FnOnce(&Filesystem) -> rust_fs_ext4::Result<T>) -> Result<T> {
        let guard = self
            .fs
            .lock()
            .map_err(|_| Error::Io("filesystem lock poisoned".to_string()))?;
        let fs = guard
            .as_ref()
            .ok_or_else(|| Error::Io("volume is unmounted".to_string()))?;
        f(fs).map_err(map_engine)
    }

    fn writable(&self) -> Result<()> {
        if self.read_only {
            Err(Error::ReadOnly)
        } else {
            Ok(())
        }
    }

    /// Creates through `create`, then hands the new inode to the parent's owner.
    fn create_owned(
        &self,
        path: &str,
        create: impl FnOnce(&Filesystem, &str) -> rust_fs_ext4::Result<u32>,
    ) -> Result<()> {
        self.writable()?;
        let path = engine_path(path)?;
        if path == "/" {
            return Err(Error::Exists("/".to_string()));
        }
        self.with_fs(|fs| {
            let parent = fs.lookup_path_bytes(parent_path(&path).as_bytes())?;
            let owner = fs.stat_ino(parent)?;
            let ino = create(fs, &path)?;
            // Best effort: the item exists either way, and a chown failure only
            // leaves it root-owned as a plain create would.
            let _ = fs.apply_chown_ino(ino, owner.uid, owner.gid);
            Ok(())
        })
    }
}

impl MountedFs for ExtVolumeFs {
    fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    fn list(&self, path: &str) -> Result<Vec<DirEntry>> {
        let path = engine_path(path)?;
        self.with_fs(|fs| {
            let dir = fs.lookup_path_bytes(path.as_bytes())?;
            let mut out = Vec::new();
            for entry in fs.read_dir_ino(dir)? {
                if entry.name == b"." || entry.name == b".." {
                    continue;
                }
                let inode = fs.stat_ino(entry.inode)?;
                // shortcut: symlinks, devices and sockets are hidden because `DirEntry`
                // only knows files and folders; extend it to show them.
                if !inode.is_dir() && !inode.is_file() {
                    continue;
                }
                out.push(DirEntry {
                    name: String::from_utf8_lossy(&entry.name).into_owned(),
                    is_dir: inode.is_dir(),
                    size: if inode.is_dir() { 0 } else { inode.size },
                });
            }
            out.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(out)
        })
    }

    fn metadata(&self, path: &str) -> Result<Metadata> {
        let path = engine_path(path)?;
        self.with_fs(|fs| {
            let inode = fs.stat_ino(fs.lookup_path_bytes(path.as_bytes())?)?;
            Ok(Metadata {
                is_dir: inode.is_dir(),
                size: if inode.is_dir() { 0 } else { inode.size },
            })
        })
    }

    fn read_file(&self, path: &str, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let path = engine_path(path)?;
        self.with_fs(|fs| {
            let ino = fs.lookup_path_bytes(path.as_bytes())?;
            if fs.stat_ino(ino)?.is_dir() {
                return Err(rust_fs_ext4::Error::IsADirectory);
            }
            fs.read_ino(ino, offset, buf)
        })
    }

    fn write_file(&self, path: &str, offset: u64, buf: &[u8]) -> Result<usize> {
        self.writable()?;
        if buf.is_empty() {
            return Ok(0);
        }
        // Auto-create on first write, matching the FAT and NTFS drivers.
        match self.create_file(path) {
            Ok(()) | Err(Error::Exists(_)) => {}
            Err(err) => return Err(err),
        }
        let path = engine_path(path)?;
        self.with_fs(|fs| fs.apply_pwrite(&path, offset, buf))?;
        Ok(buf.len())
    }

    fn create_file(&self, path: &str) -> Result<()> {
        self.create_owned(path, |fs, path| fs.apply_create(path, 0o644))
    }

    fn remove_file(&self, path: &str) -> Result<()> {
        self.writable()?;
        let path = engine_path(path)?;
        self.with_fs(|fs| fs.apply_unlink(&path))
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        self.create_owned(path, |fs, path| fs.apply_mkdir(path, 0o755))
    }

    fn remove_dir(&self, path: &str) -> Result<()> {
        self.writable()?;
        let path = engine_path(path)?;
        if path == "/" {
            return Err(Error::InvalidInput("cannot remove the root".to_string()));
        }
        self.with_fs(|fs| fs.apply_rmdir(&path))
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.writable()?;
        let (from, to) = (engine_path(from)?, engine_path(to)?);
        if from == "/" || to == "/" {
            return Err(Error::InvalidInput("cannot rename the root".to_string()));
        }
        if from == to {
            return Ok(());
        }
        self.with_fs(|fs| fs.apply_rename(&from, &to, true))
    }

    fn set_len(&self, path: &str, len: u64) -> Result<()> {
        self.writable()?;
        let path = engine_path(path)?;
        self.with_fs(|fs| {
            let ino = fs.lookup_path_bytes(path.as_bytes())?;
            fs.apply_truncate_ino(ino, len)
        })
    }

    fn statfs(&self) -> Result<FsStats> {
        self.with_fs(|fs| {
            // `fs.sb` is the copy read at mount; every write updates the counters
            // on disk, so read them from there (through the engine's cache).
            let block_size = fs.sb.block_size();
            let offset = rust_fs_ext4::superblock::SUPERBLOCK_OFFSET;
            let block = fs.read_block(offset / u64::from(block_size))?;
            let start = (offset % u64::from(block_size)) as usize;
            let raw = block
                .get(start..start + 1024)
                .ok_or(rust_fs_ext4::Error::Corrupt("superblock outside its block"))?;
            let sb = rust_fs_ext4::Superblock::parse(raw.to_vec())?;
            let block_size = u64::from(block_size);
            Ok(FsStats {
                total_bytes: sb.blocks_count.saturating_mul(block_size),
                free_bytes: sb.free_blocks_count.saturating_mul(block_size),
                cluster_size: fs.sb.block_size(),
            })
        })
    }

    fn sync(&self) -> Result<()> {
        self.with_fs(|fs| fs.flush())
    }

    /// Flushes and writes the clean state back, so Linux sees a cleanly unmounted volume.
    fn unmount(&self) -> Result<()> {
        let fs = self
            .fs
            .lock()
            .map_err(|_| Error::Io("filesystem lock poisoned".to_string()))?
            .take();
        match fs {
            Some(fs) => fs.finish().map_err(map_engine),
            None => Ok(()),
        }
    }
}
