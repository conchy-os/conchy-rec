# Conchy Rec (`conchy-rec`)

Standalone screen recorder for **Conchy OS**, built in pure Rust around external `ffmpeg` with automatic VA-API, NVENC, and software (`libx264`) encoder fallback.

## Features

- **Hardware-accelerated encoding**: Automatically probes VA-API (`/dev/dri/renderD128` + `h264_vaapi`) and NVIDIA NVENC (`h264_nvenc`), falling back cleanly to `libx264 -preset ultrafast`.
- **Region recording**: Accepts `X,Y WxH` geometry directly from `conchy-shot --select` (or `slurp`).
- **Audio capture**: Optional `--audio` flag captures desktop monitor audio via PipeWire / PulseAudio (`@DEFAULT_MONITOR@`).
- **Runtime state & status bar integration**: Tracks active recordings in `$XDG_RUNTIME_DIR/conchy-rec.json` so `conchy-rec --status`, `conchy-rec --stop`, and `conchy-shell` can query and cleanly finalize recordings via `SIGINT`.

## Usage

```sh
# Record full screen with auto-detected encoder (saves to ~/Videos/conchy-rec-YYYYMMDD-HHMMSS.mp4)
conchy-rec

# Record a region selected via conchy-shot
conchy-rec --geometry "$(conchy-shot --select)" --audio --fps 60

# Inspect the resolved ffmpeg command without recording
conchy-rec --dry-run --encoder vaapi --geometry "100,200 1280x720" --audio

# Query recording status (JSON)
conchy-rec --status

# Stop an active recording cleanly (SIGINT)
conchy-rec --stop
```
