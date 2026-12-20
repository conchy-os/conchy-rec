use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::Utc;

use crate::cli::Cli;
use crate::encoder::{EncoderChoice, EncoderProbe, ResolvedEncoder, DEFAULT_VAAPI_DEVICE};
use crate::ffmpeg::FfmpegConfig;
use crate::geometry::Geometry;
use crate::paths::{default_output_path, runtime_state_path};
use crate::state::{
    is_process_alive, read_state, remove_state, send_sigint, wait_for_exit, write_state,
    RecordingState, StatusReport,
};

pub const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Resolve the `ffmpeg` executable path, honoring `CONCHY_REC_FFMPEG` if set.
pub fn resolve_ffmpeg_bin() -> PathBuf {
    env::var_os("CONCHY_REC_FFMPEG")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ffmpeg"))
}

// The VA-API filter graph uploads before applying the output transform.
// Software filters after that upload can leave the frame upside down.
// Use CPU encoding for transformed outputs unless the user chose a codec.
fn needs_software_transform(outputs: &[u8]) -> bool {
    let Ok(serde_json::Value::Object(outputs)) = serde_json::from_slice(outputs) else {
        return false;
    };
    outputs.values().any(|output| {
        output["logical"]["transform"]
            .as_str()
            .is_some_and(|t| !t.eq_ignore_ascii_case("normal"))
    })
}

fn transformed_desktop() -> bool {
    env::var_os("CONCHY_SOCKET").is_some()
        && Command::new("conchy-wm")
            .args(["msg", "-j", "outputs"])
            .output()
            .is_ok_and(|out| out.status.success() && needs_software_transform(&out.stdout))
}

/// Build the resolved `FfmpegConfig` from CLI options.
pub fn build_ffmpeg_config(cli: &Cli) -> Result<FfmpegConfig> {
    let geometry = match cli.geometry.as_deref() {
        Some(raw) => Some(raw.parse::<Geometry>()?),
        None => None,
    };
    let output = match cli.output.clone() {
        Some(path) => path,
        None => default_output_path()?,
    };
    let ffmpeg_bin = resolve_ffmpeg_bin();
    let vaapi_device = PathBuf::from(DEFAULT_VAAPI_DEVICE);
    let probe = if cli.encoder == crate::encoder::EncoderChoice::Auto {
        EncoderProbe::detect(&ffmpeg_bin, &vaapi_device)
    } else {
        EncoderProbe::default()
    };
    let encoder = ResolvedEncoder::resolve(cli.encoder, &probe);

    let mut cfg = FfmpegConfig::new(output, encoder);
    if env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty())
        && env::var_os("CONCHY_REC_FFMPEG").is_none()
    {
        if cli.encoder == EncoderChoice::Auto
            && encoder == ResolvedEncoder::Vaapi
            && transformed_desktop()
        {
            cfg.encoder = ResolvedEncoder::Software;
        }
        cfg.capture_input = crate::ffmpeg::CaptureInput::Wayland;
        cfg.ffmpeg_bin = PathBuf::from("wf-recorder");
    } else {
        cfg.ffmpeg_bin = ffmpeg_bin;
    }
    cfg.geometry = geometry;
    cfg.fps = cli.fps;
    cfg.audio = cli.audio;
    cfg.vaapi_device = vaapi_device;
    Ok(cfg)
}

/// Query the active recording status, cleaning up stale state files automatically.
pub fn query_status(state_path: &Path) -> Result<StatusReport> {
    let Some(state) = read_state(state_path)? else {
        return Ok(StatusReport::idle());
    };

    if !is_process_alive(state.pid) {
        let _ = remove_state(state_path);
        return Ok(StatusReport::idle());
    }

    Ok(StatusReport::active(&state, Utc::now()))
}

/// Stop an active recording cleanly via `SIGINT` and remove the state file.
/// Returns `Ok(None)` if no live recording was running.
pub fn stop_recording(state_path: &Path, timeout: Duration) -> Result<Option<RecordingState>> {
    let Some(state) = read_state(state_path)? else {
        return Ok(None);
    };

    if !is_process_alive(state.pid) {
        let _ = remove_state(state_path);
        return Ok(None);
    }

    send_sigint(state.pid)?;
    let _ = wait_for_exit(state.pid, timeout);
    remove_state(state_path)?;
    Ok(Some(state))
}

/// Start a screen recording, writing runtime state while `ffmpeg` is running
/// and removing the state file once `ffmpeg` exits.
pub fn run_recording(cfg: &FfmpegConfig, state_path: &Path) -> Result<()> {
    if let Some(existing) = read_state(state_path)? {
        if is_process_alive(existing.pid) {
            bail!(
                "a recording is already active (pid {}, output {})",
                existing.pid,
                existing.output.display()
            );
        }
        let _ = remove_state(state_path);
    }

    if let Some(parent) = cfg.output.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create output directory {}", parent.display()))?;
    }

    let args = cfg.build_args();
    let mut child = Command::new(&cfg.ffmpeg_bin)
        .args(&args)
        .spawn()
        .with_context(|| format!("failed to spawn {}", cfg.ffmpeg_bin.display()))?;

    let state = RecordingState {
        pid: child.id(),
        output: cfg.output.clone(),
        started_at: Utc::now(),
        geometry: cfg.geometry,
        encoder: cfg.encoder,
        fps: cfg.fps,
        audio: cfg.audio,
    };

    if let Err(err) = write_state(state_path, &state) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }

    let wait_result = child.wait();
    let _ = remove_state(state_path);

    let status = wait_result.context("failed while waiting for ffmpeg to exit")?;
    // `ffmpeg` exits with 0 or 255 (or signal 2 / SIGINT) on clean interrupt stop.
    if status.success() || status.code() == Some(255) {
        return Ok(());
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if status.signal() == Some(libc::SIGINT) {
            return Ok(());
        }
    }

    bail!("{} exited with status {status}", cfg.ffmpeg_bin.display());
}

/// Execute the CLI action. Returns the desired process exit code.
pub fn execute(cli: &Cli) -> Result<i32> {
    let state_path = runtime_state_path();

    if cli.status {
        let report = query_status(&state_path)?;
        println!("{}", serde_json::to_string(&report)?);
        return Ok(0);
    }

    if cli.stop {
        match stop_recording(&state_path, STOP_TIMEOUT)? {
            Some(state) => {
                println!(
                    "Stopped recording (pid {}): {}",
                    state.pid,
                    state.output.display()
                );
                return Ok(0);
            }
            None => {
                eprintln!("No active recording.");
                return Ok(1);
            }
        }
    }

    let cfg = build_ffmpeg_config(cli)?;

    if cli.dry_run {
        println!("{}", cfg.display_command());
        return Ok(0);
    }

    run_recording(&cfg, &state_path)?;
    Ok(0)
}

#[test]
fn transformed_outputs_need_software_filters() {
    assert!(needs_software_transform(
        br#"{"winit":{"logical":{"transform":"Flipped180"}}}"#
    ));
    assert!(!needs_software_transform(
        br#"{"eDP-1":{"logical":{"scale":2,"transform":"Normal"}},"DP-1":{"logical":null}}"#
    ));
}
