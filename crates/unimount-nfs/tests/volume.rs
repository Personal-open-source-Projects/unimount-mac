#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Drives the NFS adapter the way the macOS NFS client does during a Finder copy,
//! against a freshly formatted in-memory NTFS volume.

use std::sync::Arc;

use nfsserve::nfs::{ftype3, nfsstat3, sattr3, set_size3};
use nfsserve::vfs::NFSFileSystem;
use rust_fs_ntfs::block_io::BlockIo;
use rust_fs_ntfs::mkfs;
use unimount_block::BlockDevice;
use unimount_core::Backend;
use unimount_nfs::NfsVolume;
use unimount_testkit::MemDevice;
use unimount_types::MountOptions;

struct Io(Arc<MemDevice>);

impl BlockIo for Io {
    fn read_exact_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), String> {
        self.0
            .read_at(offset, buf)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    fn write_all_at(&mut self, offset: u64, buf: &[u8]) -> Result<(), String> {
        self.0
            .write_at(offset, buf)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    fn size(&self) -> u64 {
        self.0.geometry().capacity
    }
    fn sync(&mut self) -> Result<(), String> {
        Ok(())
    }
}

fn volume(read_only: bool) -> NfsVolume {
    let dev = Arc::new(MemDevice::new(16 * 1024 * 1024));
    mkfs::format_filesystem(
        &mut Io(dev.clone()),
        16 * 1024 * 1024,
        4096,
        4096,
        Some("T"),
        None,
    )
    .expect("mkfs");
    let session = Backend::new()
        .mount_device(dev, MountOptions { read_only })
        .expect("mount");
    NfsVolume::new(Arc::new(session), read_only, 501, 20, "My Drive")
}

#[tokio::test]
async fn mount_path_carries_the_volume_name_and_nothing_else() {
    let fs = volume(false);
    let root = fs.root_dir();
    assert_eq!(fs.path_to_id(b"/My Drive").await.expect("named root"), root);
    assert_eq!(fs.path_to_id(b"/").await.expect("bare root"), root);
    for other in [&b"/Other"[..], b"/My Drive/sub", b"/My", b"/../My Drive"] {
        assert_eq!(
            err(fs.path_to_id(other).await),
            nfsstat3::NFS3ERR_NOENT as u32
        );
    }
}

/// `nfsstat3` has no `PartialEq`; compare wire codes instead.
fn err<T: std::fmt::Debug>(result: Result<T, nfsstat3>) -> u32 {
    result.expect_err("expected an NFS error") as u32
}

fn name(s: &str) -> nfsserve::nfs::filename3 {
    s.as_bytes().into()
}

#[tokio::test]
async fn finder_style_copy_roundtrip() {
    let fs = volume(false);
    let root = fs.root_dir();

    assert_eq!(
        err(fs.lookup(root, &name("photo.jpg")).await),
        nfsstat3::NFS3ERR_NOENT as u32
    );
    let (id, attr) = fs
        .create(root, &name("photo.jpg"), sattr3::default())
        .await
        .expect("create");
    assert!(matches!(attr.ftype, ftype3::NF3REG));
    assert_eq!((attr.uid, attr.gid), (501, 20));

    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 253) as u8).collect();
    for (i, chunk) in data.chunks(32 * 1024).enumerate() {
        fs.write(id, (i * 32 * 1024) as u64, chunk)
            .await
            .expect("write");
    }
    assert_eq!(
        fs.getattr(id).await.expect("getattr").size,
        data.len() as u64
    );
    assert_eq!(
        fs.lookup(root, &name("photo.jpg")).await.expect("lookup"),
        id
    );

    let (head, eof) = fs.read(id, 0, 1000).await.expect("read head");
    assert_eq!(head, data[..1000]);
    assert!(!eof);
    let (tail, eof) = fs.read(id, 199_000, 4096).await.expect("read tail");
    assert_eq!(tail, data[199_000..]);
    assert!(eof);
}

#[tokio::test]
async fn directories_rename_and_remove() {
    let fs = volume(false);
    let root = fs.root_dir();
    let (dir, attr) = fs.mkdir(root, &name("Folder")).await.expect("mkdir");
    assert!(matches!(attr.ftype, ftype3::NF3DIR));
    let (file, _) = fs
        .create(dir, &name("a.txt"), sattr3::default())
        .await
        .expect("create");
    fs.write(file, 0, b"hello").await.expect("write");

    assert_eq!(fs.lookup(dir, &name("..")).await.expect("dotdot"), root);
    assert_eq!(
        err(fs.remove(root, &name("Folder")).await),
        nfsstat3::NFS3ERR_NOTEMPTY as u32
    );

    // Same-directory rename keeps the file id valid.
    fs.rename(dir, &name("a.txt"), dir, &name("b-longer.txt"))
        .await
        .expect("rename");
    assert_eq!(
        fs.lookup(dir, &name("b-longer.txt")).await.expect("lookup"),
        file
    );
    assert_eq!(fs.read(file, 0, 10).await.expect("read").0, b"hello");

    // Move to the root, as Finder does when dragging out of a folder.
    fs.rename(dir, &name("b-longer.txt"), root, &name("b.txt"))
        .await
        .expect("move");
    assert_eq!(fs.read(file, 0, 10).await.expect("read moved").0, b"hello");

    let listing = fs.readdir(root, 0, 100).await.expect("readdir");
    let names: Vec<_> = listing
        .entries
        .iter()
        .map(|e| String::from_utf8_lossy(&e.name.0).into_owned())
        .collect();
    assert_eq!(names, vec!["b.txt", "Folder"]);
    assert!(listing.end);

    fs.remove(root, &name("b.txt")).await.expect("rm file");
    fs.remove(root, &name("Folder")).await.expect("rm dir");
    assert!(fs
        .readdir(root, 0, 100)
        .await
        .expect("readdir")
        .entries
        .is_empty());
    assert_eq!(err(fs.getattr(file).await), nfsstat3::NFS3ERR_STALE as u32);
}

#[tokio::test]
async fn readdir_pages_and_setattr_truncates() {
    let fs = volume(false);
    let root = fs.root_dir();
    for i in 0..5 {
        fs.create(root, &name(&format!("f{i}")), sattr3::default())
            .await
            .expect("create");
    }
    let first = fs.readdir(root, 0, 2).await.expect("page 1");
    assert_eq!(first.entries.len(), 2);
    assert!(!first.end);
    let rest = fs
        .readdir(root, first.entries[1].fileid, 10)
        .await
        .expect("page 2");
    assert_eq!(rest.entries.len(), 3);
    assert!(rest.end);

    let id = first.entries[0].fileid;
    fs.write(id, 0, b"0123456789").await.expect("write");
    let attr = sattr3 {
        size: set_size3::size(4),
        ..sattr3::default()
    };
    assert_eq!(fs.setattr(id, attr).await.expect("truncate").size, 4);
    assert_eq!(fs.read(id, 0, 100).await.expect("read").0, b"0123");
}

#[tokio::test]
async fn hostile_names_and_read_only_are_refused() {
    let fs = volume(false);
    let root = fs.root_dir();
    for bad in ["../escape", "a/b", "", "..", "nul\0"] {
        assert_eq!(
            err(fs.create(root, &name(bad), sattr3::default()).await),
            nfsstat3::NFS3ERR_INVAL as u32,
            "{bad:?} must be rejected"
        );
    }
    fs.create_exclusive(root, &name("x"))
        .await
        .expect("exclusive create");
    assert_eq!(
        err(fs.create_exclusive(root, &name("x")).await),
        nfsstat3::NFS3ERR_EXIST as u32
    );

    let ro = volume(true);
    assert_eq!(
        err(ro
            .create(ro.root_dir(), &name("x"), sattr3::default())
            .await),
        nfsstat3::NFS3ERR_ROFS as u32
    );
}
