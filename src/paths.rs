use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Local};

pub const STATE_FILE_NAME: &str = "conchy-rec.json";

/// Resolve the runtime state file path: `$XDG_RUNTIME_DIR/conchy-rec.json`,
/// falling back to the system temp directory if `XDG_RUNTIME_DIR` is unset.
pub fn runtime_state_path() -> PathBuf {
    runtime_state_path_with(env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from))
}

pub fn runtime_state_path_with(xdg_runtime_dir: Option<PathBuf>) -> PathBuf {
    if let Some(dir) = xdg_runtime_dir.filter(|p| !p.as_os_str().is_empty()) {
        dir.join(STATE_FILE_NAME)
    } else {
        env::temp_dir().join(STATE_FILE_NAME)
    }
}

/// Resolve the default output path: `<videos_dir>/conchy-rec-YYYYMMDD-HHMMSS.mp4`.
pub fn default_output_path() -> Result<PathBuf> {
    let videos_dir = resolve_videos_dir()?;
    Ok(default_output_path_at(&videos_dir, Local::now()))
}

pub fn default_output_path_at(videos_dir: &Path, now: DateTime<Local>) -> PathBuf {
    let filename = format!("conchy-rec-{}.mp4", now.format("%Y%m%d-%H%M%S"));
    videos_dir.join(filename)
}

/// Resolve the user's Videos directory respecting `XDG_VIDEOS_DIR`,
/// `~/.config/user-dirs.dirs`, and `$HOME/Videos`.
pub fn resolve_videos_dir() -> Result<PathBuf> {
    let xdg_videos = env::var_os("XDG_VIDEOS_DIR").map(PathBuf::from);
    let xdg_config_home = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = env::var_os("HOME").map(PathBuf::from);
    resolve_videos_dir_with(
        xdg_videos.as_deref(),
        xdg_config_home.as_deref(),
        home.as_deref(),
    )
}

pub fn resolve_videos_dir_with(
    xdg_videos_dir: Option<&Path>,
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf> {
    if let Some(dir) = xdg_videos_dir.filter(|p| !p.as_os_str().is_empty()) {
        return Ok(dir.to_path_buf());
    }

    let config_dir = xdg_config_home
        .filter(|p| !p.as_os_str().is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".config")));

    if let Some(cfg_dir) = config_dir {
        let user_dirs = cfg_dir.join("user-dirs.dirs");
        if let Ok(content) = fs::read_to_string(&user_dirs) {
            if let Some(parsed) = parse_user_dirs_videos(&content, home) {
                return Ok(parsed);
            }
        }
    }

    let home_dir = home
        .filter(|p| !p.as_os_str().is_empty())
        .context("neither XDG_VIDEOS_DIR nor HOME is set")?;
    Ok(home_dir.join("Videos"))
}

fn parse_user_dirs_videos(content: &str, home: Option<&Path>) -> Option<PathBuf> {
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(value) = line.strip_prefix("XDG_VIDEOS_DIR=") else {
            continue;
        };
        let unquoted = value.trim().trim_matches('"');
        if unquoted.is_empty() {
            continue;
        }
        if let Some(rel) = unquoted.strip_prefix("$HOME/") {
            let home_dir = home?;
            return Some(home_dir.join(rel));
        }
        if unquoted == "$HOME" {
            return home.map(Path::to_path_buf);
        }
        return Some(PathBuf::from(unquoted));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn runtime_state_uses_xdg_runtime_dir() {
        let path = runtime_state_path_with(Some(PathBuf::from("/run/user/1000")));
        assert_eq!(path, PathBuf::from("/run/user/1000/conchy-rec.json"));
    }

    #[test]
    fn runtime_state_falls_back_when_unset_or_empty() {
        let path = runtime_state_path_with(None);
        assert!(path.ends_with("conchy-rec.json"));
        let empty = runtime_state_path_with(Some(PathBuf::new()));
        assert!(empty.ends_with("conchy-rec.json"));
    }

    #[test]
    fn videos_dir_prefers_xdg_videos_dir_env() {
        let dir = resolve_videos_dir_with(
            Some(Path::new("/mnt/media/Clips")),
            Some(Path::new("/tmp/cfg")),
            Some(Path::new("/home/tester")),
        )
        .unwrap();
        assert_eq!(dir, PathBuf::from("/mnt/media/Clips"));
    }

    #[test]
    fn videos_dir_reads_user_dirs_file() {
        let tmp = env::temp_dir().join(format!("conchy-rec-paths-test-{}", std::process::id()));
        let cfg = tmp.join("config");
        fs::create_dir_all(&cfg).unwrap();
        fs::write(
            cfg.join("user-dirs.dirs"),
            "# comment\nXDG_VIDEOS_DIR=\"$HOME/Recordings\"\n",
        )
        .unwrap();

        let dir =
            resolve_videos_dir_with(None, Some(&cfg), Some(Path::new("/home/alice"))).unwrap();
        assert_eq!(dir, PathBuf::from("/home/alice/Recordings"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn videos_dir_falls_back_to_home_videos() {
        let dir = resolve_videos_dir_with(None, None, Some(Path::new("/home/bob"))).unwrap();
        assert_eq!(dir, PathBuf::from("/home/bob/Videos"));
    }

    #[test]
    fn default_output_path_formats_timestamp() {
        let ts = Local.with_ymd_and_hms(2026, 4, 15, 9, 5, 30).unwrap();
        let path = default_output_path_at(Path::new("/home/bob/Videos"), ts);
        assert_eq!(
            path,
            PathBuf::from("/home/bob/Videos/conchy-rec-20260415-090530.mp4")
        );
    }
}
