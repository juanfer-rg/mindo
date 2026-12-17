# Mindo

A wallpaper changer for GNOME that uses the images you already have. It can show
a different wallpaper per workspace, per monitor, or per combination of both.
It is written in Rust, with a small GNOME Shell extension that only draws, and is
inspired by [Variety](https://github.com/varietywalls/variety).

**Mindo is under development and cannot be used yet.** The core library is
ready; the service, the `mindo` command, the extension and the wallpaper picker
come next.

## Modes

| Mode | Wallpapers | With 2 monitors and 3 workspaces |
|---|---|---|
| `workspace` | One per workspace, the same on every monitor | 3 |
| `monitor` | One per monitor, the same on every workspace | 2 |
| `combined` | One per workspace and monitor | 6 |

## Contents

| Path | What it is |
|---|---|
| `crates/mindo-core` | Modes, configuration, image selection and image cache, without any desktop dependency |
| `prototype` | The GNOME Shell extension that proved the idea, with its tests |

## Building

You need a recent stable Rust toolchain. There are no system libraries to
install.

```bash
cargo test
```

Before sending a change:

```bash
cargo fmt --check
```

```bash
cargo clippy --all-targets -- -D warnings
```

To keep the build files somewhere else, set `CARGO_TARGET_DIR`.

## Files

| File | Contents |
|---|---|
| `~/.config/mindo/config.toml` | What you choose |
| `~/.local/state/mindo/state.json` | What Mindo remembers: the current images and the position in the order |
| `~/.cache/mindo` | Prepared images. It can be deleted at any time |

The `XDG_*` variables are respected. All the settings, with their defaults:

```toml
mode = "workspace"      # workspace, monitor or combined
interval = "15m"        # seconds, minutes or hours: 30s, 15m, 2h. At least 5s
order = "random"        # random or sequential
folders = []            # for example ["~/Pictures/Wallpapers"]
cache_limit_mib = 1024  # at least 64
```

## Image cache

The desktop never loads the original images. Mindo crops and reduces each one to
the size of the monitor, as the `zoom` option of GNOME does, and keeps the result.
To measure it with your own images:

```bash
cargo run --release --example measure_cache -- FOLDER CACHE_DIR 2 1024 1920x1080 t512
```

The arguments are the folder, where to write, the background threads, the limit
in MiB and the sizes: one per monitor size, and `t512` for thumbnails of 512
pixels.

## License

[GPL-3.0](LICENSE)
