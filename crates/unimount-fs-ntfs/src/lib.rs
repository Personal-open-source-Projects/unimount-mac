//! NTFS read/write driver.
//!
//! This crate is an adapter. The NTFS engine (MFT parsing, index mutation,
//! `$Bitmap` allocation, `$LogFile`-crash safety) lives in `rust-fs-ntfs`
//! (MIT/Apache-2.0). This module only:
//!
//! - parses the boot sector for probing and reporting,
//! - provides a `BlockIo` adapter over `unimount_block::BlockDevice`,
//! - refuses read/write mounts when the volume is dirty or the journal
//!   cannot be replayed (`fsck::prepare_rw_mount_io`),
//! - maps `MountedFs` operations onto the engine's helpers.
//!
//! NTFS writes are only exercised after an in-app consent click.

use std::sync::{Arc, Mutex};

use rust_fs_ntfs::attr_io::AttrType;
use rust_fs_ntfs::bitmap;
use rust_fs_ntfs::block_io::BlockIo;
use rust_fs_ntfs::fsck;
use rust_fs_ntfs::read as engine_read;
use rust_fs_ntfs::write as engine_write;

use unimount_block::BlockDevice;
use unimount_fs::{split_path, FilesystemDriver, MountedFs};
use unimount_types::{
    CapabilitySet, DirEntry, Error, FormatOptions, FormatReport, FsId, FsStats, Metadata,
    MountOptions, ProbeReport, Result,
};

#[derive(Debug, Default)]
pub struct NtfsDriver;

impl NtfsDriver {
    pub fn new() -> Self {
        Self
    }
}

/// Verified NTFS boot geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtfsBoot {
    pub bytes_per_sector: u32,
    pub sectors_per_cluster: u32,
    pub total_sectors: u64,
    pub mft_cluster: u64,
    pub mft_record_size: u32,
    pub cluster_size: u32,
}

/// Parse and validate the NTFS boot sector at offset 0.
pub fn read_boot(device: &dyn BlockDevice) -> Result<NtfsBoot> {
    let mut boot = [0u8; 512];
    device.read_at(0, &mut boot)?;
    if &boot[3..11] != b"NTFS    " {
        return Err(Error::Corrupt("missing NTFS OEM identifier".to_string()));
    }
    if boot[510] != 0x55 || boot[511] != 0xAA {
        return Err(Error::Corrupt("missing boot signature".to_string()));
    }
    let bytes_per_sector = u16::from_le_bytes([boot[11], boot[12]]) as u32;
    if !matches!(bytes_per_sector, 512 | 1024 | 2048 | 4096) {
        return Err(Error::Corrupt("invalid sector size".to_string()));
    }
    let sectors_per_cluster = boot[13] as u32;
    if sectors_per_cluster == 0 || !sectors_per_cluster.is_power_of_two() {
        return Err(Error::Corrupt("invalid cluster size".to_string()));
    }
    let total_sectors = u64::from_le_bytes([
        boot[40], boot[41], boot[42], boot[43], boot[44], boot[45], boot[46], boot[47],
    ]);
    if total_sectors == 0 {
        return Err(Error::Corrupt("zero total sectors".to_string()));
    }
    let mft_cluster = u64::from_le_bytes([
        boot[48], boot[49], boot[50], boot[51], boot[52], boot[53], boot[54], boot[55],
    ]);
    if mft_cluster == 0 {
        return Err(Error::Corrupt("invalid MFT cluster".to_string()));
    }
    let record_code = boot[64] as i8;
    let mft_record_size = if record_code < 0 {
        1u32 << u32::try_from(-i32::from(record_code)).unwrap_or(31)
    } else {
        (record_code as u32) * sectors_per_cluster * bytes_per_sector
    };
    if !(256..=4096).contains(&mft_record_size) {
        return Err(Error::Corrupt("invalid MFT record size".to_string()));
    }
    let cluster_size = sectors_per_cluster * bytes_per_sector;
    let capacity = device.geometry().capacity;
    let volume_bytes = total_sectors
        .checked_mul(bytes_per_sector as u64)
        .ok_or_else(|| Error::Corrupt("filesystem size overflow".to_string()))?;
    if volume_bytes > capacity {
        return Err(Error::Corrupt("filesystem larger than device".to_string()));
    }
    Ok(NtfsBoot {
        bytes_per_sector,
        sectors_per_cluster,
        total_sectors,
        mft_cluster,
        mft_record_size,
        cluster_size,
    })
}

fn boot_probe_notes(boot: &NtfsBoot) -> Vec<String> {
    vec![format!(
        "{} B sectors, {} B clusters, MFT at cluster {}",
        boot.bytes_per_sector, boot.cluster_size, boot.mft_cluster
    )]
}

impl FilesystemDriver for NtfsDriver {
    fn id(&self) -> FsId {
        FsId::Ntfs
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
        let boot = read_boot(device)?;
        Ok(ProbeReport {
            fs: FsId::Ntfs,
            label: None,
            dirty: false,
            notes: boot_probe_notes(&boot),
        })
    }

    fn mount(
        &self,
        device: Arc<dyn BlockDevice>,
        options: &MountOptions,
    ) -> Result<Box<dyn MountedFs>> {
        let _boot = read_boot(device.as_ref())?; // validate geometry before handing to the engine
        if options.read_only || !device.is_writable() {
            let io = NtfsBlockIo::new(device, false);
            return Ok(Box::new(NtfsVolumeFs::new(io, true)));
        }
        let mut io = NtfsBlockIo::new(device, true);
        // Crash-safety gate: never write over a dirty or hibernated volume,
        // or one whose $LogFile cannot be read. The error message is the
        // engine's own refusal, which tells the user how to recover.
        fsck::prepare_rw_mount_io(&mut io)
            .map_err(|err| Error::Unsupported(format!("read-write mount refused: {err}")))?;
        Ok(Box::new(NtfsVolumeFs::new(io, false)))
    }

    fn format(&self, _device: &dyn BlockDevice, _options: &FormatOptions) -> Result<FormatReport> {
        Err(Error::Unsupported(
            "NTFS formatting is not implemented in this build".to_string(),
        ))
    }
}

/// Adapter from `unimount_block::BlockDevice` to `rust_fs_ntfs`'s `BlockIo`.
#[derive(Clone)]
struct NtfsBlockIo {
    device: Arc<dyn BlockDevice>,
    size: u64,
    writable: bool,
}

impl NtfsBlockIo {
    fn new(device: Arc<dyn BlockDevice>, writable: bool) -> Self {
        let size = device.geometry().capacity;
        Self {
            device,
            size,
            writable,
        }
    }
}

impl BlockIo for NtfsBlockIo {
    fn read_exact_at(&mut self, offset: u64, buf: &mut [u8]) -> std::result::Result<(), String> {
        self.device
            .read_at(offset, buf)
            .map_err(|e| e.to_string())
            .and_then(|n| {
                if n == buf.len() {
                    Ok(())
                } else {
                    Err("short read from device".to_string())
                }
            })
    }

    fn write_all_at(&mut self, offset: u64, buf: &[u8]) -> std::result::Result<(), String> {
        if !self.writable {
            return Err("volume is mounted read-only".to_string());
        }
        self.device
            .write_at(offset, buf)
            .map_err(|e| e.to_string())
            .and_then(|n| {
                if n == buf.len() {
                    Ok(())
                } else {
                    Err("short write to device".to_string())
                }
            })
    }

    fn size(&self) -> u64 {
        self.size
    }

    fn sync(&mut self) -> std::result::Result<(), String> {
        self.device.flush().map_err(|e| e.to_string())
    }
}

fn map_engine(err: rust_fs_ntfs::error::Error) -> Error {
    use rust_fs_ntfs::error::Kind;
    let message = err.to_string();
    match err.kind() {
        Kind::NotFound => Error::NotFound(message),
        Kind::Exists => Error::Exists(message),
        Kind::NotEmpty => Error::NotEmpty(message),
        Kind::NoSpace => Error::NoSpace,
        Kind::Invalid | Kind::NotDirectory | Kind::IsDirectory | Kind::Range => {
            Error::InvalidInput(message)
        }
        Kind::Refused => Error::Unsupported(message),
        _ => Error::Io(message),
    }
}

fn fs_path_from_components(components: &[String]) -> String {
    if components.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", components.join("/"))
    }
}

struct NtfsVolumeFs {
    io: Mutex<NtfsBlockIo>,
    read_only: bool,
    label: Option<String>,
}

impl NtfsVolumeFs {
    fn new(io: NtfsBlockIo, read_only: bool) -> Self {
        let mut probe_io = io.clone();
        let label = engine_read::read_volume_info(&mut probe_io)
            .ok()
            .and_then(|vi| {
                if vi.label.is_empty() {
                    None
                } else {
                    Some(vi.label)
                }
            });
        Self {
            io: Mutex::new(io),
            read_only,
            label,
        }
    }

    fn with_io<T>(&self, f: impl FnOnce(&mut NtfsBlockIo) -> Result<T>) -> Result<T> {
        let mut guard = self
            .io
            .lock()
            .map_err(|_| Error::Io("device lock poisoned".to_string()))?;
        f(&mut guard)
    }

    fn path_to_parts(path: &str) -> Result<(String, Option<String>)> {
        let parts = split_path(path)?;
        if parts.is_empty() {
            return Ok(("/".to_string(), None));
        }
        let parent = fs_path_from_components(&parts[..parts.len() - 1]);
        Ok((parent, parts.last().cloned()))
    }

    fn path_to_file_path(path: &str) -> Result<String> {
        let parts = split_path(path)?;
        Ok(fs_path_from_components(&parts))
    }
}

impl MountedFs for NtfsVolumeFs {
    fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    fn list(&self, path: &str) -> Result<Vec<DirEntry>> {
        let fs_path = Self::path_to_file_path(path)?;
        self.with_io(|io| {
            let root = engine_read::resolve_path(io, &fs_path).map_err(map_engine)?;
            let mut entries = engine_read::read_dir_entries(io, root).map_err(map_engine)?;
            // Hide NTFS metafiles ($MFT, $LogFile, ...) and Unix dot self-entries.
            entries.retain(|e| !e.name.starts_with('$') && e.name != "." && e.name != "..");
            entries.sort_by_key(|e| e.name.to_lowercase());
            let mut out = Vec::with_capacity(entries.len());
            for entry in entries {
                let size = engine_read::read_stat(io, entry.record_number)
                    .map(|s| s.size)
                    .unwrap_or(0);
                out.push(DirEntry {
                    name: entry.name,
                    is_dir: entry.is_dir,
                    size,
                });
            }
            Ok(out)
        })
    }

    fn metadata(&self, path: &str) -> Result<Metadata> {
        let fs_path = Self::path_to_file_path(path)?;
        self.with_io(|io| {
            let rec = engine_read::resolve_path(io, &fs_path).map_err(map_engine)?;
            let stat = engine_read::read_stat(io, rec).map_err(map_engine)?;
            Ok(Metadata {
                is_dir: stat.is_dir,
                size: stat.size,
            })
        })
    }

    fn read_file(&self, path: &str, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let fs_path = Self::path_to_file_path(path)?;
        self.with_io(|io| {
            let rec = engine_read::resolve_path(io, &fs_path).map_err(map_engine)?;
            let stat = engine_read::read_stat(io, rec).map_err(map_engine)?;
            if stat.is_dir {
                return Err(Error::InvalidInput(format!("{path} is a directory")));
            }
            if offset >= stat.size {
                return Ok(0);
            }
            let bytes =
                engine_read::read_attribute_range(io, rec, AttrType::Data, None, offset, buf.len())
                    .map_err(map_engine)?;
            let n = bytes.len().min(buf.len());
            buf[..n].copy_from_slice(&bytes[..n]);
            Ok(n)
        })
    }

    fn write_file(&self, path: &str, offset: u64, buf: &[u8]) -> Result<usize> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let fs_path = Self::path_to_file_path(path)?;
        self.with_io(|io| {
            match engine_read::resolve_path(io, &fs_path) {
                Ok(rec) => {
                    let stat = engine_read::read_stat(io, rec).map_err(map_engine)?;
                    if stat.is_dir {
                        return Err(Error::InvalidInput(format!("{path} is a directory")));
                    }
                }
                Err(_) => {
                    // Auto-create on first write, matching the FAT driver. The
                    // path's parent is resolved by the engine, so a bad parent
                    // surfaces as an engine error.
                    let (parent, name) = Self::path_to_parts(path)?;
                    let name =
                        name.ok_or_else(|| Error::InvalidInput("path is a directory".to_string()))?;
                    engine_write::create_file_io(io, &parent, &name).map_err(map_engine)?;
                }
            }
            // Positional write: extends the file as needed without rewriting it whole,
            // so Finder's chunked copies stay linear in file size.
            let written =
                engine_write::write_at_io(io, &fs_path, offset, buf).map_err(map_engine)?;
            usize::try_from(written).map_err(|_| Error::Io("write length overflow".to_string()))
        })
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let (parent, name) = Self::path_to_parts(path)?;
        let name = name.ok_or_else(|| Error::InvalidInput("cannot create the root".to_string()))?;
        self.with_io(|io| {
            engine_write::mkdir_io(io, &parent, &name)
                .map(|_| ())
                .map_err(map_engine)
        })
    }

    fn remove_dir(&self, path: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let fs_path = Self::path_to_file_path(path)?;
        if fs_path == "/" {
            return Err(Error::InvalidInput("cannot remove the root".to_string()));
        }
        self.with_io(|io| engine_write::rmdir_io(io, &fs_path).map_err(map_engine))
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let from_path = Self::path_to_file_path(from)?;
        let to_path = Self::path_to_file_path(to)?;
        let (from_parent, _) = Self::path_to_parts(from)?;
        let (to_parent, to_name) = Self::path_to_parts(to)?;
        let to_name = to_name
            .ok_or_else(|| Error::InvalidInput("cannot rename onto the root".to_string()))?;
        if from_path == "/" {
            return Err(Error::InvalidInput("cannot rename the root".to_string()));
        }
        if from_path == to_path {
            return Ok(());
        }
        self.with_io(|io| {
            let src = engine_read::resolve_path(io, &from_path).map_err(map_engine)?;
            let dst = engine_read::resolve_path(io, &to_path).ok();
            // NTFS names are case-insensitive: "a" -> "A" names the source itself, so it
            // must never take the replace path, which would free the source's record.
            let replace = dst.is_some_and(|d| d != src);
            if from_parent == to_parent {
                return engine_write::rename_replace_io(io, &from_path, &to_name, replace)
                    .map_err(map_engine);
            }
            if engine_read::read_stat(io, src).map_err(map_engine)?.is_dir {
                return Err(Error::Unsupported(
                    "moving a directory to another directory is not supported".to_string(),
                ));
            }
            if let Some(dst) = dst {
                if dst == src {
                    return Ok(());
                }
                if engine_read::read_stat(io, dst).map_err(map_engine)?.is_dir {
                    return Err(Error::InvalidInput(format!("{to} is a directory")));
                }
                engine_write::unlink_io(io, &to_path).map_err(map_engine)?;
            }
            // Link first, then unlink: a crash in between leaves two names, never zero.
            engine_write::link_io(io, &from_path, &to_parent, &to_name).map_err(map_engine)?;
            engine_write::unlink_io(io, &from_path).map_err(map_engine)
        })
    }

    fn set_len(&self, path: &str, len: u64) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let fs_path = Self::path_to_file_path(path)?;
        self.with_io(|io| {
            let rec = engine_read::resolve_path(io, &fs_path).map_err(map_engine)?;
            let stat = engine_read::read_stat(io, rec).map_err(map_engine)?;
            if stat.is_dir {
                return Err(Error::InvalidInput(format!("{path} is a directory")));
            }
            if len < stat.size {
                engine_write::truncate_io(io, &fs_path, len).map_err(map_engine)?;
            } else if len > stat.size {
                // Writing the last byte grows the file; the gap reads as zeros.
                engine_write::write_at_io(io, &fs_path, len - 1, &[0]).map_err(map_engine)?;
            }
            Ok(())
        })
    }

    fn create_file(&self, path: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let (parent, name) = Self::path_to_parts(path)?;
        let name = name.ok_or_else(|| Error::InvalidInput("path is a directory".to_string()))?;
        self.with_io(|io| {
            engine_write::create_file_io(io, &parent, &name)
                .map(|_| ())
                .map_err(map_engine)
        })
    }

    fn remove_file(&self, path: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let fs_path = Self::path_to_file_path(path)?;
        self.with_io(|io| {
            let rec = engine_read::resolve_path(io, &fs_path).map_err(map_engine)?;
            let stat = engine_read::read_stat(io, rec).map_err(map_engine)?;
            if stat.is_dir {
                return Err(Error::Unsupported(
                    "directory removal is not supported".to_string(),
                ));
            }
            engine_write::unlink_io(io, &fs_path).map_err(map_engine)
        })
    }

    fn statfs(&self) -> Result<FsStats> {
        self.with_io(|io| {
            let info = engine_read::read_volume_info(io).map_err(map_engine)?;
            let cluster = u64::from(info.cluster_size);
            let free = bitmap::locate_bitmap_io(io)
                .map_err(map_engine)
                .and_then(|bm| bitmap::count_free_io(io, &bm).map_err(map_engine))
                .map(|count| count.saturating_mul(cluster))
                .unwrap_or(0);
            Ok(FsStats {
                total_bytes: info.total_size,
                free_bytes: free,
                cluster_size: info.cluster_size,
            })
        })
    }

    fn sync(&self) -> Result<()> {
        self.with_io(|io| io.sync().map_err(Error::Io))
    }

    fn unmount(&self) -> Result<()> {
        self.sync()
    }
}
