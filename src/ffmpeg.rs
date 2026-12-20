use std::path::PathBuf;

use crate::encoder::{ResolvedEncoder, DEFAULT_VAAPI_DEVICE};
use crate::geometry::Geometry;

pub const DEFAULT_AUDIO_SOURCE: &str = "@DEFAULT_MONITOR@";

/// Video capture input backend passed to `ffmpeg`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CaptureInput {
    /// Native Wayland screencopy with logical output coordinates.
    Wayland,
    /// Linux KMS framebuffer grab (`-f kmsgrab -i -`).
    #[default]
    KmsGrab,
    /// PipeWire video source (`-f pipewire -i <target>`).
    PipeWire(String),
    /// X11/XWayland screen grab (`-f x11grab -i <display>`).
    X11Grab(String),
}

/// Complete configuration for building an `ffmpeg` recording invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegConfig {
    pub ffmpeg_bin: PathBuf,
    pub output: PathBuf,
    pub geometry: Option<Geometry>,
    pub fps: u32,
    pub audio: bool,
    pub audio_source: String,
    pub encoder: ResolvedEncoder,
    pub vaapi_device: PathBuf,
    pub capture_input: CaptureInput,
}

impl FfmpegConfig {
    pub fn new(output: PathBuf, encoder: ResolvedEncoder) -> Self {
        Self {
            ffmpeg_bin: PathBuf::from("ffmpeg"),
            output,
            geometry: None,
            fps: 60,
            audio: false,
            audio_source: DEFAULT_AUDIO_SOURCE.to_string(),
            encoder,
            vaapi_device: PathBuf::from(DEFAULT_VAAPI_DEVICE),
            capture_input: CaptureInput::default(),
        }
    }

    fn wayland_args(&self) -> Vec<String> {
        // wf-recorder maps logical selections to native output pixels and
        // does not require DRM master. SHM also works without DMA-BUF export.
        let mut args = vec![
            "--no-dmabuf".into(),
            "-D".into(),
            "-y".into(),
            "-r".into(),
            self.fps.to_string(),
            "-c".into(),
            self.encoder.ffmpeg_codec().into(),
        ];
        if let Some(region) = self.geometry {
            args.extend(["-g".into(), region.format_slurp()]);
        }
        if self.encoder == ResolvedEncoder::Vaapi {
            args.extend([
                "-d".into(),
                self.vaapi_device.to_string_lossy().into_owned(),
            ]);
        } else {
            args.extend(["-x".into(), "yuv420p".into()]);
            if self.encoder == ResolvedEncoder::Software {
                args.extend(["-p".into(), "preset=ultrafast".into()]);
            }
        }
        if self.audio {
            args.extend([
                format!("--audio={}", self.audio_source),
                "-C".into(),
                "aac".into(),
            ]);
        }
        args.extend(["-f".into(), self.output.to_string_lossy().into_owned()]);
        args
    }

    /// Build the argument vector for `ffmpeg` (excluding argv[0]).
    pub fn build_args(&self) -> Vec<String> {
        if self.capture_input == CaptureInput::Wayland {
            return self.wayland_args();
        }
        let mut args = vec![
            "-hide_banner".to_string(),
            "-loglevel".to_string(),
            "warning".to_string(),
        ];

        // VA-API render device must be declared before inputs.
        if self.encoder == ResolvedEncoder::Vaapi {
            args.push("-vaapi_device".to_string());
            args.push(self.vaapi_device.to_string_lossy().into_owned());
        }

        // Video input
        args.push("-framerate".to_string());
        args.push(self.fps.to_string());
        match &self.capture_input {
            CaptureInput::Wayland => unreachable!(),
            CaptureInput::KmsGrab => {
                args.push("-f".to_string());
                args.push("kmsgrab".to_string());
                args.push("-i".to_string());
                args.push("-".to_string());
            }
            CaptureInput::PipeWire(target) => {
                args.push("-f".to_string());
                args.push("pipewire".to_string());
                args.push("-i".to_string());
                args.push(target.clone());
            }
            CaptureInput::X11Grab(display) => {
                args.push("-f".to_string());
                args.push("x11grab".to_string());
                args.push("-i".to_string());
                args.push(display.clone());
            }
        }

        // Optional PipeWire / PulseAudio monitor audio input
        if self.audio {
            args.push("-f".to_string());
            args.push("pulse".to_string());
            args.push("-i".to_string());
            args.push(self.audio_source.clone());
        }

        // Video filter chain (crop + pixel format / hwupload)
        args.push("-vf".to_string());
        args.push(self.build_video_filter());

        // Video codec & encoder-specific flags
        args.push("-c:v".to_string());
        args.push(self.encoder.ffmpeg_codec().to_string());
        match self.encoder {
            ResolvedEncoder::Vaapi => {}
            ResolvedEncoder::Nvenc => {
                args.push("-preset".to_string());
                args.push("fast".to_string());
            }
            ResolvedEncoder::Software => {
                args.push("-preset".to_string());
                args.push("ultrafast".to_string());
            }
        }

        // Audio codec when enabled
        if self.audio {
            args.push("-c:a".to_string());
            args.push("aac".to_string());
            args.push("-b:a".to_string());
            args.push("192k".to_string());
        }

        // Output container flags + destination path
        args.push("-movflags".to_string());
        args.push("+faststart".to_string());
        args.push("-y".to_string());
        args.push(self.output.to_string_lossy().into_owned());

        args
    }

    fn build_video_filter(&self) -> String {
        let mut filters = Vec::new();

        if let Some(geom) = self.geometry {
            let (w, h) = geom.even_dimensions();
            let x = geom.x.max(0);
            let y = geom.y.max(0);
            filters.push(format!("crop={w}:{h}:{x}:{y}"));
        }

        match self.encoder {
            ResolvedEncoder::Vaapi => {
                filters.push("format=nv12".to_string());
                filters.push("hwupload".to_string());
            }
            ResolvedEncoder::Nvenc | ResolvedEncoder::Software => {
                filters.push("format=yuv420p".to_string());
            }
        }

        filters.join(",")
    }

    /// Render a human-readable shell-style command line for `--dry-run`.
    pub fn display_command(&self) -> String {
        let mut parts = Vec::with_capacity(self.build_args().len() + 1);
        parts.push(shell_escape(&self.ffmpeg_bin.to_string_lossy()));
        for arg in self.build_args() {
            parts.push(shell_escape(&arg));
        }
        parts.join(" ")
    }
}

fn shell_escape(s: &str) -> String {
    if s.is_empty()
        || s.bytes()
            .any(|b| b.is_ascii_whitespace() || matches!(b, b'\'' | b'"' | b'$' | b'`' | b'\\'))
    {
        format!("'{}'", s.replace('\'', "'\\''"))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_vaapi_args_with_geometry_and_audio() {
        let mut cfg = FfmpegConfig::new(PathBuf::from("/tmp/out.mp4"), ResolvedEncoder::Vaapi);
        cfg.geometry = Some(Geometry::new(100, 200, 1281, 721));
        cfg.fps = 30;
        cfg.audio = true;

        let args = cfg.build_args();
        assert!(args
            .windows(2)
            .any(|w| w == ["-vaapi_device", "/dev/dri/renderD128"]));
        assert!(args.windows(2).any(|w| w == ["-framerate", "30"]));
        assert!(args.windows(2).any(|w| w == ["-f", "pulse"]));
        assert!(args.windows(2).any(|w| w == ["-i", DEFAULT_AUDIO_SOURCE]));
        assert!(args
            .windows(2)
            .any(|w| w == ["-vf", "crop=1280:720:100:200,format=nv12,hwupload"]));
        assert!(args.windows(2).any(|w| w == ["-c:v", "h264_vaapi"]));
        assert!(args.windows(2).any(|w| w == ["-c:a", "aac"]));
        assert_eq!(args.last().unwrap(), "/tmp/out.mp4");
    }

    #[test]
    fn builds_nvenc_args_without_audio() {
        let cfg = FfmpegConfig::new(PathBuf::from("/tmp/nv.mp4"), ResolvedEncoder::Nvenc);
        let args = cfg.build_args();
        assert!(!args.iter().any(|a| a == "-vaapi_device"));
        assert!(!args.iter().any(|a| a == "pulse"));
        assert!(args.windows(2).any(|w| w == ["-vf", "format=yuv420p"]));
        assert!(args.windows(2).any(|w| w == ["-c:v", "h264_nvenc"]));
        assert!(args.windows(2).any(|w| w == ["-preset", "fast"]));
    }

    #[test]
    fn builds_software_fallback_args() {
        let mut cfg = FfmpegConfig::new(PathBuf::from("/tmp/sw.mp4"), ResolvedEncoder::Software);
        cfg.geometry = Some(Geometry::new(0, 0, 1920, 1080));
        let args = cfg.build_args();
        assert!(args
            .windows(2)
            .any(|w| w == ["-vf", "crop=1920:1080:0:0,format=yuv420p"]));
        assert!(args.windows(2).any(|w| w == ["-c:v", "libx264"]));
        assert!(args.windows(2).any(|w| w == ["-preset", "ultrafast"]));
    }
}

#[test]
fn wayland_passes_logical_geometry_once() {
    let mut cfg = FfmpegConfig::new("out.mp4".into(), ResolvedEncoder::Vaapi);
    cfg.capture_input = CaptureInput::Wayland;
    cfg.geometry = Some(Geometry::new(900, 550, 300, 200));
    let args = cfg.build_args();
    assert!(args.windows(2).any(|p| p == ["-g", "900,550 300x200"]));
    assert!(!args
        .iter()
        .any(|a| a.contains("crop") || a.contains("kmsgrab") || a.contains("audio")));
}
