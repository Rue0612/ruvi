//! Unit tests for `ruvi_plugin_sdk::unix_socket`.

use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::symlink;
use std::thread;
use std::time::Duration;

use super::*;

const NAME: &str = "s.sock";
const LONGEST_NAME: usize = 255;
const PERMISSION_BITS: u32 = 0o777;
const WRITE_DELAY: Duration = Duration::from_millis(50);

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & PERMISSION_BITS
}

fn my_uid() -> u32 {
    let dir = tempfile::tempdir().unwrap();
    fs::metadata(dir.path()).unwrap().uid()
}

fn reaches(listener: &UnixListener, path: &Path) {
    connect(path).unwrap().write_all(b"!").unwrap();
    let mut seen = Vec::new();
    let (mut stream, _) = listener.accept().unwrap();
    stream.read_to_end(&mut seen).unwrap();
    assert_eq!(seen, b"!");
}

#[test]
fn ensure_private_dir_creates_0700_and_tightens_existing() {
    let tmp = tempfile::tempdir().unwrap();
    let nested = tmp.path().join("parent").join("child");
    ensure_private_dir(&nested).unwrap();
    assert!(nested.is_dir());
    assert_eq!(mode(&nested), PRIVATE_DIR_MODE);

    let loose = tmp.path().join("loose");
    fs::create_dir(&loose).unwrap();
    fs::set_permissions(&loose, Permissions::from_mode(0o755)).unwrap();
    assert_eq!(mode(&loose), 0o755);
    ensure_private_dir(&loose).unwrap();
    assert_eq!(mode(&loose), PRIVATE_DIR_MODE);
}

#[test]
fn ensure_private_dir_rejects_symlink_and_regular_file() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("target");
    fs::create_dir(&target).unwrap();
    fs::set_permissions(&target, Permissions::from_mode(0o755)).unwrap();
    let link = tmp.path().join("link");
    symlink(&target, &link).unwrap();

    let err = ensure_private_dir(&link).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert_eq!(mode(&target), 0o755);

    let file = tmp.path().join("regular");
    fs::write(&file, b"data").unwrap();
    let err = ensure_private_dir(&file).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert_eq!(fs::read(&file).unwrap(), b"data");
}

#[test]
fn short_path_bind_harden_and_connect_work() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(NAME);
    let listener = bind(&path).unwrap();
    let owner = harden_socket(&path).unwrap();
    assert_eq!(mode(&path), SOCKET_MODE);
    assert_eq!(owner, my_uid());
    reaches(&listener, &path);
}

#[test]
fn path_that_cannot_work_fails_check_bind_and_connect() {
    let path = Path::new("/run").join("s".repeat(LONGEST_NAME));
    let wanted = format!(
        "too long for this system ({} bytes)",
        path.as_os_str().len()
    );
    for err in [
        check_path(&path).unwrap_err(),
        bind(&path).unwrap_err(),
        connect(&path).unwrap_err(),
    ] {
        assert_eq!(err.kind(), ErrorKind::InvalidInput);
        assert!(err.to_string().contains(&wanted), "{err}");
    }
}

#[test]
fn cleanup_stale_socket_handles_missing_non_socket_live_and_dead() {
    let tmp = tempfile::tempdir().unwrap();

    // Missing path is a no-op.
    cleanup_stale_socket(&tmp.path().join("missing.sock")).unwrap();

    // Regular file and symlink are rejected untouched.
    let file = tmp.path().join("regular");
    fs::write(&file, b"keep").unwrap();
    assert!(matches!(
        cleanup_stale_socket(&file),
        Err(StaleSocketError::NotASocket)
    ));
    assert_eq!(fs::read(&file).unwrap(), b"keep");

    let link = tmp.path().join("link.sock");
    symlink(&file, &link).unwrap();
    assert!(matches!(
        cleanup_stale_socket(&link),
        Err(StaleSocketError::NotASocket)
    ));
    assert!(fs::symlink_metadata(&link).is_ok());

    // Active listener is rejected.
    let active = tmp.path().join("active.sock");
    let _listener = bind(&active).unwrap();
    assert!(matches!(
        cleanup_stale_socket(&active),
        Err(StaleSocketError::AlreadyInUse)
    ));
    assert!(active.exists());

    // Dead socket is removed.
    let dead = tmp.path().join("dead.sock");
    let listener = bind(&dead).unwrap();
    drop(listener);
    assert!(dead.exists());
    cleanup_stale_socket(&dead).unwrap();
    assert!(!dead.exists());
}

#[test]
fn peer_verifier_accepts_owner_and_preserves_blocking_mode() {
    let (server, mut client) = UnixStream::pair().unwrap();
    let owner = my_uid();
    let verifier = PeerVerifier::new(owner).unwrap();
    assert_eq!(verifier.owner(), owner);

    let (mut server, creds) = verifier.verify(server).unwrap();
    assert_eq!(creds.uid, owner);
    #[cfg(target_os = "linux")]
    assert_eq!(creds.pid, Some(i32::try_from(std::process::id()).unwrap()));

    let writer = thread::spawn(move || {
        thread::sleep(WRITE_DELAY);
        client.write_all(b"hi").unwrap();
    });
    let mut buf = [0u8; 2];
    server.read_exact(&mut buf).unwrap();
    writer.join().unwrap();
    assert_eq!(&buf, b"hi");
}

#[test]
fn peer_verifier_rejects_wrong_uid_and_closes_connection() {
    let (server, mut client) = UnixStream::pair().unwrap();
    let verifier = PeerVerifier::new(my_uid().wrapping_add(1)).unwrap();
    let err = verifier.verify(server).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::PermissionDenied);
    assert_eq!(client.read(&mut [0u8; 1]).unwrap(), 0);
}

#[cfg(target_os = "linux")]
mod long_paths {
    use std::path::PathBuf;

    use super::*;

    fn long_dir(parent: &Path) -> PathBuf {
        let dir = parent.join("d".repeat(LONGEST_NAME));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn long_linux_path_binds_hardens_connects_and_cleans_up() {
        let tmp = tempfile::tempdir().unwrap();
        let path = long_dir(&long_dir(tmp.path())).join(NAME);
        assert!(!fits(&path));
        assert_eq!(connect(&path).unwrap_err().kind(), ErrorKind::NotFound);

        let listener = bind(&path).unwrap();
        assert!(fs::metadata(&path).unwrap().file_type().is_socket());
        let owner = harden_socket(&path).unwrap();
        assert_eq!(mode(&path), SOCKET_MODE);
        assert_eq!(owner, my_uid());
        assert_eq!(bind(&path).unwrap_err().kind(), ErrorKind::AddrInUse);
        assert!(matches!(
            cleanup_stale_socket(&path),
            Err(StaleSocketError::AlreadyInUse)
        ));
        // Drain the liveness probe connection made by `cleanup_stale_socket`.
        let _ = listener.accept().unwrap();
        reaches(&listener, &path);

        drop(listener);
        assert_eq!(
            connect(&path).unwrap_err().kind(),
            ErrorKind::ConnectionRefused
        );
        cleanup_stale_socket(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn long_linux_path_refuses_symlink_parent_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        let link = long_dir(tmp.path()).join("link");
        fs::create_dir(&real).unwrap();
        symlink(&real, &link).unwrap();

        let _listener = bind(&real.join(NAME)).unwrap();
        connect(&link.join(NAME)).unwrap_err();
        bind(&link.join("new.sock")).unwrap_err();
        assert!(!real.join("new.sock").exists());
    }
}
