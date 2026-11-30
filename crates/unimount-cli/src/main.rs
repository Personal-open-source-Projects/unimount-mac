//! `unimount` command line: probe, format, mount, list, read, write, remove.

use std::io::Write;
use std::process::ExitCode;

use unimount_core::Backend;
use unimount_types::{FormatOptions, FsId, MountOptions};

const USAGE: &str = "\
unimount <command> [options]

  probe <device>
  info <device>                       mount, print volume details, unmount
  ls <device> [path]
  cat <device> <path> [offset] [len]
  put <device> <local-file> <path>    create or overwrite, mounted read-write
  rm <device> <path>
  format <device> --fs fat --label NAME --yes [--force]
  serve <device> [--read-only] [--mountpoint DIR] [--uid N --gid N]
                                      mount read-write in Finder (NFS loopback);
                                      runs until the volume is ejected
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error [{}]: {err}", err.code());
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> unimount_types::Result<()> {
    let Some(command) = args.first().map(String::as_str) else {
        print!("{USAGE}");
        return Ok(());
    };
    let backend = Backend::new();
    match command {
        "probe" | "info" => {
            let path = args.get(1).ok_or_else(|| missing("<device>"))?;
            let session = backend.mount(path, MountOptions::default())?;
            let report = session.report();
            println!("filesystem: {}", report.fs);
            if let Some(label) = session.label() {
                println!("label:      {label}");
            }
            println!("read-only:  {}", !session.capabilities().write);
            for note in &report.notes {
                println!("note:       {note}");
            }
            if command == "info" {
                let stats = session.statfs()?;
                println!("total:      {} bytes", stats.total_bytes);
                println!("free:       {} bytes", stats.free_bytes);
                println!("cluster:    {} bytes", stats.cluster_size);
                for entry in session.list("")? {
                    println!(
                        "  {:<32} {:>8}  {}",
                        entry.name,
                        entry.size,
                        if entry.is_dir { "dir" } else { "" }
                    );
                }
            }
            session.unmount()?;
        }
        "ls" => {
            let path = args.get(1).ok_or_else(|| missing("<device>"))?;
            let dir = args.get(2).map(String::as_str).unwrap_or("");
            let session = backend.mount(path, MountOptions::default())?;
            for entry in session.list(dir)? {
                println!(
                    "{:<40} {:>10} {}",
                    entry.name,
                    entry.size,
                    if entry.is_dir { "<dir>" } else { "" }
                );
            }
            session.unmount()?;
        }
        "cat" => {
            let path = args.get(1).ok_or_else(|| missing("<device>"))?;
            let file = args.get(2).ok_or_else(|| missing("<path>"))?;
            let offset = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(0);
            let len = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(4096);
            let session = backend.mount(path, MountOptions::default())?;
            let mut buf = vec![0u8; len];
            let read = session.read_file(file, offset, &mut buf)?;
            std::io::stdout().write_all(&buf[..read])?;
            session.unmount()?;
        }
        "put" => {
            let path = args.get(1).ok_or_else(|| missing("<device>"))?;
            let local = args.get(2).ok_or_else(|| missing("<local-file>"))?;
            let dest = args.get(3).ok_or_else(|| missing("<path>"))?;
            let data = std::fs::read(local)?;
            let session = backend.mount(path, MountOptions { read_only: false })?;
            // Writes are positional, so replace an existing file rather than leave its tail.
            match session.remove_file(dest) {
                Ok(()) | Err(unimount_types::Error::NotFound(_)) => {}
                Err(err) => return Err(err),
            }
            session.create_file(dest)?;
            let written = session.write_file(dest, 0, &data)?;
            session.unmount()?;
            println!("wrote {written} bytes to {dest}");
        }
        "rm" => {
            let path = args.get(1).ok_or_else(|| missing("<device>"))?;
            let target = args.get(2).ok_or_else(|| missing("<path>"))?;
            let session = backend.mount(path, MountOptions { read_only: false })?;
            session.remove_file(target)?;
            session.unmount()?;
            println!("removed {target}");
        }
        "format" => {
            let path = args.get(1).ok_or_else(|| missing("<device>"))?;
            let mut options = FormatOptions::default();
            let mut confirmed = false;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--fs" => {
                        let value = args.get(i + 1).ok_or_else(|| missing("<fat|ntfs>"))?;
                        options.fs = match value.as_str() {
                            "fat" | "fat32" => FsId::Fat,
                            "ntfs" => FsId::Ntfs,
                            other => {
                                return Err(unimount_types::Error::Unsupported(format!(
                                    "unknown filesystem {other}"
                                )))
                            }
                        };
                        i += 1;
                    }
                    "--label" => {
                        options.label =
                            args.get(i + 1).cloned().ok_or_else(|| missing("<label>"))?;
                        i += 1;
                    }
                    "--force" => options.force = true,
                    "--yes" => confirmed = true,
                    other => {
                        return Err(unimount_types::Error::InvalidInput(format!(
                            "unknown option {other}"
                        )))
                    }
                }
                i += 1;
            }
            if !confirmed {
                return Err(unimount_types::Error::InvalidInput(
                    "refusing to format without --yes".to_string(),
                ));
            }
            let report = backend.format(path, options)?;
            println!(
                "formatted {}: {} bytes, {} byte clusters, verified={}",
                report.fs, report.total_bytes, report.cluster_size, report.verified
            );
        }
        "serve" => serve(&backend, &args[1..])?,
        "help" | "--help" | "-h" => print!("{USAGE}"),
        other => {
            return Err(unimount_types::Error::InvalidInput(format!(
                "unknown command {other}"
            )))
        }
    }
    Ok(())
}

/// `serve <device> [--read-only] [--mountpoint DIR] [--uid N --gid N]`.
///
/// Without `--mountpoint` this needs root: it creates `/Volumes/<label>`, and with
/// `--uid/--gid` hands the mount to that user so Finder can eject it.
fn serve(backend: &Backend, args: &[String]) -> unimount_types::Result<()> {
    use unimount_types::Error;
    let device = args.first().ok_or_else(|| missing("<device>"))?;
    let mut read_only = false;
    let mut mountpoint: Option<std::path::PathBuf> = None;
    let mut uid: Option<u32> = None;
    let mut gid: Option<u32> = None;
    let mut i = 1;
    while i < args.len() {
        let value = || args.get(i + 1).ok_or_else(|| missing(&args[i]));
        let number = |v: &String| {
            v.parse::<u32>()
                .map_err(|_| Error::InvalidInput(format!("not a number: {v}")))
        };
        match args[i].as_str() {
            "--read-only" => {
                read_only = true;
                i += 1;
                continue;
            }
            "--mountpoint" => mountpoint = Some(value()?.into()),
            "--uid" => uid = Some(number(value()?)?),
            "--gid" => gid = Some(number(value()?)?),
            other => return Err(Error::InvalidInput(format!("unknown option {other}"))),
        }
        i += 2;
    }
    let mount_as = match (uid, gid) {
        (Some(uid), Some(gid)) => Some((uid, gid)),
        (None, None) => None,
        _ => {
            return Err(Error::InvalidInput(
                "--uid and --gid go together".to_string(),
            ))
        }
    };

    if let Some(node) = device.strip_prefix("/dev/") {
        if !is_partition_node(node) {
            return Err(Error::InvalidInput(format!(
                "not a disk partition: {device}"
            )));
        }
        release_native_mount(device)?;
    }
    let session = backend.mount(device, MountOptions { read_only })?;

    let created = mountpoint.is_none();
    let volume_name = unimount_nfs::volume_dir_name(session.label());
    let mountpoint = match mountpoint {
        Some(dir) => dir,
        None => create_volume_dir(&volume_name)?,
    };
    let result = (|| {
        if let (true, Some((uid, gid))) = (created, mount_as) {
            std::os::unix::fs::chown(&mountpoint, Some(uid), Some(gid)).map_err(|e| {
                Error::Io(format!(
                    "cannot hand {} to uid {uid}: {e}",
                    mountpoint.display()
                ))
            })?;
        }
        let node = device.rsplit('/').next().unwrap_or("volume");
        let export: String = format!("unimount-{node}")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        unimount_nfs::serve(
            session,
            unimount_nfs::ServeOptions {
                export,
                volume_name,
                mountpoint: mountpoint.clone(),
                read_only,
                mount_as,
            },
        )
    })();
    if created {
        let _ = std::fs::remove_dir(&mountpoint); // only succeeds when empty, i.e. unmounted
    }
    result
}

/// `diskNsM` (or `diskN`): the only device names `serve` accepts.
fn is_partition_node(node: &str) -> bool {
    let Some(rest) = node.strip_prefix("disk") else {
        return false;
    };
    let mut parts = rest.split('s');
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    parts.next().is_some_and(digits) && parts.all(digits)
}

/// macOS mounts NTFS read-only on attach; that mount must be gone before writing.
fn release_native_mount(device: &str) -> unimount_types::Result<()> {
    let mounted = || -> unimount_types::Result<bool> {
        let out = std::process::Command::new("/sbin/mount").output()?;
        let prefix = format!("{device} on ");
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|line| line.starts_with(&prefix)))
    };
    if !mounted()? {
        return Ok(());
    }
    std::process::Command::new("/usr/sbin/diskutil")
        .args(["unmount", device])
        .status()?;
    if mounted()? {
        return Err(unimount_types::Error::InvalidInput(format!(
            "{device} is in use and could not be unmounted"
        )));
    }
    Ok(())
}

/// Creates a fresh `/Volumes/<name>`, never reusing an existing directory.
fn create_volume_dir(name: &str) -> unimount_types::Result<std::path::PathBuf> {
    for n in 0..10 {
        let dir = if n == 0 {
            format!("/Volumes/{name}")
        } else {
            format!("/Volumes/{name} {n}")
        };
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir.into()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(unimount_types::Error::Io(format!(
                    "cannot create {dir}: {err}"
                )))
            }
        }
    }
    Err(unimount_types::Error::InvalidInput(format!(
        "no free mount point for {name} in /Volumes"
    )))
}

fn missing(what: &str) -> unimount_types::Error {
    unimount_types::Error::InvalidInput(format!("missing {what}"))
}

#[cfg(test)]
mod tests {
    use super::is_partition_node;

    #[test]
    fn only_disk_nodes_are_accepted() {
        for ok in ["disk4", "disk4s1", "disk12s3", "disk4s1s2"] {
            assert!(is_partition_node(ok), "{ok}");
        }
        for bad in [
            "disk",
            "disks1",
            "disk4s",
            "rdisk4s1",
            "disk4s1/../x",
            "disk4 s1",
            "null",
        ] {
            assert!(!is_partition_node(bad), "{bad}");
        }
    }
}
