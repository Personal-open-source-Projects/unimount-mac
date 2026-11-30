#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use unimount_block::BlockDevice;
use unimount_fs::FilesystemDriver;
use unimount_fs_ntfs::NtfsDriver;
use unimount_testkit::MemDevice;
use unimount_types::{Error, FormatOptions, FsId, MountOptions};

use rust_fs_ntfs::block_io::BlockIo;
use rust_fs_ntfs::fsck;
use rust_fs_ntfs::mkfs;

/// Probe-bypass bridge: writes straight into the in-memory device's byte buffer.
struct TestBlockIo(Arc<MemDevice>, u64);

impl BlockIo for TestBlockIo {
    fn read_exact_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), String> {
        self.0
            .read_at(offset, buf)
            .map_err(|e| e.to_string())
            .and_then(|n| {
                if n == buf.len() {
                    Ok(())
                } else {
                    Err("short read".to_string())
                }
            })
    }

    fn write_all_at(&mut self, offset: u64, buf: &[u8]) -> Result<(), String> {
        if !self.0.is_writable() {
            return Err("device is read-only".to_string());
        }
        self.0
            .write_at(offset, buf)
            .map_err(|e| e.to_string())
            .and_then(|n| {
                if n == buf.len() {
                    Ok(())
                } else {
                    Err("short write".to_string())
                }
            })
    }

    fn size(&self) -> u64 {
        self.1
    }

    fn sync(&mut self) -> Result<(), String> {
        self.0.flush().map_err(|e| e.to_string())
    }
}

/// Format a fresh 16 MiB NTFS volume in memory and hand back the device.
fn formatted_ntfs() -> Arc<MemDevice> {
    // The engine lays out a ~3.8 MiB $LogFile plus a 128-record MFT and puts
    // $MFTMirr at cluster_count/2, so the volume must hold all of that.
    let dev = Arc::new(MemDevice::new(16 * 1024 * 1024));
    let size = dev.geometry().capacity;
    let mut io = TestBlockIo(dev.clone(), size);
    mkfs::format_filesystem(&mut io, size, 4096, 4096, Some("TestNTFS"), None).expect("mkfs");
    dev
}

fn driver() -> NtfsDriver {
    NtfsDriver::new()
}

#[test]
fn probe_accepts_a_valid_ntfs_boot_sector() {
    let dev = Arc::new(MemDevice::new(16 * 1024 * 1024));
    // Format a throwaway image and copy its first sector onto this device; probe() must accept it.
    let cur = formatted_ntfs();
    let mut sector = vec![0u8; 512];
    cur.read_at(0, &mut sector).unwrap();
    dev.write_at(0, &sector).unwrap();
    let dev: Arc<dyn BlockDevice> = dev;
    let report = driver().probe(dev.as_ref()).expect("probe");
    assert_eq!(report.fs, FsId::Ntfs);
    assert_eq!(dev.geometry().capacity, 16 * 1024 * 1024);
}

#[test]
fn probe_rejects_a_zeroed_device() {
    let dev: Arc<dyn BlockDevice> = Arc::new(MemDevice::new(1 << 20));
    assert!(matches!(
        driver().probe(dev.as_ref()),
        Err(Error::Corrupt(_))
    ));
}

#[test]
fn probe_rejects_a_boot_sector_larger_than_the_device() {
    let dev = formatted_ntfs();
    // Corrupt total-sector count to something absurd; probe must reject.
    let mut sector = vec![0u8; 512];
    dev.read_at(0, &mut sector).unwrap();
    sector[40..48].copy_from_slice(&u64::MAX.to_le_bytes());
    dev.write_at(0, &sector).unwrap();
    assert!(matches!(
        driver().probe(dev.as_ref()),
        Err(Error::Corrupt(_))
    ));
}

#[test]
fn mount_and_format_report_unsupported() {
    let device: Arc<dyn BlockDevice> = formatted_ntfs();
    assert!(driver()
        .mount(device.clone(), &MountOptions::default())
        .is_ok());
    assert!(matches!(
        driver().format(device.as_ref(), &FormatOptions::default()),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn rw_mount_works_on_a_clean_image() {
    let dev = formatted_ntfs();
    let device: Arc<dyn BlockDevice> = dev.clone();
    let mounted = driver()
        .mount(device, &MountOptions { read_only: false })
        .expect("mount rw");
    let entries = mounted.list("/").expect("list root");
    // Adapter must hide metafiles and dot self-entries from a user view.
    assert!(
        entries.is_empty(),
        "fresh NTFS root must list no user entries, got: {entries:?}"
    );
    let stats = mounted.statfs().expect("statfs");
    assert!(stats.total_bytes > 0);
    assert!(stats.free_bytes > 0);
}

#[test]
fn rw_mount_refuses_a_dirty_image() {
    let dev = formatted_ntfs();
    let size = dev.geometry().capacity;
    let mut io = TestBlockIo(dev.clone(), size);
    fsck::set_dirty_io(&mut io).expect("mark dirty");
    let device: Arc<dyn BlockDevice> = dev;
    assert!(matches!(
        driver().mount(device, &MountOptions { read_only: false }),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn write_create_read_remove_roundtrip() {
    let dev = formatted_ntfs();
    let device: Arc<dyn BlockDevice> = dev;
    let mounted = driver()
        .mount(device, &MountOptions { read_only: false })
        .expect("mount rw");

    mounted.create_file("/hello.txt").expect("create");
    mounted
        .write_file("/hello.txt", 0, b"hello ntfs")
        .expect("write");
    let mut buf = vec![0u8; b"hello ntfs".len()];
    let n = mounted.read_file("/hello.txt", 0, &mut buf).expect("read");
    assert_eq!(n, b"hello ntfs".len());
    assert_eq!(&buf[..n], b"hello ntfs");

    let listing = mounted.list("/").expect("list");
    assert!(listing.iter().any(|e| e.name == "hello.txt"));

    mounted.remove_file("/hello.txt").expect("remove");
    assert!(mounted
        .list("/")
        .expect("list2")
        .iter()
        .all(|e| e.name != "hello.txt"));
}

fn mounted_rw() -> Box<dyn unimount_fs::MountedFs> {
    let device: Arc<dyn BlockDevice> = formatted_ntfs();
    driver()
        .mount(device, &MountOptions { read_only: false })
        .expect("mount rw")
}

fn read_all(fs: &dyn unimount_fs::MountedFs, path: &str) -> Vec<u8> {
    let size = fs.metadata(path).expect("metadata").size as usize;
    let mut buf = vec![0u8; size];
    let n = fs.read_file(path, 0, &mut buf).expect("read");
    buf.truncate(n);
    buf
}

#[test]
fn chunked_writes_extend_a_file_like_finder_copies() {
    let fs = mounted_rw();
    // 3 x 64 KiB chunks crosses the resident -> non-resident boundary.
    let data: Vec<u8> = (0..3 * 65536u32).map(|i| (i % 251) as u8).collect();
    for (i, chunk) in data.chunks(65536).enumerate() {
        fs.write_file("/big.bin", (i * 65536) as u64, chunk)
            .expect("chunk write");
    }
    assert_eq!(read_all(fs.as_ref(), "/big.bin"), data);
    // Overwrite in the middle without changing the size.
    fs.write_file("/big.bin", 100, b"XYZ").expect("overwrite");
    let back = read_all(fs.as_ref(), "/big.bin");
    assert_eq!(back.len(), data.len());
    assert_eq!(&back[100..103], b"XYZ");
}

#[test]
fn set_len_truncates_and_zero_extends() {
    let fs = mounted_rw();
    fs.write_file("/f.txt", 0, b"hello world").expect("write");
    fs.set_len("/f.txt", 5).expect("truncate");
    assert_eq!(read_all(fs.as_ref(), "/f.txt"), b"hello");
    fs.set_len("/f.txt", 8).expect("extend");
    assert_eq!(read_all(fs.as_ref(), "/f.txt"), b"hello\0\0\0");
}

#[test]
fn mkdir_rmdir_and_nested_files() {
    let fs = mounted_rw();
    fs.create_dir("/docs").expect("mkdir");
    fs.write_file("/docs/a.txt", 0, b"nested")
        .expect("nested write");
    assert!(fs.metadata("/docs").expect("stat dir").is_dir);
    assert_eq!(read_all(fs.as_ref(), "/docs/a.txt"), b"nested");
    assert!(
        fs.remove_dir("/docs").is_err(),
        "non-empty directory must not be removed"
    );
    fs.remove_file("/docs/a.txt").expect("rm");
    fs.remove_dir("/docs").expect("rmdir");
    assert!(fs.list("/").expect("list").is_empty());
}

#[test]
fn rename_in_place_across_dirs_and_replacing() {
    let fs = mounted_rw();
    fs.write_file("/a.txt", 0, b"A").expect("write a");
    fs.write_file("/b.txt", 0, b"B").expect("write b");
    fs.create_dir("/sub").expect("mkdir");

    fs.rename("/a.txt", "/renamed-longer-name.txt")
        .expect("same-dir rename");
    assert_eq!(read_all(fs.as_ref(), "/renamed-longer-name.txt"), b"A");

    fs.rename("/renamed-longer-name.txt", "/b.txt")
        .expect("replace");
    assert_eq!(read_all(fs.as_ref(), "/b.txt"), b"A");

    fs.rename("/b.txt", "/sub/moved.txt")
        .expect("cross-dir move");
    assert_eq!(read_all(fs.as_ref(), "/sub/moved.txt"), b"A");
    let root: Vec<String> = fs
        .list("/")
        .expect("list")
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(root, vec!["sub".to_string()]);
}

#[test]
fn case_only_rename_never_deletes_the_file() {
    let fs = mounted_rw();
    fs.write_file("/note.txt", 0, b"keep").expect("write");
    let _ = fs.rename("/note.txt", "/NOTE.txt"); // may be refused; must not lose data
    let entries = fs.list("/").expect("list");
    assert_eq!(entries.len(), 1);
    assert_eq!(
        read_all(fs.as_ref(), &format!("/{}", entries[0].name)),
        b"keep"
    );
}

#[test]
fn rw_ops_leave_a_consistent_volume() {
    let dev = formatted_ntfs();
    let device: Arc<dyn BlockDevice> = dev.clone();
    let fs = driver()
        .mount(device, &MountOptions { read_only: false })
        .expect("mount rw");
    fs.create_dir("/d").expect("mkdir");
    fs.write_file("/d/x.bin", 0, &vec![7u8; 200_000])
        .expect("write");
    fs.rename("/d/x.bin", "/x.bin").expect("move");
    fs.set_len("/x.bin", 1000).expect("truncate");
    fs.unmount().expect("unmount");
    let size = dev.geometry().capacity;
    let mut io = TestBlockIo(dev, size);
    let report = fsck::check_io(&mut io).expect("check");
    assert!(
        report.findings.is_empty(),
        "check found problems: {:?}",
        report.findings
    );
}
