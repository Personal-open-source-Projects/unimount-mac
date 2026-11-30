#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use unimount_fs::{FilesystemDriver, MountedFs};
use unimount_fs_fat::FatDriver;
use unimount_testkit::MemDevice;
use unimount_types::{Error, FormatOptions, FsId, MountOptions};

const MB: u64 = 1024 * 1024;

fn format_options(label: &str) -> FormatOptions {
    FormatOptions {
        fs: FsId::Fat,
        label: label.to_string(),
        quick: true,
        force: true,
    }
}

fn formatted(size: u64) -> (Arc<MemDevice>, Box<dyn MountedFs>) {
    let dev = Arc::new(MemDevice::new(size));
    FatDriver
        .format(dev.as_ref(), &format_options("TESTVOL"))
        .expect("format");
    let fs = FatDriver
        .mount(dev.clone(), &MountOptions { read_only: false })
        .expect("mount");
    (dev, fs)
}

#[test]
fn format_produces_a_probeable_fat32_volume() {
    let dev = MemDevice::new(64 * MB);
    let report = FatDriver
        .format(&dev, &format_options("BACKUP"))
        .expect("format");
    assert_eq!(report.fs, FsId::Fat);
    assert!(report.verified);
    assert_eq!(report.cluster_size, 512);

    let probe = FatDriver.probe(&dev).expect("probe");
    assert_eq!(probe.fs, FsId::Fat);
    assert_eq!(probe.label.as_deref(), Some("BACKUP"));
    assert!(probe.notes[0].contains("FAT32"));
}

#[test]
fn format_rejects_devices_too_small_for_fat32() {
    let dev = MemDevice::new(8 * MB);
    let err = FatDriver
        .format(&dev, &format_options("SMALL"))
        .expect_err("should refuse");
    assert!(matches!(err, Error::TooSmall));
}

#[test]
fn format_refuses_a_read_only_device() {
    let dev = MemDevice::read_only(64 * MB);
    let err = FatDriver
        .format(&dev, &format_options("RO"))
        .expect_err("should refuse");
    assert!(matches!(err, Error::ReadOnly));
}

#[test]
fn mount_writes_and_reads_a_file_spanning_multiple_clusters() {
    let (_dev, fs) = formatted(64 * MB);
    let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    fs.create_file("DATA.BIN").expect("create");
    let written = fs.write_file("DATA.BIN", 0, &data).expect("write");
    assert_eq!(written, data.len());

    let meta = fs.metadata("DATA.BIN").expect("metadata");
    assert_eq!(meta.size, data.len() as u64);

    let mut out = vec![0u8; data.len()];
    let read = fs.read_file("DATA.BIN", 0, &mut out).expect("read");
    assert_eq!(read, data.len());
    assert_eq!(out, data);
}

#[test]
fn long_names_round_trip_through_lfn_entries() {
    let (_dev, fs) = formatted(64 * MB);
    let name = "Quarterly Report 2026.txt";
    fs.create_file(name).expect("create long name");
    fs.write_file(name, 0, b"hello").expect("write");

    let entries = fs.list("").expect("list");
    assert!(entries.iter().any(|e| e.name == name));
    assert_eq!(fs.metadata(name).expect("metadata").size, 5);
}

#[test]
fn data_survives_unmount_and_remount() {
    let (dev, fs) = formatted(64 * MB);
    fs.create_file("KEEP.TXT").expect("create");
    fs.write_file("KEEP.TXT", 0, b"persisted").expect("write");
    fs.sync().expect("sync");
    fs.unmount().expect("unmount");

    let fs = FatDriver
        .mount(dev.clone(), &MountOptions { read_only: true })
        .expect("remount");
    let mut buf = [0u8; 9];
    let read = fs.read_file("KEEP.TXT", 0, &mut buf).expect("read");
    assert_eq!(read, 9);
    assert_eq!(&buf, b"persisted");
    // read-only mount must reject writes
    assert!(matches!(
        fs.write_file("KEEP.TXT", 0, b"x"),
        Err(Error::ReadOnly)
    ));
}

#[test]
fn remove_file_reclaims_clusters() {
    let (_dev, fs) = formatted(64 * MB);
    let before = fs.statfs().expect("statfs").free_bytes;
    fs.create_file("BIG.BIN").expect("create");
    fs.write_file("BIG.BIN", 0, &vec![0xAA; 200_000])
        .expect("write");
    let during = fs.statfs().expect("statfs").free_bytes;
    assert!(during < before);
    fs.remove_file("BIG.BIN").expect("remove");
    let after = fs.statfs().expect("statfs").free_bytes;
    assert_eq!(after, before);
    assert!(fs.list("").expect("list").is_empty());
}

#[test]
fn create_refuses_duplicates_and_illegal_names() {
    let (_dev, fs) = formatted(64 * MB);
    fs.create_file("A.TXT").expect("create");
    assert!(fs.create_file("a.txt").is_err());
    assert!(fs.create_file("bad/name.txt").is_err());
}

#[test]
fn paths_cannot_escape_the_volume() {
    let (_dev, fs) = formatted(64 * MB);
    assert!(matches!(
        fs.read_file("../../etc/passwd", 0, &mut [0u8; 8]),
        Err(Error::InvalidInput(_))
    ));
}

#[test]
fn probe_rejects_garbage_and_truncated_boot_sectors() {
    let dev = MemDevice::new(64 * MB);
    assert!(FatDriver.probe(&dev).is_err());

    let mut bytes = vec![0u8; 4096];
    bytes[510] = 0x55;
    bytes[511] = 0xAA;
    let dev = MemDevice::from_bytes(bytes);
    assert!(FatDriver.probe(&dev).is_err());
}
