# Mindo

A wallpaper changer for GNOME that uses the images you already have. It can show
a different wallpaper per workspace, per monitor, or per combination of both.
It is written in Rust, with a small GNOME Shell extension that only draws.

![Two monitors and three workspaces with six different wallpapers](docs/screenshots/combined.jpg)

*Two monitors and three workspaces in the `combined` mode. Each row is a workspace.*

**It needs GNOME 50 on a 64-bit PC (amd64): today, Ubuntu 26.04 LTS.**
The packages are in [Releases](https://github.com/juanfer-rg/mindo/releases):
see [Install](#install).

| Picker | Settings |
|---|---|
| ![The picker, a carousel with the images](docs/screenshots/picker.jpg) | ![The settings window, with the mode and the time between changes](docs/screenshots/settings-general.jpg) |

## Features

- **Your images:** JPEG and PNG from up to 5 folders, with the ones inside them.
- **Three modes:** a wallpaper per workspace, per monitor, or per combination of
  both. Each place can have a fixed image or a folder of its own.
- **Automatic changes:** from every 5 seconds to hours, in random order or by
  name, with pause.
- **Picker:** a full screen carousel with search, opened with `Super+W`.
- **At hand:** a button in the top bar, a settings window and the `mindo` command.
- **Light:** the images are reduced to the size of each monitor before they are
  shown.

## Install

| System | GNOME Shell | Package |
|---|---|---|
| Ubuntu 26.04 LTS, 64-bit PC (amd64) | 50 | Yes |
| Ubuntu 26.10, Debian testing | 51 | Not yet |
| Debian 13 | 48 | No |
| Ubuntu 24.04 LTS, Debian 12 | 46, 43 | No |

The extension uses internal parts of GNOME Shell that change in every version,
so `apt` refuses the package where GNOME Shell is not 50. To upgrade Ubuntu to a
version with another GNOME, Mindo has to be removed first, or `apt` removes it.

1. Download `mindo_<version>_amd64.deb` from
   [Releases](https://github.com/juanfer-rg/mindo/releases).
2. In a terminal, in the folder where you downloaded it:

   ```bash
   sudo apt install ./mindo_<version>_amd64.deb
   ```

To check the download first, get `SHA256SUMS` from the same release:

```bash
sha256sum -c SHA256SUMS
```

You can also [build the package](#building-the-package) yourself.

### First steps

The package does not change the settings of any user. Each one turns Mindo on
once:

1. Log out and in again, so that GNOME Shell finds the extension.
2. Open **Mindo** from the applications and press **Turn On**.
3. In Folders, add the ones with your images.
4. In General, choose the mode and turn on **Start With the Session**.

### Upgrading and removing

With a newer package, the service restarts by itself. GNOME Shell keeps the
previous extension until you log out.

To remove it:

```bash
sudo apt remove mindo
```

The service stops and your wallpaper comes back. The button stays in the top bar
until you log out. Your settings stay, also with `purge`, so installing it again
continues where you left it. `/usr/share/doc/mindo/README.Debian` tells how to
delete them too.

### If you installed it from the source

The copy in `/usr/local` goes before the package, and the package warns about
it. Remove it with `scripts/uninstall.sh`, without `--purge`, then log out and in
again and turn Mindo on. Your settings stay.

## Modes

| Mode | Wallpapers | With 2 monitors and 3 workspaces |
|---|---|---|
| `workspace` | One per workspace, the same on every monitor | 3 |
| `monitor` | One per monitor, the same on every workspace | 2 |
| `combined` | One per workspace and monitor | 6 |

The wallpaper of a workspace belongs to its position: 1, 2, 3…

Mindo needs GNOME Shell 50 for its extension. Without the extension, only the
`monitor` mode works: Mindo joins one image per monitor into a single one, and
puts your wallpaper back when it stops.

## Install from the source

For the whole system, under `/usr/local`. The script builds Mindo as your user
and asks for your password only to copy the files:

```bash
scripts/install.sh
```

Log out and in again, so that GNOME Shell finds the extension. Then:

```bash
gnome-extensions enable mindo@juanfer-rg.github.io
```

Open **Mindo** from the applications to choose your folders and the rest.

`scripts/uninstall.sh` removes everything, and your wallpaper comes back.

## Settings

Open them from the applications, from the button in the top bar or with
`mindo settings`.

| Section | What you choose |
|---|---|
| General | The mode, the time between changes, the order, and starting with the session |
| Places | What each workspace, monitor or combination of both shows: the general folders, a fixed image, or a folder of its own |
| Folders | The general folders, 5 at most |
| History | The images shown lately, up to 60, to show one again |
| Picker | Its shortcut, or none, and the blur |

A fixed image stays until you choose something else for that place. Each mode
keeps its own places.

Mindo reads 5 folders at most, counting the general ones and the ones of the
places. The folders inside another one are part of it and do not count. If the
configuration file has more, Mindo reads the first 5 and tells which ones it
leaves out, without removing them from the file.

![The places of two monitors and three workspaces](docs/screenshots/settings-places.jpg)

The button in the top bar shows the previous or the next wallpapers, pauses the
changes, and opens the picker and the settings.

![The menu of the button in the top bar](docs/screenshots/menu.jpg)

## Picker

`Super+W`, `mindo picker`, or the right button on the launcher of Mindo, opens a
full screen carousel with all the images.
The selected one is previewed behind, with or without blur.

| Action | Keyboard | Mouse |
|---|---|---|
| Move | `←` `→`, `Page Up`, `Page Down`, `Home`, `End` | Wheel, slider, or click a card |
| Search by file name | Type | |
| Choose the workspace | `↑` `↓` | Buttons |
| Choose the monitor | `Tab` | Buttons |
| Apply | `Enter` | Click the central card, or Apply |
| Pause or resume the automatic changes | `Ctrl+P` | Button |
| Blur | `Ctrl+B` | Button |
| Close | `Esc` | Button |

To change the shortcut, or to have none, go to the Picker section of the
settings. GNOME asks once for permission to read the new combination.

## Commands

| Command | Action |
|---|---|
| `mindo next`, `mindo previous` | Change the wallpapers |
| `mindo pause`, `mindo resume`, `mindo toggle` | Control the automatic changes. The pause is remembered |
| `mindo interval 30s` | Set the time between changes: `30s`, `15m`, `2h`. At least 5 seconds |
| `mindo mode combined` | Choose the mode: `workspace`, `monitor` or `combined` |
| `mindo order sequential` | Choose the order: `random` or `sequential` |
| `mindo set IMAGE --workspace 2 --monitor eDP-1` | Show an image until the next change. Without the options, everywhere |
| `mindo folder add PATH` | Manage the folders, 5 at most: `add`, `remove` or `list` |
| `mindo place folder PATH --workspace 2` | What a place always shows: `general`, `image PATH` or `folder PATH`. It takes the same options as `set` |
| `mindo picker` | Open the picker |
| `mindo settings` | Open the settings |
| `mindo autostart on` | Start with the session, or not: `on` or `off` |
| `mindo status` | Show the current state. Add `--json` for scripts |

Any command that changes something starts the service if it is not running. To
stop it, and go back to your wallpaper:

```bash
systemctl --user stop mindo.service
```

The time does not advance while the screen is locked or the computer is
suspended. The lock screen keeps your own wallpaper.

## How it works

```
mindo (command) ─┐
                 ├─ D-Bus ── mindo-service ── D-Bus ── GNOME Shell extension
mindo-picker ────┘
```

The service decides which image goes where, prepares it and then sleeps until the
next event. The extension tells it which monitors and workspaces exist, and draws.
New images replace the old ones only once they are loaded, and never in the middle
of a workspace switch.

| Path | What it is |
|---|---|
| `crates/mindo-core` | Modes, configuration, image selection and image cache, without any desktop dependency |
| `crates/mindo` | The service and the `mindo` command |
| `crates/mindo-picker` | The picker and the settings window, with GTK 4 and libadwaita. They only run while they are open |
| `extension` | The GNOME Shell extension, with the button and the shortcut |
| `data` | The icons, the launchers, the systemd unit and the D-Bus service files |
| `debian` | The Debian package |
| `docs/screenshots` | The images of this README, with landscapes drawn for it |
| `tests/package` | Tests of the package in disposable containers |
| `tests/shell` | Tests of the extension in an isolated GNOME Shell: see its [README](tests/shell/README.md) |

## Building

You need a recent stable Rust toolchain. The picker also needs the
development files of GTK 4 and libadwaita 1.7: `libgtk-4-dev` and
`libadwaita-1-dev`, and `glib-compile-schemas` to install. The tests also need `dbus-daemon` and `gsettings`.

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

### Building the package

With `podman` or `docker`, and without installing anything else. It builds the
last commit in a clean Ubuntu 26.04 container, checks the package with `lintian`
and leaves it in `dist`:

```bash
scripts/build-deb.sh
```

To test it in disposable containers, with `podman` and Python 3 with Pillow. It
installs, upgrades, removes and purges the package with several users, checks
that other systems refuse it, and runs the tests of the extension on it:

```bash
tests/package/run.sh dist/mindo_<version>_amd64.deb
```

To install the one that you built:

```bash
sudo apt install ./dist/mindo_<version>_amd64.deb
```

### Publishing a version

Change the version in `Cargo.toml` and `debian/changelog`, describe it in
`CHANGELOG.md`, write its notes in `docs/releases/<version>.md`, and push a tag:

```bash
git tag v<version>
```

```bash
git push origin v<version>
```

[`release.yml`](.github/workflows/release.yml) builds and tests it, and leaves
the package and its checksum in a draft release, to review and publish.

## Files

| File | Contents |
|---|---|
| `~/.config/mindo/config.toml` | What you choose |
| `~/.local/state/mindo` | What Mindo remembers: the current images, the position in the order, and your wallpaper while the extension is missing |
| `~/.cache/mindo` | Prepared images. It can be deleted at any time |

The `XDG_*` variables are respected. After editing the configuration by hand,
restart the service. All the settings, with their defaults:

```toml
mode = "workspace"      # workspace, monitor or combined
interval = "15m"        # seconds, minutes or hours: 30s, 15m, 2h. At least 5s
order = "random"        # random or sequential
folders = []            # 5 at most, for example ["~/Pictures/Wallpapers"]
cache_limit_mib = 1024  # at least 64
picker_blur = true      # the preview of the picker

# One for each place that does not use the general folders. The mode decides
# whether it needs a workspace, a monitor or both. It shows an image or a
# folder.
# [[places]]
# workspace = 2
# folder = "~/Pictures/Mountains"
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

[GPL-3.0](LICENSE), also for the screenshots and their landscapes.
