use std::fmt;
use std::path::Path;
use std::process::Command;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

pub const DEFAULT_VAAPI_DEVICE: &str = "/dev/dri/renderD128";

/// User-facing encoder selection flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EncoderChoice {
    #[default]
    Auto,
    Vaapi,
    Nvenc,
    Software,
}

/// Concrete resolved H.264 encoder backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResolvedEncoder {
    Vaapi,
    Nvenc,
    Software,
}

impl ResolvedEncoder {
    pub fn resolve(choice: EncoderChoice, probe: &EncoderProbe) -> Self {
        match choice {
            EncoderChoice::Vaapi => Self::Vaapi,
            EncoderChoice::Nvenc => Self::Nvenc,
            EncoderChoice::Software => Self::Software,
            EncoderChoice::Auto => {
                if probe.vaapi_device_exists && probe.has_vaapi_encoder {
                    Self::Vaapi
                } else if probe.has_nvidia_device && probe.has_nvenc_encoder {
                    Self::Nvenc
                } else {
                    Self::Software
                }
            }
        }
    }

    pub const fn ffmpeg_codec(self) -> &'static str {
        match self {
            Self::Vaapi => "h264_vaapi",
            Self::Nvenc => "h264_nvenc",
            Self::Software => "libx264",
        }
    }
}

impl fmt::Display for ResolvedEncoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Vaapi => write!(f, "vaapi"),
            Self::Nvenc => write!(f, "nvenc"),
            Self::Software => write!(f, "software"),
        }
    }
}

/// Hardware and `ffmpeg` encoder availability probe result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EncoderProbe {
    pub vaapi_device_exists: bool,
    pub has_vaapi_encoder: bool,
    pub has_nvidia_device: bool,
    pub has_nvenc_encoder: bool,
}

impl EncoderProbe {
    /// Probe local device nodes and `ffmpeg -hide_banner -encoders` output.
    /// Never fails: missing devices or missing `ffmpeg` simply yield `false`.
    pub fn detect(ffmpeg_bin: &Path, vaapi_device: &Path) -> Self {
        let vaapi_device_exists = vaapi_device.exists();
        let has_nvidia_device =
            Path::new("/dev/nvidiactl").exists() || Path::new("/dev/nvidia0").exists();

        let (has_vaapi_encoder, has_nvenc_encoder) = probe_ffmpeg_encoders(ffmpeg_bin);

        Self {
            vaapi_device_exists,
            has_vaapi_encoder,
            has_nvidia_device,
            has_nvenc_encoder,
        }
    }
}

/// Parse `ffmpeg -hide_banner -encoders` output for `h264_vaapi` and `h264_nvenc`.
pub fn parse_ffmpeg_encoders(stdout: &str) -> (bool, bool) {
    let mut has_vaapi = false;
    let mut has_nvenc = false;

    for line in stdout.lines() {
        let trimmed = line.trim();
        let mut parts = trimmed.split_whitespace();
        let Some(_flags) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        if name == "h264_vaapi" {
            has_vaapi = true;
        } else if name == "h264_nvenc" {
            has_nvenc = true;
        }
    }

    (has_vaapi, has_nvenc)
}

fn probe_ffmpeg_encoders(ffmpeg_bin: &Path) -> (bool, bool) {
    let Ok(output) = Command::new(ffmpeg_bin)
        .args(["-hide_banner", "-encoders"])
        .output()
    else {
        return (false, false);
    };

    if !output.status.success() {
        return (false, false);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_ffmpeg_encoders(&stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_prefers_vaapi_then_nvenc_then_software() {
        let both = EncoderProbe {
            vaapi_device_exists: true,
            has_vaapi_encoder: true,
            has_nvidia_device: true,
            has_nvenc_encoder: true,
        };
        assert_eq!(
            ResolvedEncoder::resolve(EncoderChoice::Auto, &both),
            ResolvedEncoder::Vaapi
        );

        let nvenc_only = EncoderProbe {
            vaapi_device_exists: false,
            has_vaapi_encoder: true,
            has_nvidia_device: true,
            has_nvenc_encoder: true,
        };
        assert_eq!(
            ResolvedEncoder::resolve(EncoderChoice::Auto, &nvenc_only),
            ResolvedEncoder::Nvenc
        );

        let none = EncoderProbe::default();
        assert_eq!(
            ResolvedEncoder::resolve(EncoderChoice::Auto, &none),
            ResolvedEncoder::Software
        );
    }

    #[test]
    fn explicit_choice_overrides_probe() {
        let empty = EncoderProbe::default();
        assert_eq!(
            ResolvedEncoder::resolve(EncoderChoice::Vaapi, &empty),
            ResolvedEncoder::Vaapi
        );
        assert_eq!(
            ResolvedEncoder::resolve(EncoderChoice::Nvenc, &empty),
            ResolvedEncoder::Nvenc
        );
        assert_eq!(
            ResolvedEncoder::resolve(EncoderChoice::Software, &empty),
            ResolvedEncoder::Software
        );
    }

    #[test]
    fn parses_ffmpeg_encoders_list() {
        let sample = "\
Encoders:
 V..... = Video
 ------
 V....D libx264              libx264 H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10
 V....D h264_vaapi           H.264/AVC (VAAPI) (codec h264)
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder (codec h264)
";
        assert_eq!(parse_ffmpeg_encoders(sample), (true, true));
        assert_eq!(
            parse_ffmpeg_encoders("V....D libx264 H.264\n"),
            (false, false)
        );
    }
}
