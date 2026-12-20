use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use conchy_rec::state::StatusReport;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempSandbox {
    root: PathBuf,
    runtime_dir: PathBuf,
    home_dir: PathBuf,
    videos_dir: PathBuf,
}

impl TempSandbox {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root =
            env::temp_dir().join(format!("conchy-rec-int-{name}-{}-{id}", std::process::id()));
        let runtime_dir = root.join("runtime");
        let home_dir = root.join("home");
        let videos_dir = root.join("videos");
        fs::create_dir_all(&runtime_dir).unwrap();
        fs::create_dir_all(&home_dir).unwrap();
        fs::create_dir_all(&videos_dir).unwrap();
        Self {
            root,
            runtime_dir,
            home_dir,
            videos_dir,
        }
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_conchy-rec"));
        cmd.env("XDG_RUNTIME_DIR", &self.runtime_dir)
            .env("HOME", &self.home_dir)
            .env("XDG_CONFIG_HOME", self.home_dir.join(".config"))
            .env("XDG_VIDEOS_DIR", &self.videos_dir)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("CONCHY_REC_FFMPEG");
        cmd
    }

    fn write_mock_ffmpeg(&self, args_log: &Path, sigint_marker: &Path) -> PathBuf {
        let script_path = self.root.join("mock-ffmpeg.sh");
        let script = format!(
            "#!/bin/sh\n\
             printf '%s\\n' \"$@\" > \"{}\"\n\
             trap 'touch \"{}\"; exit 0' INT\n\
             while :; do sleep 0.05; done\n",
            args_log.display(),
            sigint_marker.display()
        );
        fs::write(&script_path, script).unwrap();
        let mut perms = fs::metadata(&script_path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script_path, perms).unwrap();
        script_path
    }
}

impl Drop for TempSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn dry_run_vaapi_with_geometry_and_audio() {
    let sb = TempSandbox::new("dry-vaapi");
    let out = sb.root.join("demo.mp4");

    let output = sb
        .cmd()
        .args([
            "--dry-run",
            "--encoder",
            "vaapi",
            "--geometry",
            "100,200 1280x720",
            "--fps",
            "30",
            "--audio",
            "--output",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("-vaapi_device /dev/dri/renderD128"));
    assert!(stdout.contains("-c:v h264_vaapi"));
    assert!(stdout.contains("crop=1280:720:100:200,format=nv12,hwupload"));
    assert!(stdout.contains("-framerate 30"));
    assert!(stdout.contains("-f pulse"));
    assert!(stdout.contains("-c:a aac"));
    assert!(stdout.contains(out.to_str().unwrap()));
}

#[test]
fn dry_run_default_output_respects_xdg_videos_dir() {
    let sb = TempSandbox::new("dry-default-out");

    let output = sb
        .cmd()
        .args(["--dry-run", "--encoder", "software"])
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("-c:v libx264 -preset ultrafast"));
    let expected_prefix = format!("{}/conchy-rec-", sb.videos_dir.display());
    assert!(
        stdout.contains(&expected_prefix),
        "expected output under {expected_prefix}, got: {stdout}"
    );
    assert!(stdout.trim().ends_with(".mp4"));
}

#[test]
fn status_idle_and_cleans_up_stale_state() {
    let sb = TempSandbox::new("status-stale");

    // Idle without state file
    let out = sb.cmd().arg("--status").output().unwrap();
    assert!(out.status.success());
    let report: StatusReport = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!report.recording);

    // Write a stale state file pointing to an almost certainly non-existent PID
    let state_file = sb.runtime_dir.join("conchy-rec.json");
    fs::write(
        &state_file,
        r#"{
            "pid": 999999999,
            "output": "/tmp/stale.mp4",
            "started_at": "2026-01-01T00:00:00Z",
            "encoder": "software",
            "fps": 60,
            "audio": false
        }"#,
    )
    .unwrap();

    let out = sb.cmd().arg("--status").output().unwrap();
    assert!(out.status.success());
    let report: StatusReport = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!report.recording);
    assert!(
        !state_file.exists(),
        "stale state file should be cleaned up"
    );
}

#[test]
fn stop_when_idle_exits_nonzero() {
    let sb = TempSandbox::new("stop-idle");
    let out = sb.cmd().arg("--stop").output().unwrap();
    assert!(!out.status.success());
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn full_lifecycle_start_status_and_sigint_stop_with_mock_ffmpeg() {
    let sb = TempSandbox::new("lifecycle");
    let args_log = sb.root.join("ffmpeg-args.txt");
    let sigint_marker = sb.root.join("got-sigint");
    let mock_ffmpeg = sb.write_mock_ffmpeg(&args_log, &sigint_marker);
    let rec_out = sb.root.join("nested").join("recording.mp4");
    let state_file = sb.runtime_dir.join("conchy-rec.json");

    // Start recording in background using mock ffmpeg
    let mut rec_child = sb
        .cmd()
        .env("CONCHY_REC_FFMPEG", &mock_ffmpeg)
        .args([
            "--encoder",
            "nvenc",
            "--geometry",
            "50,60 800x600",
            "--fps",
            "60",
            "--output",
            rec_out.to_str().unwrap(),
        ])
        .spawn()
        .unwrap();

    // Wait for runtime state file to appear
    let deadline = Instant::now() + Duration::from_secs(3);
    while !state_file.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(state_file.exists(), "runtime state file was not created");

    // Query --status while active
    let status_out = sb.cmd().arg("--status").output().unwrap();
    assert!(status_out.status.success());
    let report: StatusReport = serde_json::from_slice(&status_out.stdout).unwrap();
    assert!(report.recording);
    assert!(report.pid.is_some());
    assert_eq!(report.output.as_deref(), Some(rec_out.as_path()));
    assert_eq!(report.geometry.as_deref(), Some("50,60 800x600"));

    // Starting a second recording while one is active must fail cleanly
    let dup = sb
        .cmd()
        .env("CONCHY_REC_FFMPEG", &mock_ffmpeg)
        .args([
            "--encoder",
            "software",
            "--output",
            rec_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!dup.status.success());

    // Stop the active recording via --stop (sends SIGINT)
    let stop_out = sb.cmd().arg("--stop").output().unwrap();
    assert!(
        stop_out.status.success(),
        "stop failed: {}",
        String::from_utf8_lossy(&stop_out.stderr)
    );

    // Wait for the original conchy-rec process to finish cleanly
    let rec_status = rec_child.wait().unwrap();
    assert!(rec_status.success(), "conchy-rec exited with {rec_status}");
    assert!(sigint_marker.exists(), "mock ffmpeg did not receive SIGINT");
    assert!(
        !state_file.exists(),
        "state file should be removed after stop"
    );

    // Verify ffmpeg received expected args
    let recorded_args = fs::read_to_string(&args_log).unwrap();
    assert!(recorded_args.contains("h264_nvenc"));
    assert!(recorded_args.contains("crop=800:600:50:60,format=yuv420p"));

    // Status should now report idle
    let after_out = sb.cmd().arg("--status").output().unwrap();
    assert!(after_out.status.success());
    let after: StatusReport = serde_json::from_slice(&after_out.stdout).unwrap();
    assert!(!after.recording);
}
