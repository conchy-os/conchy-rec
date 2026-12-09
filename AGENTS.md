# Conchy Rec (`conchy-rec`) — Agent Guidelines

`conchy-rec` is the standalone screen recorder for **Conchy OS**, driving external `ffmpeg` with VA-API, NVENC, and software (`libx264`) fallback encoding, PipeWire/PulseAudio monitor audio capture, `conchy-shot --select` geometry compatibility, and runtime state tracking in `$XDG_RUNTIME_DIR/conchy-rec.json`.

## Shared Conchy OS Rules

- **Rolling release**: Conchy OS follows a rolling-release model — do not introduce version numbers or release-version branches in repo docs or workflows (beyond required `Cargo.toml` metadata).
- **Pure Rust**: All our own code is written in pure Rust. Never introduce GTK or Qt dependencies.
- **One utility = one task**: Keep `conchy-rec` strictly scoped to screen recording orchestration, encoder selection, `ffmpeg` invocation, and runtime recording state management. Do not pull compositor, region-selection overlay (`conchy-shot`), portal, or bar (`conchy-shell`) responsibilities into this crate.
- **Target distributions**: **Void Linux (`glibc` / `runit` / `xbps`)** is the primary target; **Arch Linux** is secondary.
- **Branching model**: Single long-lived branch `main`. Create short-lived PR branches when needed and delete them after merge.
- **Roadmap workflow**: Cross-repo milestones and task statuses are tracked in `conchy-os/ROADMAP.md` and `conchy-os/roadmap.json` inside the `conchy-os` repository; follow [`../conchy-os/.agents/skills/conchy-dev/SKILL.md`](../conchy-os/.agents/skills/conchy-dev/SKILL.md).
- **Comment language**: Write all code comments and docstrings in **English**.

## Safety & Session Isolation Rules

- **NEVER touch the user's live desktop session**: Do not start real screen recordings on the host display or send signals to processes outside isolated test harnesses.
- **Isolate runtime & home directories in tests**: Always point `XDG_RUNTIME_DIR`, `XDG_CONFIG_HOME`, `XDG_VIDEOS_DIR`, and `HOME` to temporary directories before running CLI integration tests. Use `--dry-run` or a mock `ffmpeg` script (`CONCHY_REC_FFMPEG`) in tests.
- **Never use `pkill -f` matching your own command**: A pattern matching your own shell or command line will kill the executing shell itself.
- **Never load unverified `.so` files**: Do not inject or `LD_PRELOAD` unverified shared objects.

## Repository Specifics

- **No sibling path dependencies**: `Cargo.toml` must not depend on sibling repositories via local `path = "../..."` dependencies.
- **Dual crate layout**: `src/lib.rs` exports `conchy_rec`, and `src/main.rs` is the thin CLI entry point (`conchy-rec`) importing from `conchy_rec`.
- **CLI**:
  - `conchy-rec [--geometry "X,Y WxH"] [--output <path>] [--audio] [--fps 60] [--encoder auto|vaapi|nvenc|software] [--dry-run]`
  - `conchy-rec --status`: Prints JSON recording status (`{"recording":true,...}` or `{"recording":false}`) from `$XDG_RUNTIME_DIR/conchy-rec.json` for `conchy-shell` and scripts.
  - `conchy-rec --stop`: Sends `SIGINT` to the active recording PID so `ffmpeg` finalizes the MP4 cleanly, and cleans up the runtime state file.
- **Runtime state**: `$XDG_RUNTIME_DIR/conchy-rec.json` stores `pid`, `output`, `started_at`, `geometry`, `encoder`, `fps`, and `audio`.
- **Region selection integration**: Accepts `"X,Y WxH"` geometry directly from `conchy-shot --select` (e.g. `conchy-rec --geometry "$(conchy-shot --select)"`).

## Build & Verification

Always run these before finishing any change:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
