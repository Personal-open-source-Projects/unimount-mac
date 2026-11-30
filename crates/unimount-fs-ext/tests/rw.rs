#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;

use rust_fs_ext4::features::FsFlavor;
use rust_fs_ext4::Filesystem;
use unimount_block::{BlockDevice, Geometry};
use unimount_fs::{FilesystemDriver, MountedFs};
use unimount_fs_ext::ExtDriver;
use unimount_testkit::MemDevice;
use unimount_types::{Error, FsId, MountOptions};

const SIZE: u64 = 32 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

/// Engine-side view of a device, used only to format, inspect and verify.
struct EngineDev(Arc<dyn BlockDevice>);

fn engine_err(e: Error) -> rust_fs_ext4::Error {
    rust_fs_ext4::Error::Io(std::io::Error::other(e.to_string()))
}

impl rust_fs_ext4::block_io::BlockDevice for EngineDev {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> rust_fs_ext4::Result<()> {
        self.0.read_at(offset, buf).map(|_| ()).map_err(engine_err)
    }
    fn size_bytes(&self) -> u64 {
        self.0.geometry().capacity
    }
    fn write_at(&self, offset: u64, buf: &[u8]) -> rust_fs_ext4::Result<()> {
        self.0.write_at(offset, buf).map(|_| ()).map_err(engine_err)
    }
    fn is_writable(&self) -> bool {
        true
    }
}

fn engine(dev: &Arc<MemDevice>) -> Filesystem {
    Filesystem::mount(Arc::new(EngineDev(dev.clone()))).expect("engine mount")
}

fn formatted_with(flavor: FsFlavor, size: u64, block_size: u32) -> Arc<MemDevice> {
    let dev = Arc::new(MemDevice::new(size));
    rust_fs_ext4::mkfs::format_filesystem_with_flavor(
        &EngineDev(dev.clone()),
        Some("LinuxData"),
        None,
        size,
        block_size,
        flavor,
    )
    .expect("mkfs");
    dev
}

/// A volume made by Linux's own `mke2fs` (several block groups, resize
/// inode, reserved descriptor blocks), when `UNIMOUNT_MKE2FS` names one.
fn mke2fs_formatted(fs_type: &str, size: u64) -> Option<Arc<MemDevice>> {
    let tool = std::env::var_os("UNIMOUNT_MKE2FS")?;
    let path = std::env::temp_dir().join(format!(
        "unimount-mke2fs-{}-{fs_type}.img",
        std::process::id()
    ));
    let out = std::process::Command::new(tool)
        .args(["-q", "-F", "-t", fs_type, "-b", "1024", "-L", "LinuxData"])
        .arg(&path)
        .arg(format!("{}k", size / 1024))
        .output()
        .expect("run mke2fs");
    assert!(out.status.success(), "mke2fs: {out:?}");
    let bytes = std::fs::read(&path).expect("read image");
    let _ = std::fs::remove_file(&path);
    Some(Arc::new(MemDevice::from_bytes(bytes)))
}

fn formatted(flavor: FsFlavor) -> Arc<MemDevice> {
    formatted_with(flavor, SIZE, 4096)
}

fn mount_on(device: Arc<dyn BlockDevice>, read_only: bool) -> Box<dyn MountedFs> {
    ExtDriver::new()
        .mount(device, &MountOptions { read_only })
        .expect("mount")
}

fn mount(dev: &Arc<MemDevice>, read_only: bool) -> Box<dyn MountedFs> {
    mount_on(dev.clone(), read_only)
}

fn read_all(fs: &dyn MountedFs, path: &str) -> Vec<u8> {
    let mut buf = vec![0u8; fs.metadata(path).expect("stat").size as usize];
    let n = fs.read_file(path, 0, &mut buf).expect("read");
    buf.truncate(n);
    buf
}

fn pattern(len: usize, seed: u32) -> Vec<u8> {
    (0..len as u32)
        .map(|i| (i.wrapping_mul(31).wrapping_add(seed) % 251) as u8)
        .collect()
}

/// Linux's own checker over the image, when `UNIMOUNT_E2FSCK` names an
/// `e2fsck` binary (the evaluation run sets it; e2fsprogs is not a dependency).
fn e2fsck_clean(bytes: &[u8]) {
    static RUN: AtomicUsize = AtomicUsize::new(0);
    let Some(tool) = std::env::var_os("UNIMOUNT_E2FSCK") else {
        return;
    };
    let path = std::env::temp_dir().join(format!(
        "unimount-e2fsck-{}-{}.img",
        std::process::id(),
        RUN.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, bytes).expect("write image");
    let out = std::process::Command::new(tool)
        .arg("-fn")
        .arg(&path)
        .output()
        .expect("run e2fsck");
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "e2fsck found problems:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The engine's structural check, plus e2fsck when available.
fn assert_consistent(dev: &Arc<MemDevice>) {
    let fs = engine(dev);
    let report = rust_fs_ext4::verify::verify(&fs).expect("verify");
    assert!(report.is_clean(), "verify found problems: {report:?}");
    drop(fs);
    e2fsck_clean(&dev.snapshot());
}

fn free_bytes(dev: &Arc<MemDevice>) -> u64 {
    let fs = mount(dev, true);
    fs.statfs().expect("statfs").free_bytes
}

#[test]
fn probe_accepts_ext_and_rejects_zeroes() {
    let dev = formatted(FsFlavor::Ext4);
    assert_eq!(
        ExtDriver::new().probe(dev.as_ref()).expect("probe").fs,
        FsId::Ext
    );
    let blank = MemDevice::new(1 << 20);
    assert!(matches!(
        ExtDriver::new().probe(&blank),
        Err(Error::Corrupt(_))
    ));
}

fn exercise(flavor: FsFlavor) {
    let dev = formatted(flavor);
    let fs = mount(&dev, false);
    assert_eq!(fs.label(), Some("LinuxData"));

    // Finder-style chunked copy into a new folder.
    fs.create_dir("/Photos").expect("mkdir");
    let data = pattern(300_000, 0);
    for (i, chunk) in data.chunks(64 * 1024).enumerate() {
        fs.write_file("/Photos/pic.raw", (i * 64 * 1024) as u64, chunk)
            .expect("write");
    }
    assert_eq!(read_all(fs.as_ref(), "/Photos/pic.raw"), data);

    fs.write_file("/notes.txt", 0, b"hello linux")
        .expect("small write");
    fs.set_len("/notes.txt", 5).expect("truncate");
    assert_eq!(read_all(fs.as_ref(), "/notes.txt"), b"hello");
    fs.set_len("/notes.txt", 8).expect("grow");
    assert_eq!(read_all(fs.as_ref(), "/notes.txt"), b"hello\0\0\0");

    fs.rename("/notes.txt", "/Photos/notes-renamed.txt")
        .expect("move");
    fs.write_file("/old.txt", 0, b"old").expect("write old");
    fs.rename("/Photos/notes-renamed.txt", "/old.txt")
        .expect("replace");
    assert_eq!(read_all(fs.as_ref(), "/old.txt"), b"hello\0\0\0");

    assert!(matches!(fs.remove_dir("/Photos"), Err(Error::NotEmpty(_))));
    assert!(matches!(fs.create_file("/old.txt"), Err(Error::Exists(_))));
    assert!(matches!(fs.metadata("/missing"), Err(Error::NotFound(_))));

    let root: Vec<String> = fs
        .list("/")
        .expect("list")
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert!(
        root.contains(&"Photos".to_string()) && root.contains(&"old.txt".to_string()),
        "{root:?}"
    );
    assert!(fs.statfs().expect("statfs").free_bytes > 0);
    fs.unmount().expect("unmount");

    // Everything survives a remount, and the volume is consistent.
    let again = mount(&dev, true);
    assert_eq!(read_all(again.as_ref(), "/Photos/pic.raw"), data);
    drop(again);
    assert_consistent(&dev);
}

#[test]
fn ext4_read_write_roundtrip() {
    exercise(FsFlavor::Ext4);
}

#[test]
fn ext3_journaled_read_write_roundtrip() {
    exercise(FsFlavor::Ext3);
}

#[test]
fn ext2_read_write_roundtrip() {
    exercise(FsFlavor::Ext2);
}

/// ext2/ext3 files are block-mapped. With 1 KiB blocks a multi-MiB file needs
/// the double-indirect tier (from 268 KiB); on a `mke2fs` volume a 20 MiB file
/// also spans three 8 MiB block groups. Every phase must leave a consistent
/// volume, and freeing everything must give back every block.
fn large_block_mapped_file(dev: Arc<MemDevice>, file_len: u64) {
    let initial_free = free_bytes(&dev);
    let data = pattern(file_len as usize, 7);
    {
        let fs = mount(&dev, false);
        for (i, chunk) in data.chunks(256 * 1024).enumerate() {
            fs.write_file("/big.bin", (i * 256 * 1024) as u64, chunk)
                .expect("chunked write");
        }
        assert_eq!(read_all(fs.as_ref(), "/big.bin"), data);
        assert!(fs.statfs().expect("statfs").free_bytes < initial_free - file_len);
        fs.unmount().expect("unmount");
    }
    assert_consistent(&dev);

    let mut expected = data.clone();
    {
        let fs = mount(&dev, false);
        // Overwrite across a tier boundary (block 268 starts double-indirect).
        let patch = pattern(100_000, 99);
        let at = 260 * 1024 + 17;
        fs.write_file("/big.bin", at as u64, &patch)
            .expect("overwrite");
        expected[at..at + patch.len()].copy_from_slice(&patch);
        // A sparse write past EOF leaves a hole that reads as zeros.
        let far = file_len as usize + 2 * MIB as usize + 5;
        fs.write_file("/big.bin", far as u64, b"tail")
            .expect("sparse");
        expected.resize(far, 0);
        expected.extend_from_slice(b"tail");
        assert_eq!(read_all(fs.as_ref(), "/big.bin"), expected);
        fs.unmount().expect("unmount");
    }
    assert_consistent(&dev);

    {
        let fs = mount(&dev, false);
        fs.set_len("/big.bin", 5000).expect("shrink");
        assert_eq!(read_all(fs.as_ref(), "/big.bin"), expected[..5000]);
        // The cut-off tail must not reappear when the file grows again.
        fs.set_len("/big.bin", 9000).expect("grow");
        let mut grown = expected[..5000].to_vec();
        grown.resize(9000, 0);
        assert_eq!(read_all(fs.as_ref(), "/big.bin"), grown);
        fs.unmount().expect("unmount");
    }
    assert_consistent(&dev);

    {
        let fs = mount(&dev, false);
        fs.set_len("/big.bin", 0).expect("truncate to zero");
        fs.write_file("/big.bin", 0, &data[..file_len as usize / 2])
            .expect("rewrite");
        fs.remove_file("/big.bin").expect("delete");
        fs.unmount().expect("unmount");
    }
    assert_consistent(&dev);
    assert_eq!(
        free_bytes(&dev),
        initial_free,
        "every block returned after delete"
    );
}

// The engine's mkfs makes one block group for ext2/ext3: 8 MiB at 1 KiB blocks.
#[test]
fn ext3_large_file_spans_indirect_tiers() {
    large_block_mapped_file(formatted_with(FsFlavor::Ext3, 8 * MIB, 1024), 5 * MIB);
}

#[test]
fn ext2_large_file_spans_indirect_tiers() {
    large_block_mapped_file(formatted_with(FsFlavor::Ext2, 8 * MIB, 1024), 6 * MIB);
}

#[test]
fn mke2fs_volumes_large_file_spans_groups() {
    for fs_type in ["ext2", "ext3"] {
        if let Some(dev) = mke2fs_formatted(fs_type, 48 * MIB) {
            large_block_mapped_file(dev, 20 * MIB);
        }
    }
}

/// One byte at 3 GiB reaches the triple-indirect tier and needs `large_file`,
/// which mkfs now sets; without the feature the write is refused untouched.
#[test]
fn triple_indirect_offset_and_large_file_feature() {
    let dev = formatted_with(FsFlavor::Ext2, 8 * MIB, 1024);
    let initial_free = free_bytes(&dev);
    let far = 3 * 1024 * MIB;
    {
        let fs = mount(&dev, false);
        fs.write_file("/sparse", far, b"Z").expect("write at 3 GiB");
        assert_eq!(fs.metadata("/sparse").expect("stat").size, far + 1);
        let mut probe = [9u8; 2];
        fs.read_file("/sparse", far - 1, &mut probe).expect("read");
        assert_eq!(probe, [0, b'Z']);
        fs.unmount().expect("unmount");
    }
    assert_consistent(&dev);
    {
        let fs = mount(&dev, false);
        fs.remove_file("/sparse").expect("delete");
        fs.unmount().expect("unmount");
    }
    assert_consistent(&dev);
    assert_eq!(free_bytes(&dev), initial_free);

    // Clear RO_COMPAT_LARGE_FILE (ext2 has no superblock checksum).
    let ro_compat = 1024 + 0x64;
    let mut word = [0u8; 4];
    dev.read_at(ro_compat, &mut word).unwrap();
    let cleared = u32::from_le_bytes(word) & !0x2;
    dev.write_at(ro_compat, &cleared.to_le_bytes()).unwrap();
    let fs = mount(&dev, false);
    assert!(matches!(
        fs.write_file("/sparse", far, b"Z"),
        Err(Error::Unsupported(_))
    ));
    fs.unmount().expect("unmount");
    assert_consistent(&dev);
}

/// Pointer slot `slot` of `path`'s single-indirect block, as a byte offset.
fn indirect_slot(dev: &Arc<MemDevice>, path: &str, slot: u64) -> (u64, Filesystem) {
    let fs = engine(dev);
    let inode = fs
        .stat_ino(fs.lookup_path_bytes(path.as_bytes()).unwrap())
        .unwrap();
    let single = u64::from(u32::from_le_bytes(inode.block[48..52].try_into().unwrap()));
    assert_ne!(single, 0, "fixture needs a single-indirect block");
    let bs = u64::from(fs.sb.block_size());
    (single * bs + slot * 4, fs)
}

fn without_superblock(bytes: &[u8]) -> Vec<u8> {
    let mut copy = bytes.to_vec();
    copy[1024..2048].fill(0);
    copy
}

/// A damaged block map must make every operation fail before it writes a
/// single block: the drive is left exactly as it was (bar the clean/dirty
/// state in the superblock).
#[test]
fn damaged_block_map_is_refused_without_touching_the_drive() {
    let dev = formatted(FsFlavor::Ext3);
    {
        let fs = mount(&dev, false);
        fs.write_file("/victim", 0, &pattern(100_000, 3))
            .expect("write");
        fs.write_file("/other", 0, &pattern(50_000, 4))
            .expect("write");
        fs.unmount().expect("unmount");
    }
    let (slot0, eng) = indirect_slot(&dev, "/victim", 0);
    let inode_table = eng.groups[0].inode_table;
    let blocks = eng.sb.blocks_count;
    let other_ino = eng.lookup_path_bytes(b"/other").unwrap();
    let other_block = u64::from(u32::from_le_bytes(
        eng.stat_ino(other_ino).unwrap().block[0..4]
            .try_into()
            .unwrap(),
    ));
    drop(eng);
    let pristine = dev.snapshot();

    let free_block = blocks - 2; // never allocated on this mostly empty volume
    let damage: [(&str, u64); 4] = [
        ("points into the inode table", inode_table),
        ("points past the end of the volume", blocks + 5),
        ("points at a free block", free_block),
        ("points at another file's block", other_block),
    ];
    for (what, target) in damage {
        let dev = Arc::new(MemDevice::from_bytes(pristine.clone()));
        dev.write_at(slot0, &u32::try_from(target).unwrap().to_le_bytes())
            .unwrap();
        let before = dev.snapshot();
        let fs = mount(&dev, false);
        let write = fs.write_file("/victim", 12 * 4096, b"x");
        let shrink = fs.set_len("/victim", 0);
        let delete = fs.remove_file("/victim");
        fs.unmount().expect("unmount");
        if target == other_block {
            // In use and in range: indistinguishable from a real mapping until
            // freed, where the second owner shows up as a duplicate below.
            assert!(write.is_ok(), "{what}: in-place write");
            continue;
        }
        for (op, result) in [
            ("write", write.map(|_| ())),
            ("shrink", shrink),
            ("delete", delete),
        ] {
            assert!(
                matches!(result, Err(Error::Corrupt(_))),
                "{what}: {op} gave {result:?}"
            );
        }
        assert!(
            without_superblock(&before) == without_superblock(&dev.snapshot()),
            "{what}: the drive changed"
        );
    }

    // Two slots naming one block: freeing it twice would corrupt the counts.
    let dev = Arc::new(MemDevice::from_bytes(pristine));
    let mut first = [0u8; 4];
    dev.read_at(slot0, &mut first).unwrap();
    dev.write_at(slot0 + 4, &first).unwrap();
    let before = dev.snapshot();
    let fs = mount(&dev, false);
    assert!(matches!(fs.remove_file("/victim"), Err(Error::Corrupt(_))));
    assert!(matches!(fs.set_len("/victim", 0), Err(Error::Corrupt(_))));
    fs.unmount().expect("unmount");
    assert!(without_superblock(&before) == without_superblock(&dev.snapshot()));
}

/// A drive that stops taking writes after `budget` of them: an unplug or
/// power cut mid-operation.
struct Unplugged {
    inner: Arc<MemDevice>,
    budget: AtomicI64,
}

impl BlockDevice for Unplugged {
    fn geometry(&self) -> Geometry {
        self.inner.geometry()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> unimount_types::Result<usize> {
        self.inner.read_at(offset, buf)
    }
    fn write_at(&self, offset: u64, buf: &[u8]) -> unimount_types::Result<usize> {
        if self.budget.fetch_sub(1, Ordering::SeqCst) <= 0 {
            return Err(Error::Io("unplugged".to_string()));
        }
        self.inner.write_at(offset, buf)
    }
    fn flush(&self) -> unimount_types::Result<()> {
        if self.budget.load(Ordering::SeqCst) <= 0 {
            return Err(Error::Io("unplugged".to_string()));
        }
        self.inner.flush()
    }
    fn is_writable(&self) -> bool {
        true
    }
}

/// Cuts the power after every possible number of device writes during `op`,
/// then mounts again like the next Linux or UniMount mount would (replaying
/// the journal). Each time the volume must be consistent and `/f` must hold
/// its old or its new content, never a mix.
fn unplug_sweep(op: impl Fn(&dyn MountedFs) -> unimount_types::Result<()>, new: Option<Vec<u8>>) {
    let base = formatted_with(FsFlavor::Ext3, 16 * MIB, 4096);
    let old = pattern(100_000, 11);
    {
        let fs = mount(&base, false);
        fs.write_file("/f", 0, &old).expect("setup");
        fs.unmount().expect("unmount");
    }
    let pristine = base.snapshot();

    let total = {
        let dev = Arc::new(MemDevice::from_bytes(pristine.clone()));
        let counting = Arc::new(Unplugged {
            inner: dev,
            budget: AtomicI64::new(i64::MAX),
        });
        let fs = mount_on(counting.clone(), false);
        op(fs.as_ref()).expect("op without unplug");
        fs.sync().expect("sync");
        drop(fs);
        i64::MAX - counting.budget.load(Ordering::SeqCst)
    };
    assert!(total > 2, "op wrote nothing");

    for budget in 0..=total {
        let dev = Arc::new(MemDevice::from_bytes(pristine.clone()));
        let failing = Arc::new(Unplugged {
            inner: dev.clone(),
            budget: AtomicI64::new(budget),
        });
        let fs = mount_on(failing, false);
        let _ = op(fs.as_ref());
        drop(fs); // no clean unmount: the drive is gone

        let fs = mount(&dev, false); // replays the journal
        let content = match fs.metadata("/f") {
            Ok(_) => Some(read_all(fs.as_ref(), "/f")),
            Err(Error::NotFound(_)) => None,
            Err(e) => panic!("after unplug at write {budget}: {e:?}"),
        };
        fs.unmount().expect("unmount after replay");
        assert!(
            content.as_deref() == Some(&old[..]) || content == new,
            "unplug at write {budget}/{total}: /f is neither old nor new"
        );
        assert_consistent(&dev);
    }
}

#[test]
fn ext3_unplug_during_overwrite_and_extend_is_all_or_nothing() {
    let patch = pattern(150_000, 12);
    let mut new = pattern(100_000, 11);
    new.resize(40_000, 0);
    new.extend_from_slice(&patch);
    unplug_sweep(
        move |fs| fs.write_file("/f", 40_000, &patch).map(|_| ()),
        Some(new),
    );
}

#[test]
fn ext3_unplug_during_shrink_is_all_or_nothing() {
    let new = pattern(100_000, 11)[..3000].to_vec();
    unplug_sweep(|fs| fs.set_len("/f", 3000), Some(new));
}

#[test]
fn ext3_unplug_during_delete_is_all_or_nothing() {
    unplug_sweep(|fs| fs.remove_file("/f"), None);
}

/// Filling the drive fails with "no space", leaves it consistent, and
/// deleting the file gives every block back.
#[test]
fn full_drive_fails_cleanly_and_recovers_space() {
    for flavor in [FsFlavor::Ext3, FsFlavor::Ext4] {
        let dev = formatted_with(flavor, 16 * MIB, 4096);
        let initial_free = free_bytes(&dev);
        let chunk = pattern(MIB as usize, 5);
        let fs = mount(&dev, false);
        let mut written = 0u64;
        let err = loop {
            match fs.write_file("/fill", written, &chunk) {
                Ok(n) => written += n as u64,
                Err(e) => break e,
            }
            assert!(written < 32 * MIB, "a 16 MiB drive took {written} bytes");
        };
        assert!(matches!(err, Error::NoSpace), "{flavor:?}: {err:?}");
        let size = fs.metadata("/fill").expect("stat").size;
        assert!(size >= written, "acknowledged bytes are kept");
        fs.unmount().expect("unmount");
        assert_consistent(&dev);

        let fs = mount(&dev, false);
        fs.remove_file("/fill").expect("delete");
        fs.unmount().expect("unmount");
        assert_consistent(&dev);
        assert_eq!(free_bytes(&dev), initial_free, "{flavor:?}");
    }
}

/// A block-mapped folder spanning several blocks lists every entry.
#[test]
fn ext2_folder_with_many_entries_lists_fully() {
    let dev = formatted(FsFlavor::Ext2);
    let fs = mount(&dev, false);
    fs.create_dir("/many").expect("mkdir");
    for i in 0..300 {
        fs.create_file(&format!("/many/file-with-a-fairly-long-name-{i:04}"))
            .expect("create");
    }
    assert_eq!(fs.list("/many").expect("list").len(), 300);
    fs.unmount().expect("unmount");
    assert_consistent(&dev);
}

#[test]
fn new_items_inherit_the_parent_owner() {
    let dev = formatted(FsFlavor::Ext4);
    {
        // A Linux user's drive: the root folder belongs to uid 1000.
        let engine = engine(&dev);
        engine.apply_chown("/", 1000, 1000).expect("chown root");
        engine.finish().expect("finish");
    }
    let fs = mount(&dev, false);
    fs.write_file("/from-mac.txt", 0, b"x").expect("write");
    fs.create_dir("/MacFolder").expect("mkdir");
    fs.unmount().expect("unmount");

    let engine = engine(&dev);
    for path in ["/from-mac.txt", "/MacFolder"] {
        let inode = engine
            .stat_ino(engine.lookup_path_bytes(path.as_bytes()).expect("lookup"))
            .expect("stat");
        assert_eq!((inode.uid, inode.gid), (1000, 1000), "{path}");
    }
}

#[test]
fn read_only_mount_refuses_writes() {
    let dev = formatted(FsFlavor::Ext4);
    let before = dev.snapshot();
    let fs = mount(&dev, true);
    assert!(matches!(fs.write_file("/x", 0, b"x"), Err(Error::ReadOnly)));
    assert!(matches!(fs.create_dir("/d"), Err(Error::ReadOnly)));
    assert!(matches!(fs.set_len("/x", 0), Err(Error::ReadOnly)));
    fs.unmount().expect("unmount");
    assert!(
        before == dev.snapshot(),
        "a read-only mount wrote to the drive"
    );
}

#[test]
fn hostile_paths_are_rejected() {
    let dev = formatted(FsFlavor::Ext4);
    let fs = mount(&dev, false);
    assert!(matches!(
        fs.create_file("/../escape"),
        Err(Error::InvalidInput(_))
    ));
    assert!(matches!(fs.remove_dir("/"), Err(Error::InvalidInput(_))));
}

/// Free space reported during a session follows the writes, not the mount.
#[test]
fn free_space_is_live() {
    let dev = formatted(FsFlavor::Ext4);
    let fs = mount(&dev, false);
    let before = fs.statfs().expect("statfs").free_bytes;
    fs.write_file("/f", 0, &pattern(2 * MIB as usize, 1))
        .expect("write");
    let after = fs.statfs().expect("statfs").free_bytes;
    assert!(before - after >= 2 * MIB, "{before} -> {after}");
}
