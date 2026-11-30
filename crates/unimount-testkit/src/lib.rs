//! Deterministic in-memory block device for tests.

use std::sync::Mutex;

use unimount_block::{BlockDevice, Geometry};
use unimount_types::{Error, Result};

/// In-memory device. Cheap to clone-free share via `Arc`.
pub struct MemDevice {
    data: Mutex<Vec<u8>>,
    sector_size: u32,
    writable: bool,
}

impl MemDevice {
    pub fn new(size: u64) -> Self {
        assert!(size > 0, "device size must be positive");
        Self {
            data: Mutex::new(vec![0u8; size as usize]),
            sector_size: 512,
            writable: true,
        }
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        assert!(!bytes.is_empty(), "device needs data");
        Self {
            data: Mutex::new(bytes),
            sector_size: 512,
            writable: true,
        }
    }

    pub fn read_only(size: u64) -> Self {
        let mut dev = Self::new(size);
        dev.writable = false;
        dev
    }

    pub fn snapshot(&self) -> Vec<u8> {
        self.data.lock().map(|d| d.clone()).unwrap_or_default()
    }
}

impl BlockDevice for MemDevice {
    fn geometry(&self) -> Geometry {
        let capacity = self.data.lock().map(|d| d.len() as u64).unwrap_or(0);
        Geometry {
            sector_size: self.sector_size,
            capacity,
        }
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let data = self
            .data
            .lock()
            .map_err(|_| Error::Io("device lock poisoned".to_string()))?;
        let start = usize::try_from(offset)
            .map_err(|_| Error::InvalidInput("offset too large".to_string()))?;
        let end = start
            .checked_add(buf.len())
            .ok_or_else(|| Error::InvalidInput("offset overflow".to_string()))?;
        if end > data.len() {
            return Err(Error::InvalidInput("read outside device".to_string()));
        }
        buf.copy_from_slice(&data[start..end]);
        Ok(buf.len())
    }

    fn write_at(&self, offset: u64, buf: &[u8]) -> Result<usize> {
        if !self.writable {
            return Err(Error::ReadOnly);
        }
        let mut data = self
            .data
            .lock()
            .map_err(|_| Error::Io("device lock poisoned".to_string()))?;
        let start = usize::try_from(offset)
            .map_err(|_| Error::InvalidInput("offset too large".to_string()))?;
        let end = start
            .checked_add(buf.len())
            .ok_or_else(|| Error::InvalidInput("offset overflow".to_string()))?;
        if end > data.len() {
            return Err(Error::InvalidInput("write outside device".to_string()));
        }
        data[start..end].copy_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&self) -> Result<()> {
        Ok(())
    }

    fn is_writable(&self) -> bool {
        self.writable
    }
}
