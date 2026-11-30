#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use unimount_core::Backend;
use unimount_fs::{FilesystemDriver, MountedFs};
use unimount_fs_fat::FatDriver;
use unimount_testkit::MemDevice;
use unimount_types::{Error, FormatOptions, FsId, MountOptions};

#[test]
fn format_requires_force_on_an_existing_filesystem() {
    let dir = std::env::temp_dir().join(format!("unimount-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let image = dir.join("disk.img");
    std::fs::write(&image, vec![0u8; 64 * 1024 * 1024]).expect("image");

    let backend = Backend::new();
    let options = FormatOptions {
        fs: FsId::Fat,
        label: "ONE".to_string(),
        quick: true,
        force: true,
    };
    backend
        .format(&image, options.clone())
        .expect("first format");

    let mut second = options.clone();
    second.force = false;
    assert!(matches!(
        backend.format(&image, second),
        Err(Error::Dirty(_))
    ));

    let report = backend.format(&image, options).expect("forced format");
    assert!(report.verified);

    let session = backend
        .mount(&image, MountOptions { read_only: false })
        .expect("mount");
    assert_eq!(session.label(), Some("ONE"));
    session.create_file("HELLO.TXT").expect("create");
    session.write_file("HELLO.TXT", 0, b"hi").expect("write");
    session.unmount().expect("unmount");

    let session = backend
        .mount(&image, MountOptions::default())
        .expect("remount");
    let mut buf = [0u8; 2];
    assert_eq!(
        session.read_file("HELLO.TXT", 0, &mut buf).expect("read"),
        2
    );
    assert_eq!(&buf, b"hi");
    session.unmount().expect("unmount");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn mounting_an_unrecognised_image_fails_cleanly() {
    let dir = std::env::temp_dir().join(format!("unimount-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let image = dir.join("bad.img");
    std::fs::write(&image, vec![0u8; 1 << 20]).expect("image");
    let backend = Backend::new();
    assert!(backend.mount(&image, MountOptions::default()).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn fat_driver_advertises_read_write_and_format() {
    let caps = FatDriver.capabilities();
    assert!(caps.read && caps.write && caps.format);
    assert!(!caps.crash_safe, "FAT has no journal");
}

#[test]
fn in_memory_session_lists_and_reads() {
    let dev = Arc::new(MemDevice::new(64 * 1024 * 1024));
    FatDriver
        .format(
            dev.as_ref(),
            &FormatOptions {
                fs: FsId::Fat,
                label: "MEM".to_string(),
                quick: true,
                force: true,
            },
        )
        .expect("format");
    let fs: Box<dyn MountedFs> = FatDriver
        .mount(dev, &MountOptions { read_only: false })
        .expect("mount");
    fs.create_file("NOTES.TXT").expect("create");
    fs.write_file("NOTES.TXT", 0, b"memo").expect("write");
    assert_eq!(fs.list("").expect("list").len(), 1);
    let mut buf = [0u8; 4];
    assert_eq!(fs.read_file("NOTES.TXT", 0, &mut buf).expect("read"), 4);
    assert_eq!(&buf, b"memo");
}
