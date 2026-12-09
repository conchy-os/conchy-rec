use std::path::PathBuf;

use clap::Parser;

use crate::encoder::EncoderChoice;

/// Standalone screen recorder for Conchy OS backed by `ffmpeg`.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "conchy-rec",
    version,
    about = "Standalone screen recorder for Conchy OS (VA-API / NVENC / software ffmpeg backend)"
)]
pub struct Cli {
    /// Region geometry to record in `X,Y WxH` format (compatible with `conchy-shot --select`).
    #[arg(short = 'g', long, value_name = "X,Y WxH")]
    pub geometry: Option<String>,

    /// Output file path (defaults to ~/Videos/conchy-rec-YYYYMMDD-HHMMSS.mp4).
    #[arg(short = 'o', long, value_name = "PATH")]
    pub output: Option<PathBuf>,

    /// Capture desktop monitor audio via PipeWire / PulseAudio.
    #[arg(short = 'a', long)]
    pub audio: bool,

    /// Target frames per second.
    #[arg(long, default_value_t = 60, value_parser = parse_positive_fps)]
    pub fps: u32,

    /// Video encoder backend.
    #[arg(long, value_enum, default_value_t = EncoderChoice::Auto)]
    pub encoder: EncoderChoice,

    /// Print current recording status as JSON from `$XDG_RUNTIME_DIR/conchy-rec.json`.
    #[arg(long, conflicts_with = "stop")]
    pub status: bool,

    /// Stop an active recording cleanly by sending SIGINT to its ffmpeg process.
    #[arg(long, conflicts_with = "status")]
    pub stop: bool,

    /// Print the resolved output path and `ffmpeg` command without starting a recording.
    #[arg(long, conflicts_with_all = ["status", "stop"])]
    pub dry_run: bool,
}

fn parse_positive_fps(s: &str) -> Result<u32, String> {
    let fps: u32 = s.parse().map_err(|_| format!("invalid fps '{s}'"))?;
    if fps == 0 {
        return Err("fps must be greater than 0".to_string());
    }
    Ok(fps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults() {
        let cli = Cli::parse_from(["conchy-rec"]);
        assert!(cli.geometry.is_none());
        assert!(cli.output.is_none());
        assert!(!cli.audio);
        assert_eq!(cli.fps, 60);
        assert_eq!(cli.encoder, EncoderChoice::Auto);
        assert!(!cli.status);
        assert!(!cli.stop);
        assert!(!cli.dry_run);
    }

    #[test]
    fn parses_full_recording_options() {
        let cli = Cli::parse_from([
            "conchy-rec",
            "--geometry",
            "100,200 1280x720",
            "--output",
            "/tmp/clip.mp4",
            "--audio",
            "--fps",
            "30",
            "--encoder",
            "vaapi",
            "--dry-run",
        ]);
        assert_eq!(cli.geometry.as_deref(), Some("100,200 1280x720"));
        assert_eq!(
            cli.output.as_deref(),
            Some(std::path::Path::new("/tmp/clip.mp4"))
        );
        assert!(cli.audio);
        assert_eq!(cli.fps, 30);
        assert_eq!(cli.encoder, EncoderChoice::Vaapi);
        assert!(cli.dry_run);
    }

    #[test]
    fn parses_status_and_stop_exclusively() {
        let status = Cli::parse_from(["conchy-rec", "--status"]);
        assert!(status.status);
        assert!(!status.stop);

        let stop = Cli::parse_from(["conchy-rec", "--stop"]);
        assert!(stop.stop);
        assert!(!stop.status);

        assert!(Cli::try_parse_from(["conchy-rec", "--status", "--stop"]).is_err());
    }

    #[test]
    fn rejects_zero_fps() {
        assert!(Cli::try_parse_from(["conchy-rec", "--fps", "0"]).is_err());
    }
}
