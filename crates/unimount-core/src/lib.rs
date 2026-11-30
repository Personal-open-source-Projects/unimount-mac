//! Session orchestration: registry, mount lifecycle, and format safety.

use std::path::Path;
use std::sync::Arc;

use unimount_block::{BlockDevice, FileDevice};
use unimount_fs::{FilesystemDriver, MountedFs};
use unimount_fs_ext::ExtDriver;
use unimount_fs_fat::FatDriver;
use unimount_fs_ntfs::NtfsDriver;
use unimount_types::{
    CapabilitySet, DirEntry, Error, FormatOptions, FormatReport, FsId, FsStats, Metadata,
    MountOptions, ProbeReport, Result,
};

/// Driver registry. Order defines probe priority.
pub struct Backend {
    drivers: Vec<Box<dyn FilesystemDriver>>,
}

impl Default for Backend {
    fn default() -> Self {
        Self::new()
    }
}

impl Backend {
    pub fn new() -> Self {
        Self {
            drivers: vec![
                Box::new(FatDriver::new()),
                Box::new(NtfsDriver::new()),
                Box::new(ExtDriver::new()),
            ],
        }
    }

    pub fn drivers(&self) -> impl Iterator<Item = &dyn FilesystemDriver> {
        self.drivers.iter().map(|d| d.as_ref())
    }

    fn driver_for(&self, fs: FsId) -> Option<&dyn FilesystemDriver> {
        self.drivers
            .iter()
            .find(|d| d.id() == fs)
            .map(|d| d.as_ref())
    }

    pub fn open(&self, path: impl AsRef<Path>, writable: bool) -> Result<Arc<FileDevice>> {
        Ok(Arc::new(FileDevice::open(path, writable)?))
    }

    pub fn probe(&self, device: &dyn BlockDevice) -> Result<ProbeReport> {
        let mut last: Option<Error> = None;
        for driver in &self.drivers {
            match driver.probe(device) {
                Ok(report) => return Ok(report),
                Err(err) => last = Some(err),
            }
        }
        Err(last.unwrap_or_else(|| Error::Unsupported("unrecognised filesystem".to_string())))
    }

    pub fn mount(&self, path: impl AsRef<Path>, options: MountOptions) -> Result<Session> {
        let device = self.open(path, !options.read_only)?;
        let report = self.probe(device.as_ref())?;
        let driver = self
            .driver_for(report.fs)
            .ok_or_else(|| Error::Unsupported(format!("no driver for {}", report.fs)))?;
        let fs = driver.mount(device.clone(), &options)?;
        Ok(Session {
            device,
            fs,
            report,
            capabilities: driver.capabilities(),
        })
    }

    pub fn format(&self, path: impl AsRef<Path>, options: FormatOptions) -> Result<FormatReport> {
        let device = self.open(path, true)?;
        if let Ok(existing) = self.probe(device.as_ref()) {
            if !options.force {
                return Err(Error::Dirty(format!(
                    "{} already contains {}; pass force to overwrite",
                    existing.fs, existing.fs
                )));
            }
        }
        let driver = self
            .driver_for(options.fs)
            .ok_or_else(|| Error::Unsupported(format!("no driver for {}", options.fs)))?;
        if !driver.capabilities().format {
            return Err(Error::Unsupported(format!(
                "{} formatting is not implemented",
                options.fs
            )));
        }
        driver.format(device.as_ref(), &options)
    }

    /// Convenience for tests and embedders that already hold a device.
    pub fn mount_device(
        &self,
        device: Arc<dyn BlockDevice>,
        options: MountOptions,
    ) -> Result<Session> {
        let report = self.probe(device.as_ref())?;
        let driver = self
            .driver_for(report.fs)
            .ok_or_else(|| Error::Unsupported(format!("no driver for {}", report.fs)))?;
        let fs = driver.mount(device.clone(), &options)?;
        Ok(Session {
            device,
            fs,
            report,
            capabilities: driver.capabilities(),
        })
    }
}

/// A mounted volume plus its probe result.
pub struct Session {
    device: Arc<dyn BlockDevice>,
    fs: Box<dyn MountedFs>,
    report: ProbeReport,
    capabilities: CapabilitySet,
}

impl Session {
    pub fn report(&self) -> &ProbeReport {
        &self.report
    }

    pub fn capabilities(&self) -> CapabilitySet {
        self.capabilities
    }

    pub fn label(&self) -> Option<&str> {
        self.fs.label()
    }

    pub fn device(&self) -> &Arc<dyn BlockDevice> {
        &self.device
    }

    pub fn list(&self, path: &str) -> Result<Vec<DirEntry>> {
        self.fs.list(path)
    }

    pub fn metadata(&self, path: &str) -> Result<Metadata> {
        self.fs.metadata(path)
    }

    pub fn read_file(&self, path: &str, offset: u64, buf: &mut [u8]) -> Result<usize> {
        self.fs.read_file(path, offset, buf)
    }

    pub fn write_file(&self, path: &str, offset: u64, buf: &[u8]) -> Result<usize> {
        self.fs.write_file(path, offset, buf)
    }

    pub fn create_file(&self, path: &str) -> Result<()> {
        self.fs.create_file(path)
    }

    pub fn remove_file(&self, path: &str) -> Result<()> {
        self.fs.remove_file(path)
    }

    pub fn create_dir(&self, path: &str) -> Result<()> {
        self.fs.create_dir(path)
    }

    pub fn remove_dir(&self, path: &str) -> Result<()> {
        self.fs.remove_dir(path)
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.fs.rename(from, to)
    }

    pub fn set_len(&self, path: &str, len: u64) -> Result<()> {
        self.fs.set_len(path, len)
    }

    pub fn statfs(&self) -> Result<FsStats> {
        self.fs.statfs()
    }

    pub fn sync(&self) -> Result<()> {
        self.fs.sync()
    }

    /// Flush and release the session.
    pub fn unmount(self) -> Result<()> {
        self.fs.sync()?;
        self.fs.unmount()
    }
}
