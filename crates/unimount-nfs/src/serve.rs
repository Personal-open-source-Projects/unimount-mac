//! Provider lifecycle: export a session on loopback, mount it with macOS's own
//! `mount_nfs`, serve until the volume is ejected (or a signal arrives), then flush.

use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use nfsserve::tcp::{NFSTcp, NFSTcpListener};
use tokio::signal::unix::{signal, SignalKind};
use unimount_core::Session;
use unimount_types::{Error, Result};

use crate::NfsVolume;

pub struct ServeOptions {
    /// Export path without slashes; also what the app matches mounts by.
    pub export: String,
    /// What Finder calls the volume: from `volume_dir_name`.
    pub volume_name: String,
    /// Existing, empty directory to mount on.
    pub mountpoint: PathBuf,
    pub read_only: bool,
    /// Run `mount_nfs` as this (uid, gid) so that user owns the mount and can eject it
    /// from Finder. `None` mounts as the current user.
    pub mount_as: Option<(u32, u32)>,
}

/// The volume's name in Finder and its `/Volumes` directory, from the volume label:
/// one safe path component, without the whitespace the NFS mount path loses.
pub fn volume_dir_name(label: Option<&str>) -> String {
    let cleaned: String = label
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && *c != ':')
        .take(64)
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim();
    if cleaned.is_empty() {
        "Untitled".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Blocks until the mount goes away, then flushes the session.
pub fn serve(session: Session, options: ServeOptions) -> Result<()> {
    let (uid, gid) = match options.mount_as {
        Some(owner) => owner,
        None => {
            let meta = std::fs::metadata(&options.mountpoint)?;
            (meta.uid(), meta.gid())
        }
    };
    let session = Arc::new(session);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let served = runtime.block_on(run(session.clone(), &options, uid, gid));
    drop(runtime); // stops the server and drops its handle on the session
                   // Sole owner now: a full unmount also marks journaled volumes clean.
    let released = match Arc::try_unwrap(session) {
        Ok(session) => session.unmount(),
        Err(session) => session.sync(),
    };
    served.and(released)
}

async fn run(session: Arc<Session>, options: &ServeOptions, uid: u32, gid: u32) -> Result<()> {
    let volume = NfsVolume::new(session, options.read_only, uid, gid, &options.volume_name);
    let mut listener = NFSTcpListener::bind("127.0.0.1:0", volume)
        .await
        .map_err(|e| Error::Io(format!("cannot start the loopback NFS server: {e}")))?;
    listener.with_export_name(&options.export);
    let port = listener.get_listen_port();
    let server = tokio::spawn(async move { listener.handle_forever().await });

    // mount_nfs talks to this server, so it must not block the runtime thread.
    let mountpoint = options.mountpoint.clone();
    // macOS names an NFS volume after the last component of its server path, so
    // the volume name goes there; the server maps it to the root (`path_to_id`).
    let source = format!("127.0.0.1:/{}/{}", options.export, options.volume_name);
    let mount_as = options.mount_as;
    let mut mount_options = format!(
        "vers=3,tcp,port={port},mountport={port},noresvport,locallocks,soft,timeo=600,retrans=5,rsize=1048576,wsize=1048576"
    );
    if options.read_only {
        mount_options.push_str(",rdonly");
    }
    let status = tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new("/sbin/mount_nfs");
        cmd.arg("-o")
            .arg(mount_options)
            .arg(source)
            .arg(&mountpoint);
        if let Some((uid, gid)) = mount_as {
            cmd.uid(uid).gid(gid);
        }
        cmd.status()
    })
    .await
    .map_err(|e| Error::Io(e.to_string()))?
    .map_err(|e| Error::Io(format!("cannot run mount_nfs: {e}")))?;
    if !status.success() {
        server.abort();
        return Err(Error::Io(format!("mount_nfs failed ({status})")));
    }
    println!("mounted at {}", options.mountpoint.display());

    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut signals = 0;
    loop {
        tokio::select! {
            _ = terminate.recv() => signals += 1,
            _ = interrupt.recv() => signals += 1,
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
        if signals > 0 {
            // First signal: clean unmount (the client flushes to us). Later ones force it.
            unmount(&options.mountpoint, signals > 1).await;
        }
        if !is_mounted(&options.mountpoint).await {
            break;
        }
    }
    server.abort();
    Ok(())
}

async fn unmount(mountpoint: &Path, force: bool) {
    let mountpoint = mountpoint.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new("/sbin/umount");
        if force {
            cmd.arg("-f");
        }
        cmd.arg(&mountpoint).status()
    })
    .await;
}

/// A mount point sits on a different device than its parent while mounted.
async fn is_mounted(mountpoint: &Path) -> bool {
    let mountpoint = mountpoint.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let parent = mountpoint.parent().unwrap_or(Path::new("/"));
        match (std::fs::metadata(&mountpoint), std::fs::metadata(parent)) {
            (Ok(mp), Ok(parent)) => mp.dev() != parent.dev(),
            (Err(err), _) if err.kind() == std::io::ErrorKind::NotFound => false,
            // A slow or failing stat is not proof of an unmount; keep serving.
            _ => true,
        }
    })
    .await
    .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::volume_dir_name;

    #[test]
    fn volume_dir_name_is_a_safe_single_component() {
        assert_eq!(volume_dir_name(Some("My Passport")), "My Passport");
        assert_eq!(volume_dir_name(Some("../../etc")), "etc");
        assert_eq!(volume_dir_name(Some("a/b:c\u{0}d")), "abcd");
        assert_eq!(volume_dir_name(Some("  ")), "Untitled");
        assert_eq!(volume_dir_name(None), "Untitled");
        assert_eq!(volume_dir_name(Some("  Data  ")), "Data");
        assert_eq!(volume_dir_name(Some(&"x".repeat(300))).len(), 64);
    }
}
