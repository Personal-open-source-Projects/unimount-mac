//! NFSv3 loopback provider.
//!
//! Serves a mounted [`Session`] as a local NFS export so macOS can mount it with the
//! built-in `mount_nfs` and Finder can read and write it. This is how FUSE-T works,
//! but needs no third-party install, kext or system extension.
//!
//! NFS addresses files by 64-bit id; the drivers are path-based, so this adapter keeps
//! an id <-> path table that lives as long as the server.

mod serve;

pub use serve::{serve, volume_dir_name, ServeOptions};

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use nfsserve::nfs::{
    fattr3, fileid3, filename3, ftype3, nfspath3, nfsstat3, nfstime3, sattr3, set_size3, specdata3,
};
use nfsserve::vfs::{DirEntry, NFSFileSystem, ReadDirResult, VFSCapabilities};
use unimount_core::Session;
use unimount_types::{Error, Metadata};

const ROOT_ID: fileid3 = 1;

pub struct NfsVolume {
    session: Arc<Session>,
    read_only: bool,
    uid: u32,
    gid: u32,
    // shortcut: drivers expose no timestamps yet, so every item reports the mount time;
    // add times to `Metadata` when Finder dates matter.
    mounted_at: nfstime3,
    ids: Mutex<Ids>,
    /// The last component of the mount path, which macOS shows as the volume name.
    volume_name: String,
}

#[derive(Default)]
struct Ids {
    paths: HashMap<fileid3, String>,
    by_path: HashMap<String, fileid3>,
    next: fileid3,
}

impl Ids {
    fn id_for(&mut self, path: &str) -> fileid3 {
        if let Some(id) = self.by_path.get(path) {
            return *id;
        }
        let id = self.next;
        self.next += 1;
        self.paths.insert(id, path.to_string());
        self.by_path.insert(path.to_string(), id);
        id
    }

    fn forget(&mut self, path: &str) {
        let prefix = format!("{path}/");
        self.by_path
            .retain(|p, _| p != path && !p.starts_with(&prefix));
        self.paths
            .retain(|_, p| p != path && !p.starts_with(&prefix));
    }

    /// Keeps ids stable across a rename, including everything below a moved directory.
    fn rename(&mut self, from: &str, to: &str) {
        self.forget(to);
        let prefix = format!("{from}/");
        for path in self.paths.values_mut() {
            if path == from {
                *path = to.to_string();
            } else if let Some(rest) = path.strip_prefix(&prefix) {
                *path = format!("{to}/{rest}");
            }
        }
        self.by_path = self.paths.iter().map(|(id, p)| (p.clone(), *id)).collect();
    }
}

impl NfsVolume {
    /// `uid`/`gid` own every item, so the mounting user may write anywhere on the volume.
    pub fn new(
        session: Arc<Session>,
        read_only: bool,
        uid: u32,
        gid: u32,
        volume_name: &str,
    ) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut ids = Ids {
            next: ROOT_ID,
            ..Ids::default()
        };
        ids.id_for("");
        Self {
            session,
            read_only,
            uid,
            gid,
            mounted_at: nfstime3 {
                seconds: u32::try_from(now).unwrap_or(u32::MAX),
                nseconds: 0,
            },
            ids: Mutex::new(ids),
            volume_name: volume_name.to_string(),
        }
    }

    fn ids(&self) -> Result<std::sync::MutexGuard<'_, Ids>, nfsstat3> {
        self.ids.lock().map_err(|_| nfsstat3::NFS3ERR_SERVERFAULT)
    }

    fn path(&self, id: fileid3) -> Result<String, nfsstat3> {
        self.ids()?
            .paths
            .get(&id)
            .cloned()
            .ok_or(nfsstat3::NFS3ERR_STALE)
    }

    fn id(&self, path: &str) -> Result<fileid3, nfsstat3> {
        Ok(self.ids()?.id_for(path))
    }

    fn child(&self, dirid: fileid3, name: &filename3) -> Result<String, nfsstat3> {
        let dir = self.path(dirid)?;
        let name = std::str::from_utf8(&name.0).map_err(|_| nfsstat3::NFS3ERR_INVAL)?;
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains('/')
            || name.contains('\0')
        {
            return Err(nfsstat3::NFS3ERR_INVAL);
        }
        Ok(if dir.is_empty() {
            name.to_string()
        } else {
            format!("{dir}/{name}")
        })
    }

    fn attr(&self, id: fileid3, meta: &Metadata) -> fattr3 {
        fattr3 {
            ftype: if meta.is_dir {
                ftype3::NF3DIR
            } else {
                ftype3::NF3REG
            },
            mode: if meta.is_dir { 0o755 } else { 0o644 },
            nlink: if meta.is_dir { 2 } else { 1 },
            uid: self.uid,
            gid: self.gid,
            size: meta.size,
            used: meta.size,
            rdev: specdata3::default(),
            fsid: 0x554d_4e54, // "UMNT"
            fileid: id,
            atime: self.mounted_at,
            mtime: self.mounted_at,
            ctime: self.mounted_at,
        }
    }

    fn stat(&self, id: fileid3) -> Result<fattr3, nfsstat3> {
        let path = self.path(id)?;
        let meta = self.session.metadata(&path).map_err(nfs_error)?;
        Ok(self.attr(id, &meta))
    }
}

fn nfs_error(err: Error) -> nfsstat3 {
    match err {
        Error::NotFound(_) => nfsstat3::NFS3ERR_NOENT,
        Error::ReadOnly => nfsstat3::NFS3ERR_ROFS,
        Error::Exists(_) => nfsstat3::NFS3ERR_EXIST,
        Error::NotEmpty(_) => nfsstat3::NFS3ERR_NOTEMPTY,
        Error::NoSpace => nfsstat3::NFS3ERR_NOSPC,
        Error::InvalidInput(_) => nfsstat3::NFS3ERR_INVAL,
        Error::Unsupported(_) => nfsstat3::NFS3ERR_NOTSUPP,
        Error::Io(_) | Error::Corrupt(_) | Error::TooSmall | Error::Dirty(_) => {
            nfsstat3::NFS3ERR_IO
        }
    }
}

#[async_trait]
impl NFSFileSystem for NfsVolume {
    fn capabilities(&self) -> VFSCapabilities {
        if self.read_only {
            VFSCapabilities::ReadOnly
        } else {
            VFSCapabilities::ReadWrite
        }
    }

    fn root_dir(&self) -> fileid3 {
        ROOT_ID
    }

    /// Only MOUNT resolves a path, the one below the export: `/<volume name>`
    /// (or `/`) names the root, and nothing else is exported.
    async fn path_to_id(&self, path: &[u8]) -> Result<fileid3, nfsstat3> {
        match path.strip_prefix(b"/").unwrap_or(path) {
            b"" => Ok(ROOT_ID),
            name if name == self.volume_name.as_bytes() => Ok(ROOT_ID),
            _ => Err(nfsstat3::NFS3ERR_NOENT),
        }
    }

    async fn lookup(&self, dirid: fileid3, filename: &filename3) -> Result<fileid3, nfsstat3> {
        match filename.0.as_slice() {
            b"." => return Ok(dirid),
            b".." => {
                let dir = self.path(dirid)?;
                let parent = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
                return self.id(parent);
            }
            _ => {}
        }
        let path = self.child(dirid, filename)?;
        self.session.metadata(&path).map_err(nfs_error)?;
        self.id(&path)
    }

    async fn getattr(&self, id: fileid3) -> Result<fattr3, nfsstat3> {
        self.stat(id)
    }

    async fn setattr(&self, id: fileid3, setattr: sattr3) -> Result<fattr3, nfsstat3> {
        if let set_size3::size(len) = setattr.size {
            let path = self.path(id)?;
            self.session.set_len(&path, len).map_err(nfs_error)?;
        }
        // Mode, owner and times have no NTFS/FAT equivalent here; accepting them keeps
        // Finder's copy (which always sets them) from failing.
        self.stat(id)
    }

    async fn read(
        &self,
        id: fileid3,
        offset: u64,
        count: u32,
    ) -> Result<(Vec<u8>, bool), nfsstat3> {
        let path = self.path(id)?;
        let meta = self.session.metadata(&path).map_err(nfs_error)?;
        if meta.is_dir {
            return Err(nfsstat3::NFS3ERR_ISDIR);
        }
        let want = meta.size.saturating_sub(offset).min(u64::from(count));
        let mut buf = vec![0u8; usize::try_from(want).map_err(|_| nfsstat3::NFS3ERR_INVAL)?];
        let n = if buf.is_empty() {
            0
        } else {
            self.session
                .read_file(&path, offset, &mut buf)
                .map_err(nfs_error)?
        };
        buf.truncate(n);
        Ok((buf, offset.saturating_add(n as u64) >= meta.size))
    }

    async fn write(&self, id: fileid3, offset: u64, data: &[u8]) -> Result<fattr3, nfsstat3> {
        let path = self.path(id)?;
        self.session
            .write_file(&path, offset, data)
            .map_err(nfs_error)?;
        self.stat(id)
    }

    async fn create(
        &self,
        dirid: fileid3,
        filename: &filename3,
        attr: sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        let path = self.child(dirid, filename)?;
        // UNCHECKED create opens an existing file; GUARDED was already refused upstream.
        match self.session.create_file(&path) {
            Ok(()) | Err(Error::Exists(_)) => {}
            Err(err) => return Err(nfs_error(err)),
        }
        let id = self.id(&path)?;
        Ok((id, self.setattr(id, attr).await?))
    }

    async fn create_exclusive(
        &self,
        dirid: fileid3,
        filename: &filename3,
    ) -> Result<fileid3, nfsstat3> {
        let path = self.child(dirid, filename)?;
        self.session.create_file(&path).map_err(nfs_error)?;
        self.id(&path)
    }

    async fn mkdir(
        &self,
        dirid: fileid3,
        dirname: &filename3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        let path = self.child(dirid, dirname)?;
        self.session.create_dir(&path).map_err(nfs_error)?;
        let id = self.id(&path)?;
        Ok((id, self.stat(id)?))
    }

    async fn remove(&self, dirid: fileid3, filename: &filename3) -> Result<(), nfsstat3> {
        let path = self.child(dirid, filename)?;
        let meta = self.session.metadata(&path).map_err(nfs_error)?;
        if meta.is_dir {
            self.session.remove_dir(&path)
        } else {
            self.session.remove_file(&path)
        }
        .map_err(nfs_error)?;
        self.ids()?.forget(&path);
        Ok(())
    }

    async fn rename(
        &self,
        from_dirid: fileid3,
        from_filename: &filename3,
        to_dirid: fileid3,
        to_filename: &filename3,
    ) -> Result<(), nfsstat3> {
        let from = self.child(from_dirid, from_filename)?;
        let to = self.child(to_dirid, to_filename)?;
        self.session.rename(&from, &to).map_err(nfs_error)?;
        self.ids()?.rename(&from, &to);
        Ok(())
    }

    async fn readdir(
        &self,
        dirid: fileid3,
        start_after: fileid3,
        max_entries: usize,
    ) -> Result<ReadDirResult, nfsstat3> {
        let dir = self.path(dirid)?;
        let listing = self.session.list(&dir).map_err(nfs_error)?;
        let mut entries = Vec::with_capacity(listing.len());
        for entry in listing {
            let path = if dir.is_empty() {
                entry.name.clone()
            } else {
                format!("{dir}/{}", entry.name)
            };
            let id = self.id(&path)?;
            let meta = Metadata {
                is_dir: entry.is_dir,
                size: entry.size,
            };
            entries.push(DirEntry {
                fileid: id,
                name: entry.name.into_bytes().into(),
                attr: self.attr(id, &meta),
            });
        }
        let start = if start_after == 0 {
            0
        } else {
            entries
                .iter()
                .position(|e| e.fileid == start_after)
                .map(|i| i + 1)
                .ok_or(nfsstat3::NFS3ERR_BAD_COOKIE)?
        };
        let end = start.saturating_add(max_entries).min(entries.len());
        let done = end == entries.len();
        Ok(ReadDirResult {
            entries: entries.drain(start..end).collect(),
            end: done,
        })
    }

    async fn symlink(
        &self,
        _: fileid3,
        _: &filename3,
        _: &nfspath3,
        _: &sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        Err(nfsstat3::NFS3ERR_NOTSUPP)
    }

    async fn readlink(&self, _: fileid3) -> Result<nfspath3, nfsstat3> {
        Err(nfsstat3::NFS3ERR_NOTSUPP)
    }
}
