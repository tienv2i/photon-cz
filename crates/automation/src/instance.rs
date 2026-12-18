//! Runtime single-instance discovery metadata (`instance.json`) for forwarding file-open requests.

use std::fs;
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Loopback endpoint metadata written by the primary `photon-painter` GUI instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub pid: u32,
    pub port: u16,
}

/// Resolves the runtime path for `instance.json` (`PHOTON_PAINTER_INSTANCE_FILE` override for tests).
pub fn default_instance_file() -> PathBuf {
    if let Ok(custom) = std::env::var("PHOTON_PAINTER_INSTANCE_FILE")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR")
        && !runtime.trim().is_empty()
    {
        return PathBuf::from(runtime).join("photon-painter").join("instance.json");
    }
    std::env::temp_dir().join("photon-painter").join("instance.json")
}

/// Reads and parses [`InstanceInfo`] from `path`, returning `None` if missing or corrupt.
pub fn read_instance_file(path: &Path) -> Option<InstanceInfo> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Atomically writes `InstanceInfo { pid, port }` to `path` via a temp file + rename.
pub fn write_instance_file(path: &Path, port: u16) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let info = InstanceInfo { pid: std::process::id(), port };
    let data = serde_json::to_vec(&info).map_err(io::Error::other)?;
    let tmp = path.with_extension(format!("json.{}.tmp", info.pid));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Removes `path` only when it still points to the current process PID and `port`.
pub fn remove_instance_file_if_owned(path: &Path, port: u16) {
    if let Some(info) = read_instance_file(path)
        && info.pid == std::process::id()
        && info.port == port
    {
        let _ = fs::remove_file(path);
    }
}

/// Probes `path` for a live loopback RPC server; removes stale metadata and returns `None` if unreachable.
pub fn probe_live_instance(path: &Path) -> Option<InstanceInfo> {
    let info = read_instance_file(path)?;
    if info.port == 0 {
        let _ = fs::remove_file(path);
        return None;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], info.port));
    if TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok() {
        Some(info)
    } else {
        let _ = fs::remove_file(path);
        None
    }
}

/// RAII guard that removes `instance.json` on drop if still owned by this process and port.
#[derive(Debug)]
pub struct InstanceGuard {
    path: PathBuf,
    port: u16,
}

impl InstanceGuard {
    pub fn acquire(path: PathBuf, port: u16) -> io::Result<Self> {
        write_instance_file(&path, port)?;
        Ok(Self { path, port })
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        remove_instance_file_if_owned(&self.path, self.port);
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn probe_live_instance_detects_active_and_cleans_stale() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("photon_painter_inst_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("instance.json");

        // Live listener succeeds and preserves metadata.
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        {
            let _guard = InstanceGuard::acquire(file.clone(), port)?;
            let found = probe_live_instance(&file);
            assert_eq!(found, Some(InstanceInfo { pid: std::process::id(), port }));
        }
        assert!(!file.exists(), "dropping InstanceGuard must remove owned metadata");

        // Dropped listener is stale and cleaned up on probe.
        drop(listener);
        write_instance_file(&file, port)?;
        assert_eq!(probe_live_instance(&file), None);
        assert!(!file.exists(), "stale instance.json must be removed on failed probe");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
