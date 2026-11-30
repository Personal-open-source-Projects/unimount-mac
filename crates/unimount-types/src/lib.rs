//! Core value types shared by every layer. No I/O, no host types.

use std::fmt;

/// Result alias used across the backend.
pub type Result<T> = std::result::Result<T, Error>;

/// Filesystem identifiers understood by the backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FsId {
    Ntfs,
    Fat,
    Exfat,
    Ext,
    Btrfs,
}

impl FsId {
    /// Stable machine-readable name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ntfs => "ntfs",
            Self::Fat => "fat",
            Self::Exfat => "exfat",
            Self::Ext => "ext",
            Self::Btrfs => "btrfs",
        }
    }
}

impl fmt::Display for FsId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Backend error. Codes are part of the public contract (`docs/api-contracts.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Io(String),
    NotFound(String),
    InvalidInput(String),
    Corrupt(String),
    Unsupported(String),
    ReadOnly,
    TooSmall,
    Dirty(String),
    Exists(String),
    NotEmpty(String),
    NoSpace,
}

impl Error {
    /// Stable, machine-readable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "device.io",
            Self::NotFound(_) => "device.not_found",
            Self::InvalidInput(_) => "device.permission",
            Self::Corrupt(_) => "mount.corrupt",
            Self::Unsupported(_) => "mount.unsupported_feature",
            Self::ReadOnly => "io.read_only",
            Self::TooSmall => "format.too_small",
            Self::Dirty(_) => "probe.dirty",
            Self::Exists(_) => "io.exists",
            Self::NotEmpty(_) => "io.not_empty",
            Self::NoSpace => "io.quota_exceeded",
        }
    }

    /// Whether a retry is meaningful.
    pub fn retryable(&self) -> bool {
        matches!(self, Self::Io(_))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(m) => write!(f, "I/O error: {m}"),
            Self::NotFound(m) => write!(f, "not found: {m}"),
            Self::InvalidInput(m) => write!(f, "invalid input: {m}"),
            Self::Corrupt(m) => write!(f, "corrupt filesystem: {m}"),
            Self::Unsupported(m) => write!(f, "unsupported: {m}"),
            Self::ReadOnly => f.write_str("device is read-only"),
            Self::TooSmall => f.write_str("device is too small for this format"),
            Self::Dirty(m) => write!(f, "filesystem is dirty: {m}"),
            Self::Exists(m) => write!(f, "already exists: {m}"),
            Self::NotEmpty(m) => write!(f, "directory not empty: {m}"),
            Self::NoSpace => f.write_str("the drive is full"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// What a driver observed while probing a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReport {
    pub fs: FsId,
    pub label: Option<String>,
    pub dirty: bool,
    pub notes: Vec<String>,
}

/// Truthful capability metadata; only tested capabilities are advertised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilitySet {
    pub read: bool,
    pub write: bool,
    pub format: bool,
    pub crash_safe: bool,
    pub max_name_bytes: u16,
}

impl CapabilitySet {
    pub const READ_ONLY: Self = Self {
        read: true,
        write: false,
        format: false,
        crash_safe: true,
        max_name_bytes: 255,
    };
}

/// Mount request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MountOptions {
    pub read_only: bool,
}

impl Default for MountOptions {
    fn default() -> Self {
        // Safe default: never write for a plain mount.
        Self { read_only: true }
    }
}

/// Format request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatOptions {
    pub fs: FsId,
    pub label: String,
    pub quick: bool,
    /// Required to overwrite a device that already carries a known filesystem.
    pub force: bool,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            fs: FsId::Fat,
            label: "UNIMOUNT".to_string(),
            quick: true,
            force: false,
        }
    }
}

/// Result of a completed format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatReport {
    pub fs: FsId,
    pub total_bytes: u64,
    pub cluster_size: u32,
    pub verified: bool,
}

/// One directory entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Metadata for one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    pub is_dir: bool,
    pub size: u64,
}

/// Volume statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FsStats {
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub cluster_size: u32,
}
