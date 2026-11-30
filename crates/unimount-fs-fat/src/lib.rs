//! FAT12/16/32 driver: probe, read-write mount, format (FAT32).
//!
//! Design notes
//! - Writes go through the device positionally; one FAT sector is cached and invalidated on write.
//! - Chains are walked with a hard bound (cluster count) so hostile images cannot loop us.
//! - Newly allocated clusters are zeroed before use, so deleted data never leaks into new files.
//! - Directories are read in one bounded buffer; oversized directories are refused rather than
//!   silently truncated.

use std::sync::{Arc, Mutex};

use unimount_block::BlockDevice;
use unimount_fs::{eq_ignore_case, split_path, FilesystemDriver, MountedFs};
use unimount_types::{
    CapabilitySet, DirEntry, Error, FormatOptions, FormatReport, FsId, FsStats, Metadata,
    MountOptions, ProbeReport, Result,
};

const ATTR_VOLUME_ID: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;
const ATTR_ARCHIVE: u8 = 0x20;
const ATTR_LFN: u8 = 0x0F;
const FAT32_EOC: u32 = 0x0FFF_FFFF;
const MAX_DIR_BYTES: usize = 16 * 1024 * 1024;
const MAX_NAME_LEN: usize = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FatType {
    Fat12,
    Fat16,
    Fat32,
}

#[derive(Debug, Clone)]
struct Bpb {
    bytes_per_sector: u32,
    sectors_per_cluster: u32,
    reserved: u32,
    num_fats: u32,
    root_entries: u32,
    fat_sectors: u32,
    total_sectors: u64,
    root_cluster: u32,
    fs_type: FatType,
    label: String,
}

impl Bpb {
    fn cluster_size(&self) -> u32 {
        self.bytes_per_sector * self.sectors_per_cluster
    }
    fn fat_offset(&self) -> u64 {
        self.reserved as u64 * self.bytes_per_sector as u64
    }
    fn root_dir_offset(&self) -> u64 {
        (self.reserved as u64 + self.num_fats as u64 * self.fat_sectors as u64)
            * self.bytes_per_sector as u64
    }
    fn root_dir_bytes(&self) -> u64 {
        self.root_entries as u64 * 32
    }
    fn data_start_sector(&self) -> u64 {
        let root_dir_sectors =
            (self.root_entries as u64 * 32).div_ceil(self.bytes_per_sector as u64);
        self.reserved as u64 + self.num_fats as u64 * self.fat_sectors as u64 + root_dir_sectors
    }
    fn cluster_count(&self) -> u32 {
        (self.total_sectors - self.data_start_sector()) as u32 / self.sectors_per_cluster
    }
    fn cluster_offset(&self, cluster: u32) -> u64 {
        (self.data_start_sector() + (cluster as u64 - 2) * self.sectors_per_cluster as u64)
            * self.bytes_per_sector as u64
    }
    fn total_bytes(&self) -> u64 {
        self.total_sectors * self.bytes_per_sector as u64
    }
}

#[derive(Debug, Clone)]
struct Found {
    name: String,
    is_dir: bool,
    size: u64,
    start_cluster: u32,
    entry_offset: u64,
    is_root: bool,
}

struct DirData {
    bytes: Vec<u8>,
    clusters: Vec<u64>,
    base: u64,
}

impl DirData {
    fn entry_offset(&self, index: usize, per_cluster: usize) -> u64 {
        if self.clusters.is_empty() {
            self.base + index as u64 * 32
        } else {
            self.clusters[index / per_cluster] + (index % per_cluster) as u64 * 32
        }
    }
}

/// FAT driver handle.
#[derive(Debug, Default)]
pub struct FatDriver;

impl FatDriver {
    pub fn new() -> Self {
        Self
    }
}

impl FilesystemDriver for FatDriver {
    fn id(&self) -> FsId {
        FsId::Fat
    }

    fn capabilities(&self) -> CapabilitySet {
        CapabilitySet {
            read: true,
            write: true,
            format: true,
            crash_safe: false,
            max_name_bytes: MAX_NAME_LEN as u16,
        }
    }

    fn probe(&self, device: &dyn BlockDevice) -> Result<ProbeReport> {
        let bpb = read_bpb(device)?;
        let mut notes = vec![match bpb.fs_type {
            FatType::Fat12 => "FAT12".to_string(),
            FatType::Fat16 => "FAT16".to_string(),
            FatType::Fat32 => "FAT32".to_string(),
        }];
        if bpb.cluster_size() > 32 * 1024 {
            notes.push("cluster size above 32 KiB (Windows-incompatible)".to_string());
        }
        Ok(ProbeReport {
            fs: FsId::Fat,
            label: Some(bpb.label).filter(|l| !l.is_empty()),
            dirty: false,
            notes,
        })
    }

    fn mount(
        &self,
        device: Arc<dyn BlockDevice>,
        options: &MountOptions,
    ) -> Result<Box<dyn MountedFs>> {
        let bpb = read_bpb(device.as_ref())?;
        let volume = FatVolume {
            device,
            bpb,
            read_only: options.read_only,
            cache: Mutex::new(None),
            alloc_hint: Mutex::new(2),
        };
        Ok(Box::new(volume))
    }

    fn format(&self, device: &dyn BlockDevice, options: &FormatOptions) -> Result<FormatReport> {
        if !device.is_writable() {
            return Err(Error::ReadOnly);
        }
        match options.fs {
            FsId::Fat => format_fat32(device, options),
            other => Err(Error::Unsupported(format!(
                "FAT driver cannot format {other}"
            ))),
        }
    }
}

/// Mounted FAT volume.
pub struct FatVolume {
    device: Arc<dyn BlockDevice>,
    bpb: Bpb,
    read_only: bool,
    cache: Mutex<Option<(u64, Vec<u8>)>>,
    alloc_hint: Mutex<u32>,
}

impl FatVolume {
    fn cluster_count(&self) -> u32 {
        self.bpb.cluster_count()
    }

    fn fat_sector_of(&self, byte_in_fat: u64) -> u64 {
        self.bpb.fat_offset() + byte_in_fat - byte_in_fat % self.bpb.bytes_per_sector as u64
    }

    fn read_fat_sector(&self, sector_offset: u64) -> Result<Vec<u8>> {
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| Error::Io("fat cache poisoned".to_string()))?;
        if let Some((cached, data)) = guard.as_ref() {
            if *cached == sector_offset {
                return Ok(data.clone());
            }
        }
        let mut buf = vec![0u8; self.bpb.bytes_per_sector as usize];
        self.device.read_at(sector_offset, &mut buf)?;
        *guard = Some((sector_offset, buf.clone()));
        Ok(buf)
    }

    fn entry_bits(&self) -> u32 {
        match self.bpb.fs_type {
            FatType::Fat12 => 12,
            FatType::Fat16 => 16,
            FatType::Fat32 => 32,
        }
    }

    fn get_fat_entry(&self, cluster: u32) -> Result<u32> {
        let index = cluster as u64;
        let bits = self.entry_bits();
        let byte_index = index * bits as u64 / 8;
        let sector_off = self.fat_sector_of(byte_index);
        let data = self.read_fat_sector(sector_off)?;
        let offset = (byte_index - (sector_off - self.bpb.fat_offset())) as usize;
        let raw = match bits {
            12 => {
                let mut two = [0u8; 2];
                two[0] = *data
                    .get(offset)
                    .ok_or_else(|| Error::Corrupt("FAT entry out of range".to_string()))?;
                two[1] = *data
                    .get(offset + 1)
                    .ok_or_else(|| Error::Corrupt("FAT entry out of range".to_string()))?;
                let v = u16::from_le_bytes(two) as u32;
                if index % 2 == 0 {
                    v & 0x0FFF
                } else {
                    v >> 4
                }
            }
            16 => {
                let mut two = [0u8; 2];
                two.copy_from_slice(
                    data.get(offset..offset + 2)
                        .ok_or_else(|| Error::Corrupt("FAT entry out of range".to_string()))?,
                );
                u16::from_le_bytes(two) as u32
            }
            _ => {
                let mut four = [0u8; 4];
                four.copy_from_slice(
                    data.get(offset..offset + 4)
                        .ok_or_else(|| Error::Corrupt("FAT entry out of range".to_string()))?,
                );
                u32::from_le_bytes(four) & 0x0FFF_FFFF
            }
        };
        Ok(raw)
    }

    fn is_eoc(&self, value: u32) -> bool {
        match self.bpb.fs_type {
            FatType::Fat12 => value >= 0x0FF8,
            FatType::Fat16 => value >= 0xFFF8,
            FatType::Fat32 => value >= 0x0FFF_FFF8,
        }
    }

    fn next_cluster(&self, cluster: u32) -> Result<Option<u32>> {
        if cluster < 2 || cluster >= self.cluster_count() + 2 {
            return Err(Error::Corrupt(format!("cluster {cluster} out of range")));
        }
        let value = self.get_fat_entry(cluster)?;
        if self.is_eoc(value) {
            return Ok(None);
        }
        if value == 0 || value == 0x0FFF_FFF7 {
            return Err(Error::Corrupt(format!(
                "cluster {cluster} is not allocated"
            )));
        }
        Ok(Some(value))
    }

    fn chain(&self, start: u32) -> Result<Vec<u32>> {
        let mut out = Vec::new();
        let mut current = start;
        while out.len() <= self.cluster_count() as usize {
            out.push(current);
            match self.next_cluster(current)? {
                Some(next) => current = next,
                None => return Ok(out),
            }
        }
        Err(Error::Corrupt("cyclic cluster chain".to_string()))
    }

    fn read_dir_data(&self, found: &Found) -> Result<DirData> {
        if found.is_root && self.bpb.fs_type != FatType::Fat32 {
            let base = self.bpb.root_dir_offset();
            let mut bytes = vec![0u8; self.bpb.root_dir_bytes() as usize];
            self.device.read_at(base, &mut bytes)?;
            return Ok(DirData {
                bytes,
                clusters: Vec::new(),
                base,
            });
        }
        let chain = self.chain(found.start_cluster)?;
        let cluster_size = self.bpb.cluster_size() as usize;
        if chain.len() * cluster_size > MAX_DIR_BYTES {
            return Err(Error::Unsupported(
                "directory too large to enumerate".to_string(),
            ));
        }
        let mut bytes = Vec::with_capacity(chain.len() * cluster_size);
        let mut offsets = Vec::with_capacity(chain.len());
        for cluster in chain {
            let offset = self.bpb.cluster_offset(cluster);
            offsets.push(offset);
            let mut chunk = vec![0u8; cluster_size];
            self.device.read_at(offset, &mut chunk)?;
            bytes.extend_from_slice(&chunk);
        }
        Ok(DirData {
            bytes,
            clusters: offsets,
            base: 0,
        })
    }

    fn directory_entries(&self, dir: &DirData) -> Result<Vec<Found>> {
        let per_cluster = (self.bpb.cluster_size() / 32) as usize;
        let mut out = Vec::new();
        let mut lfn: Vec<(u8, Vec<u16>)> = Vec::new();
        let mut index = 0usize;
        while (index + 1) * 32 <= dir.bytes.len() {
            let start = index * 32;
            let entry = &dir.bytes[start..start + 32];
            index += 1;
            if entry[0] == 0x00 {
                break;
            }
            if entry[0] == 0xE5 {
                lfn.clear();
                continue;
            }
            let attr = entry[11];
            if attr & 0x3F == ATTR_LFN {
                let seq = entry[0] & 0x1F;
                let mut chars = [0u16; 13];
                let mut n = 0;
                for (s, e) in [(1, 11), (14, 26), (28, 32)] {
                    for i in (s..e).step_by(2) {
                        chars[n] = u16::from_le_bytes([entry[i], entry[i + 1]]);
                        n += 1;
                    }
                }
                lfn.push((seq, chars.to_vec()));
                continue;
            }
            if attr & ATTR_VOLUME_ID != 0 {
                lfn.clear();
                continue;
            }
            let name = if lfn.is_empty() {
                decode_short_name(entry)?
            } else {
                let mut parts = std::mem::take(&mut lfn);
                parts.sort_by_key(|(seq, _)| *seq);
                let mut units = Vec::new();
                for (_, chars) in parts {
                    for unit in chars {
                        if unit == 0x0000 || unit == 0xFFFF {
                            break;
                        }
                        units.push(unit);
                    }
                }
                String::from_utf16_lossy(&units)
            };
            if name == "." || name == ".." {
                continue;
            }
            let start_cluster = u32::from(u16::from_le_bytes([entry[26], entry[27]]))
                | (u32::from(u16::from_le_bytes([entry[20], entry[21]])) << 16);
            out.push(Found {
                name,
                is_dir: attr & ATTR_DIRECTORY != 0,
                size: u32::from_le_bytes([entry[28], entry[29], entry[30], entry[31]]) as u64,
                start_cluster,
                entry_offset: dir.entry_offset(index - 1, per_cluster),
                is_root: false,
            });
        }
        Ok(out)
    }

    fn root(&self) -> Found {
        Found {
            name: "/".to_string(),
            is_dir: true,
            size: 0,
            start_cluster: self.bpb.root_cluster,
            entry_offset: 0,
            is_root: true,
        }
    }

    fn resolve(&self, path: &str) -> Result<Found> {
        let parts = split_path(path)?;
        if parts.is_empty() {
            return Ok(self.root());
        }
        let mut current = self.root();
        for (i, part) in parts.iter().enumerate() {
            if !current.is_dir {
                return Err(Error::NotFound(path.to_string()));
            }
            let dir = self.read_dir_data(&current)?;
            let entries = self.directory_entries(&dir)?;
            let found = entries
                .into_iter()
                .find(|e| eq_ignore_case(&e.name, part))
                .ok_or_else(|| Error::NotFound(path.to_string()))?;
            if i + 1 < parts.len() && !found.is_dir {
                return Err(Error::NotFound(path.to_string()));
            }
            current = found;
        }
        Ok(current)
    }

    fn set_fat_entry(&self, cluster: u32, value: u32) -> Result<()> {
        let bits = self.entry_bits();
        let byte_index = cluster as u64 * bits as u64 / 8;
        let bps = self.bpb.bytes_per_sector as u64;
        let sector_off = self.fat_sector_of(byte_index);
        let offset = (byte_index - (sector_off - self.bpb.fat_offset())) as usize;
        let mut sector = vec![0u8; bps as usize];
        for copy in 0..self.bpb.num_fats {
            let fat_start = self.bpb.fat_offset() + copy as u64 * self.bpb.fat_sectors as u64 * bps;
            let absolute = sector_off - self.bpb.fat_offset() + fat_start;
            self.device.read_at(absolute, &mut sector)?;
            match bits {
                12 => {
                    let existing = u16::from_le_bytes([sector[offset], sector[offset + 1]]);
                    let updated = if cluster % 2 == 0 {
                        (existing & 0xF000) | (value as u16 & 0x0FFF)
                    } else {
                        (existing & 0x000F) | ((value as u16 & 0x0FFF) << 4)
                    };
                    let bytes = updated.to_le_bytes();
                    sector[offset] = bytes[0];
                    sector[offset + 1] = bytes[1];
                }
                16 => {
                    let bytes = (value as u16).to_le_bytes();
                    sector[offset] = bytes[0];
                    sector[offset + 1] = bytes[1];
                }
                _ => {
                    let bytes = (value & 0x0FFF_FFFF).to_le_bytes();
                    sector[offset..offset + 4].copy_from_slice(&bytes);
                }
            }
            self.device.write_at(absolute, &sector)?;
        }
        if let Ok(mut guard) = self.cache.lock() {
            *guard = None;
        }
        Ok(())
    }

    fn allocate_cluster(&self) -> Result<u32> {
        let start = *self
            .alloc_hint
            .lock()
            .map_err(|_| Error::Io("alloc hint poisoned".to_string()))?;
        let count = self.cluster_count();
        let mut candidate = start.max(2);
        for _ in 0..count {
            if self.get_fat_entry(candidate)? == 0 {
                self.set_fat_entry(candidate, FAT32_EOC)?;
                if let Ok(mut hint) = self.alloc_hint.lock() {
                    *hint = candidate + 1;
                }
                let zeros = vec![0u8; self.bpb.cluster_size() as usize];
                self.device
                    .write_at(self.bpb.cluster_offset(candidate), &zeros)?;
                return Ok(candidate);
            }
            candidate += 1;
            if candidate >= count + 2 {
                candidate = 2;
            }
        }
        Err(Error::Io("no free clusters".to_string()))
    }

    fn free_chain(&self, start: u32) -> Result<()> {
        if start < 2 {
            return Ok(());
        }
        for cluster in self.chain(start)? {
            self.set_fat_entry(cluster, 0)?;
        }
        Ok(())
    }

    fn write_entry_size(&self, entry_offset: u64, size: u32) -> Result<()> {
        self.device
            .write_at(entry_offset + 28, &size.to_le_bytes())?;
        Ok(())
    }

    fn write_entry_start(&self, entry_offset: u64, cluster: u32) -> Result<()> {
        self.device
            .write_at(entry_offset + 26, &(cluster as u16).to_le_bytes())?;
        self.device
            .write_at(entry_offset + 20, &((cluster >> 16) as u16).to_le_bytes())?;
        Ok(())
    }

    fn find_free_slots(&self, dir: &DirData, needed: usize) -> Result<usize> {
        let slots = dir.bytes.len() / 32;
        let mut run = 0usize;
        for index in 0..slots {
            let first = dir.bytes[index * 32];
            if first == 0x00 || first == 0xE5 {
                run += 1;
                if run == needed {
                    return Ok(index + 1 - needed);
                }
            } else {
                run = 0;
            }
        }
        Err(Error::Unsupported(
            "directory has no space for a new entry".to_string(),
        ))
    }

    fn parent_and_name(&self, path: &str) -> Result<(Found, String)> {
        let parts = split_path(path)?;
        let name = parts
            .last()
            .cloned()
            .ok_or_else(|| Error::InvalidInput("empty file name".to_string()))?;
        let parent_path = parts[..parts.len().saturating_sub(1)].join("/");
        let parent = self.resolve(&parent_path)?;
        if !parent.is_dir {
            return Err(Error::NotFound(parent_path));
        }
        Ok((parent, name))
    }
}

fn decode_short_name(entry: &[u8]) -> Result<String> {
    let base: String = entry[0..8]
        .iter()
        .take_while(|b| **b != b' ')
        .map(|b| *b as char)
        .collect();
    let ext: String = entry[8..11]
        .iter()
        .take_while(|b| **b != b' ')
        .map(|b| *b as char)
        .collect();
    let mut name = base;
    if !ext.is_empty() {
        name.push('.');
        name.push_str(&ext);
    }
    if name.is_empty() {
        return Err(Error::Corrupt("empty 8.3 name".to_string()));
    }
    let case = entry[12];
    if case & 0x08 != 0 {
        name = name.to_lowercase();
    }
    Ok(name)
}

impl MountedFs for FatVolume {
    fn label(&self) -> Option<&str> {
        Some(self.bpb.label.as_str()).filter(|l| !l.is_empty())
    }

    fn list(&self, path: &str) -> Result<Vec<DirEntry>> {
        let found = self.resolve(path)?;
        if !found.is_dir {
            return Err(Error::InvalidInput(format!("{path} is not a directory")));
        }
        let dir = self.read_dir_data(&found)?;
        let mut entries: Vec<DirEntry> = self
            .directory_entries(&dir)?
            .into_iter()
            .map(|e| DirEntry {
                name: e.name,
                is_dir: e.is_dir,
                size: e.size,
            })
            .collect();
        entries.sort_by_key(|e| e.name.to_lowercase());
        Ok(entries)
    }

    fn metadata(&self, path: &str) -> Result<Metadata> {
        let found = self.resolve(path)?;
        Ok(Metadata {
            is_dir: found.is_dir,
            size: if found.is_root { 0 } else { found.size },
        })
    }

    fn read_file(&self, path: &str, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let found = self.resolve(path)?;
        if found.is_dir {
            return Err(Error::InvalidInput(format!("{path} is a directory")));
        }
        if buf.is_empty() || offset >= found.size {
            return Ok(0);
        }
        let cluster_size = self.bpb.cluster_size() as u64;
        let mut pos = 0u64;
        let mut copied = 0usize;
        for cluster in self.chain(found.start_cluster)? {
            let cluster_start = pos;
            let cluster_end = pos + cluster_size;
            pos = cluster_end;
            if cluster_end <= offset {
                continue;
            }
            let within = offset.saturating_sub(cluster_start) as usize;
            let available = (cluster_size as usize) - within;
            let remaining_file = (found.size - offset) as usize;
            let take = available
                .min(buf.len() - copied)
                .min(remaining_file.saturating_sub(copied));
            if take == 0 {
                break;
            }
            self.device.read_at(
                self.bpb.cluster_offset(cluster) + within as u64,
                &mut buf[copied..copied + take],
            )?;
            copied += take;
            if copied == buf.len() {
                break;
            }
        }
        Ok(copied)
    }

    fn write_file(&self, path: &str, offset: u64, buf: &[u8]) -> Result<usize> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let found = match self.resolve(path) {
            Ok(found) => found,
            Err(Error::NotFound(_)) => {
                self.create_file(path)?;
                self.resolve(path)?
            }
            Err(other) => return Err(other),
        };
        if found.is_dir {
            return Err(Error::InvalidInput(format!("{path} is a directory")));
        }
        let cluster_size = self.bpb.cluster_size() as u64;
        let end = offset
            .checked_add(buf.len() as u64)
            .ok_or_else(|| Error::InvalidInput("file offset overflow".to_string()))?;
        let needed_clusters = end.div_ceil(cluster_size).max(1) as u32;
        let mut chain = if found.start_cluster >= 2 {
            self.chain(found.start_cluster)?
        } else {
            Vec::new()
        };
        while chain.len() < needed_clusters as usize {
            let cluster = self.allocate_cluster()?;
            match chain.last() {
                Some(last) => self.set_fat_entry(*last, cluster)?,
                None => self.write_entry_start(found.entry_offset, cluster)?,
            }
            chain.push(cluster);
        }
        let mut written = 0usize;
        let mut remaining = buf;
        let mut absolute = offset;
        while !remaining.is_empty() {
            let index = (absolute / cluster_size) as usize;
            let within = (absolute % cluster_size) as usize;
            let cluster = *chain
                .get(index)
                .ok_or_else(|| Error::Corrupt("cluster chain too short".to_string()))?;
            let take = remaining.len().min(cluster_size as usize - within);
            self.device.write_at(
                self.bpb.cluster_offset(cluster) + within as u64,
                &remaining[..take],
            )?;
            written += take;
            absolute += take as u64;
            remaining = &remaining[take..];
        }
        if end > found.size {
            let size = u32::try_from(end)
                .map_err(|_| Error::InvalidInput("file too large for FAT32".to_string()))?;
            self.write_entry_size(found.entry_offset, size)?;
        }
        Ok(written)
    }

    fn create_file(&self, path: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        if self.resolve(path).is_ok() {
            return Err(Error::InvalidInput(format!("{path} already exists")));
        }
        let (parent, name) = self.parent_and_name(path)?;
        let dir = self.read_dir_data(&parent)?;
        let existing = self.directory_entries(&dir)?;
        let (short, needs_lfn) = make_short_name(&name, &existing)?;
        let lfn_units: Vec<u16> = name.encode_utf16().collect();
        let lfn_count = if needs_lfn {
            lfn_units.len().div_ceil(13)
        } else {
            0
        };
        let slot = self.find_free_slots(&dir, lfn_count + 1)?;
        let checksum = lfn_checksum(&short);
        let per_cluster = (self.bpb.cluster_size() / 32) as usize;
        for i in 0..lfn_count {
            let seq = (lfn_count - i) as u8;
            let mut entry = [0xFFu8; 32];
            entry[0] = if i == 0 { seq | 0x40 } else { seq };
            entry[11] = ATTR_LFN;
            entry[12] = 0;
            entry[13] = checksum;
            entry[26] = 0;
            entry[27] = 0;
            let chunk_start = (lfn_count - 1 - i) * 13;
            let chunk = &lfn_units[chunk_start.min(lfn_units.len())..];
            let positions = [1usize, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
            for (n, pos) in positions.iter().enumerate() {
                let unit = chunk.get(n).copied().unwrap_or(0xFFFF);
                entry[*pos..*pos + 2].copy_from_slice(&unit.to_le_bytes());
            }
            let offset = dir.entry_offset(slot + i, per_cluster);
            self.device.write_at(offset, &entry)?;
        }
        let mut short_entry = [0u8; 32];
        short_entry[0..11].copy_from_slice(&short);
        short_entry[11] = ATTR_ARCHIVE;
        let offset = dir.entry_offset(slot + lfn_count, per_cluster);
        self.device.write_at(offset, &short_entry)?;
        Ok(())
    }

    fn remove_file(&self, path: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let found = self.resolve(path)?;
        if found.is_root || found.is_dir {
            return Err(Error::Unsupported(
                "directory removal is not supported".to_string(),
            ));
        }
        self.device.write_at(found.entry_offset, &[0xE5])?;
        self.free_chain(found.start_cluster)?;
        Ok(())
    }

    fn statfs(&self) -> Result<FsStats> {
        let cluster_bytes = self.bpb.cluster_size() as u64;
        let mut free = 0u64;
        for cluster in 2..self.cluster_count() + 2 {
            if self.get_fat_entry(cluster)? == 0 {
                free += 1;
            }
        }
        Ok(FsStats {
            total_bytes: self.bpb.total_bytes(),
            free_bytes: free * cluster_bytes,
            cluster_size: self.bpb.cluster_size(),
        })
    }

    fn sync(&self) -> Result<()> {
        self.device.flush()
    }

    fn unmount(&self) -> Result<()> {
        self.sync()
    }
}

fn read_bpb(device: &dyn BlockDevice) -> Result<Bpb> {
    let mut boot = [0u8; 512];
    device.read_at(0, &mut boot)?;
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
    let reserved = u16::from_le_bytes([boot[14], boot[15]]) as u32;
    let num_fats = boot[16] as u32;
    let root_entries = u16::from_le_bytes([boot[17], boot[18]]) as u32;
    if reserved == 0 || num_fats == 0 || num_fats > 4 {
        return Err(Error::Corrupt("invalid BPB".to_string()));
    }
    let total16 = u16::from_le_bytes([boot[19], boot[20]]) as u64;
    let total32 = u32::from_le_bytes([boot[32], boot[33], boot[34], boot[35]]) as u64;
    let total_sectors = if total16 != 0 { total16 } else { total32 };
    if total_sectors == 0 {
        return Err(Error::Corrupt("zero total sectors".to_string()));
    }
    let fat16 = u16::from_le_bytes([boot[22], boot[23]]) as u32;
    let fat32 = u32::from_le_bytes([boot[36], boot[37], boot[38], boot[39]]);
    let fat_sectors = if fat16 != 0 { fat16 } else { fat32 };
    if fat_sectors == 0 {
        return Err(Error::Corrupt("zero FAT size".to_string()));
    }
    let root_cluster = u32::from_le_bytes([boot[44], boot[45], boot[46], boot[47]]);
    let root_dir_sectors = (root_entries as u64 * 32).div_ceil(bytes_per_sector as u64);
    let data_start = reserved as u64 + num_fats as u64 * fat_sectors as u64 + root_dir_sectors;
    if data_start >= total_sectors {
        return Err(Error::Corrupt("BPB geometry overflows device".to_string()));
    }
    let clusters = ((total_sectors - data_start) / sectors_per_cluster as u64) as u32;
    let fs_type = if clusters < 4085 {
        FatType::Fat12
    } else if clusters < 65525 {
        FatType::Fat16
    } else {
        FatType::Fat32
    };
    if fs_type == FatType::Fat32 && root_cluster < 2 {
        return Err(Error::Corrupt("invalid FAT32 root cluster".to_string()));
    }
    let label_offset = if fs_type == FatType::Fat32 {
        0x47
    } else {
        0x2B
    };
    let boot_sig = if fs_type == FatType::Fat32 {
        0x42
    } else {
        0x26
    };
    let label = if boot[boot_sig] == 0x29 {
        String::from_utf8_lossy(&boot[label_offset..label_offset + 11])
            .trim()
            .to_string()
    } else {
        String::new()
    };
    let bpb = Bpb {
        bytes_per_sector,
        sectors_per_cluster,
        reserved,
        num_fats,
        root_entries,
        fat_sectors,
        total_sectors,
        root_cluster,
        fs_type,
        label,
    };
    let device_sectors = device.geometry().capacity / bytes_per_sector as u64;
    if bpb.total_sectors > device_sectors {
        return Err(Error::Corrupt("filesystem larger than device".to_string()));
    }
    Ok(bpb)
}

fn make_short_name(name: &str, existing: &[Found]) -> Result<([u8; 11], bool)> {
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return Err(Error::InvalidInput("invalid file name length".to_string()));
    }
    if name
        .chars()
        .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
    {
        return Err(Error::InvalidInput("illegal character in name".to_string()));
    }
    let (base_raw, ext_raw) = match name.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() => (base, ext),
        _ => (name, ""),
    };
    let sanitize = |s: &str, max: usize| -> String {
        s.chars()
            .map(|c| {
                let up = c.to_ascii_uppercase();
                if up.is_ascii_alphanumeric() || "$%'-_@~`!(){}^#&".contains(up) {
                    up
                } else {
                    '_'
                }
            })
            .take(max)
            .collect::<String>()
    };
    let base = sanitize(base_raw, 8);
    let ext = sanitize(ext_raw, 3);
    let base = if base.is_empty() {
        "_".to_string()
    } else {
        base
    };
    let mut short = [b' '; 11];
    for (i, b) in base.bytes().take(8).enumerate() {
        short[i] = b;
    }
    for (i, b) in ext.bytes().take(3).enumerate() {
        short[8 + i] = b;
    }
    let rendered = |short: &[u8; 11]| -> String {
        let base: String = short[0..8]
            .iter()
            .take_while(|b| **b != b' ')
            .map(|b| *b as char)
            .collect();
        let ext: String = short[8..11]
            .iter()
            .take_while(|b| **b != b' ')
            .map(|b| *b as char)
            .collect();
        if ext.is_empty() {
            base
        } else {
            format!("{base}.{ext}")
        }
    };
    let lossy = rendered(&short) != name.to_ascii_uppercase() && rendered(&short) != name;
    if !lossy
        && !existing
            .iter()
            .any(|e| eq_ignore_case(&e.name, &rendered(&short)))
    {
        return Ok((short, false));
    }
    for n in 1..=9u32 {
        let mut candidate = short;
        let suffix = format!("~{n}");
        let keep = 8usize.saturating_sub(suffix.len());
        for b in candidate[0..8].iter_mut() {
            *b = b' ';
        }
        for (i, b) in base.bytes().take(keep).enumerate() {
            candidate[i] = b;
        }
        for (i, b) in suffix.bytes().enumerate() {
            let pos = keep + i;
            if pos < 8 {
                candidate[pos] = b;
            }
        }
        let rendered_candidate = rendered(&candidate);
        if !existing
            .iter()
            .any(|e| eq_ignore_case(&e.name, &rendered_candidate))
        {
            return Ok((candidate, true));
        }
    }
    Err(Error::Unsupported(
        "could not generate a unique short name".to_string(),
    ))
}

fn lfn_checksum(short: &[u8; 11]) -> u8 {
    let mut sum = 0u8;
    for b in short {
        sum = sum.rotate_right(1).wrapping_add(*b);
    }
    sum
}

fn put_u16(buf: &mut [u8], offset: usize, value: u16) {
    buf[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(buf: &mut [u8], offset: usize, value: u32) {
    buf[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn format_fat32(device: &dyn BlockDevice, options: &FormatOptions) -> Result<FormatReport> {
    let bps: u32 = 512;
    let sector_count = device.geometry().capacity / bps as u64;
    if sector_count < 70_000 {
        return Err(Error::TooSmall);
    }
    let sectors_per_cluster = if sector_count < 1_000_000 {
        1
    } else if sector_count < 16_000_000 {
        8
    } else {
        32
    };
    let reserved: u32 = 32;
    let num_fats: u32 = 2;
    // Monotonic fixed point: grow the FAT until it can describe every cluster.
    let mut fat_sectors: u32 = 0;
    let mut clusters: u32;
    loop {
        let data = sector_count - reserved as u64 - num_fats as u64 * fat_sectors as u64;
        clusters = (data / sectors_per_cluster as u64) as u32;
        let needed = (((clusters as u64 + 2) * 4).div_ceil(bps as u64)) as u32;
        if needed <= fat_sectors {
            break;
        }
        fat_sectors = needed;
        if fat_sectors > u32::MAX / 2 {
            return Err(Error::TooSmall);
        }
    }
    if clusters < 65_525 {
        return Err(Error::TooSmall);
    }
    if fat_sectors == 0 {
        return Err(Error::TooSmall);
    }
    let total_sectors = sector_count;
    if total_sectors > u32::MAX as u64 {
        return Err(Error::Unsupported("volume exceeds FAT32 limit".to_string()));
    }
    let mut boot = vec![0u8; bps as usize];
    boot[0] = 0xEB;
    boot[1] = 0x58;
    boot[2] = 0x90;
    boot[3..11].copy_from_slice(b"UNIMOUNT");
    put_u16(&mut boot, 11, bps as u16);
    boot[13] = sectors_per_cluster as u8;
    put_u16(&mut boot, 14, reserved as u16);
    boot[16] = num_fats as u8;
    put_u16(&mut boot, 17, 0);
    put_u16(&mut boot, 19, 0);
    boot[21] = 0xF8;
    put_u16(&mut boot, 22, 0);
    put_u16(&mut boot, 24, 32);
    put_u16(&mut boot, 26, 64);
    put_u32(&mut boot, 28, 0);
    put_u32(&mut boot, 32, total_sectors as u32);
    put_u32(&mut boot, 36, fat_sectors);
    put_u16(&mut boot, 40, 0);
    put_u16(&mut boot, 42, 0);
    put_u32(&mut boot, 44, 2);
    put_u16(&mut boot, 48, 1);
    put_u16(&mut boot, 50, 6);
    boot[64] = 0x80;
    boot[66] = 0x29;
    let volume_id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0x554E_494D);
    put_u32(&mut boot, 67, volume_id);
    let label = normalise_label(&options.label);
    boot[71..82].copy_from_slice(&label);
    boot[82..90].copy_from_slice(b"FAT32   ");
    boot[510] = 0x55;
    boot[511] = 0xAA;
    device.write_at(0, &boot)?;
    device.write_at(6 * bps as u64, &boot)?;
    let mut fsinfo = vec![0u8; bps as usize];
    put_u32(&mut fsinfo, 0, 0x4161_5252);
    put_u32(&mut fsinfo, 484, 0x6141_7272);
    put_u32(&mut fsinfo, 488, clusters.saturating_sub(1));
    put_u32(&mut fsinfo, 492, 3);
    put_u32(&mut fsinfo, 508, 0xAA55_0000);
    device.write_at(bps as u64, &fsinfo)?;
    device.write_at(7 * bps as u64, &fsinfo)?;
    let fat_bytes = fat_sectors as u64 * bps as u64;
    let zeros = vec![0u8; 1024 * 1024];
    let mut written = 0u64;
    while written < fat_bytes {
        let take = (fat_bytes - written).min(zeros.len() as u64) as usize;
        device.write_at(reserved as u64 * bps as u64 + written, &zeros[..take])?;
        device.write_at(
            reserved as u64 * bps as u64 + fat_bytes + written,
            &zeros[..take],
        )?;
        written += take as u64;
    }
    let fat_start = reserved as u64 * bps as u64;
    let mut first = vec![0u8; bps as usize];
    put_u32(&mut first, 0, 0x0FFF_FFF8);
    put_u32(&mut first, 4, 0x0FFF_FFFF);
    put_u32(&mut first, 8, 0x0FFF_FFFF);
    device.write_at(fat_start, &first)?;
    device.write_at(fat_start + fat_bytes, &first)?;
    let zero_cluster = vec![0u8; (sectors_per_cluster * bps) as usize];
    device.write_at(fat_start + 2 * fat_bytes, &zero_cluster)?;
    device.flush()?;
    let parsed = read_bpb(device)?;
    let expected_label = String::from_utf8_lossy(&label).trim().to_string();
    if parsed.fs_type != FatType::Fat32 || parsed.label != expected_label {
        return Err(Error::Corrupt("format verification failed".to_string()));
    }
    Ok(FormatReport {
        fs: FsId::Fat,
        total_bytes: parsed.total_bytes(),
        cluster_size: parsed.cluster_size(),
        verified: true,
    })
}

fn normalise_label(label: &str) -> [u8; 11] {
    let mut out = [b' '; 11];
    for (i, b) in label
        .chars()
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == ' ')
        .take(11)
        .enumerate()
    {
        out[i] = b as u8;
    }
    out
}
