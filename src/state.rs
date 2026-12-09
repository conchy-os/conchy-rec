use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::encoder::ResolvedEncoder;
use crate::geometry::Geometry;

/// Persistent runtime state written to `$XDG_RUNTIME_DIR/conchy-rec.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingState {
    pub pid: u32,
    pub output: PathBuf,
    pub started_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Geometry>,
    pub encoder: ResolvedEncoder,
    pub fps: u32,
    pub audio: bool,
}

/// JSON status payload printed by `conchy-rec --status` for `conchy-shell` and scripts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusReport {
    pub recording: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_secs: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geometry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoder: Option<ResolvedEncoder>,
}

impl StatusReport {
    pub const fn idle() -> Self {
        Self {
            recording: false,
            pid: None,
            output: None,
            started_at: None,
            elapsed_secs: None,
            geometry: None,
            encoder: None,
        }
    }

    pub fn active(state: &RecordingState, now: DateTime<Utc>) -> Self {
        let elapsed = (now - state.started_at).num_seconds().max(0);
        Self {
            recording: true,
            pid: Some(state.pid),
            output: Some(state.output.clone()),
            started_at: Some(state.started_at),
            elapsed_secs: Some(elapsed),
            geometry: state.geometry.map(|g| g.format_slurp()),
            encoder: Some(state.encoder),
        }
    }
}

/// Atomically write the recording state JSON file.
pub fn write_state(path: &Path, state: &RecordingState) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| {
            format!(
                "failed to create runtime state directory {}",
                parent.display()
            )
        })?;
    }
    let json =
        serde_json::to_string_pretty(state).context("failed to serialize recording state")?;
    let tmp_path = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp_path, json).with_context(|| {
        format!(
            "failed to write temporary state file {}",
            tmp_path.display()
        )
    })?;
    fs::rename(&tmp_path, path)
        .with_context(|| format!("failed to persist state file {}", path.display()))?;
    Ok(())
}

/// Read the recording state JSON file if it exists.
pub fn read_state(path: &Path) -> Result<Option<RecordingState>> {
    match fs::read_to_string(path) {
        Ok(content) => {
            let state: RecordingState = serde_json::from_str(&content)
                .with_context(|| format!("failed to parse state file {}", path.display()))?;
            Ok(Some(state))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => {
            Err(err).with_context(|| format!("failed to read state file {}", path.display()))
        }
    }
}

/// Remove the recording state JSON file if it exists.
pub fn remove_state(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => {
            Err(err).with_context(|| format!("failed to remove state file {}", path.display()))
        }
    }
}

/// Return `true` if a process with `pid` currently exists.
pub fn is_process_alive(pid: u32) -> bool {
    let Ok(pid_t) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid_t <= 0 {
        return false;
    }
    // SAFETY: `kill(pid, 0)` with positive `pid` performs an existence check without sending a signal.
    let rc = unsafe { libc::kill(pid_t, 0) };
    if rc == 0 {
        return true;
    }
    matches!(io::Error::last_os_error().raw_os_error(), Some(libc::EPERM))
}

/// Send `SIGINT` to `pid` so `ffmpeg` flushes and finalizes the container cleanly.
pub fn send_sigint(pid: u32) -> Result<()> {
    let pid_t = libc::pid_t::try_from(pid)
        .ok()
        .filter(|&p| p > 0)
        .context("invalid PID for SIGINT")?;

    // SAFETY: `pid_t` is validated to be > 0, targeting only that specific process.
    let rc = unsafe { libc::kill(pid_t, libc::SIGINT) };
    if rc != 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        bail!("failed to send SIGINT to pid {pid}: {err}");
    }
    Ok(())
}

/// Wait up to `timeout` for `pid` to exit. Returns `true` if the process exited within `timeout`.
pub fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !is_process_alive(pid) {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    !is_process_alive(pid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn state_round_trip_and_removal() {
        let dir = env::temp_dir().join(format!("conchy-rec-state-test-{}", std::process::id()));
        let path = dir.join("conchy-rec.json");

        let state = RecordingState {
            pid: std::process::id(),
            output: PathBuf::from("/tmp/video.mp4"),
            started_at: Utc::now(),
            geometry: Some(Geometry::new(10, 20, 1280, 720)),
            encoder: ResolvedEncoder::Vaapi,
            fps: 60,
            audio: true,
        };

        write_state(&path, &state).unwrap();
        let loaded = read_state(&path).unwrap().unwrap();
        assert_eq!(loaded, state);

        remove_state(&path).unwrap();
        assert!(read_state(&path).unwrap().is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_report_formats_idle_and_active() {
        let idle = StatusReport::idle();
        assert!(!idle.recording);
        let idle_json = serde_json::to_string(&idle).unwrap();
        assert_eq!(idle_json, r#"{"recording":false}"#);

        let started = Utc::now() - chrono::Duration::seconds(12);
        let state = RecordingState {
            pid: 4242,
            output: PathBuf::from("/tmp/rec.mp4"),
            started_at: started,
            geometry: Some(Geometry::new(0, 0, 1920, 1080)),
            encoder: ResolvedEncoder::Software,
            fps: 60,
            audio: false,
        };
        let active = StatusReport::active(&state, started + chrono::Duration::seconds(12));
        assert!(active.recording);
        assert_eq!(active.pid, Some(4242));
        assert_eq!(active.elapsed_secs, Some(12));
        assert_eq!(active.geometry.as_deref(), Some("0,0 1920x1080"));
    }

    #[test]
    fn current_process_is_alive_and_zero_is_not() {
        assert!(is_process_alive(std::process::id()));
        assert!(!is_process_alive(0));
    }
}
