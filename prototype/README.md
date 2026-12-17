# Mindo prototype

A minimal GNOME Shell 50 extension that draws a different wallpaper per
workspace, per monitor, or per combination of both. It exists to prove the
approach; the final extension will take its images from the Mindo service.

## Configuration

`mindo@juanfer-rg.github.io/config.json` is read when the extension is enabled:

| Key | Meaning |
|---|---|
| `mode` | `workspace`, `monitor` or `combined` |
| `interval` | Seconds between automatic changes; `0` turns them off |
| `images` | Absolute paths. With an empty list the system wallpaper is kept |

## How it works

Every wallpaper in the Shell is drawn by a `BackgroundManager`. The extension
overrides the method that creates its actor and gives it the image of a *slot*
instead of the system one. The slot comes from the monitor and the workspace:

| Place | Where the workspace comes from |
|---|---|
| Desktop | The active workspace |
| Workspace switch animation | `WorkspaceBackground` in `workspaceAnimation.js` |
| Overview | The `Workspace` being built, in `workspace.js` |
| Copies made by other extensions, such as Blur my Shell | The active workspace |

Details that matter:

- A new image replaces the old one only once it is fully loaded.
- On a workspace switch the desktop keeps its actor and only changes its
  content. A new actor makes the Shell rebuild the desktop context menu, which
  costs about 5 ms per monitor.
- Backgrounds that are no longer used are disposed explicitly, instead of
  waiting for the JavaScript garbage collector.

## Tests

The tests run in a headless GNOME Shell with its own D-Bus buses, home folder,
XDG directories and dconf database. They never touch the real session. They need
Python 3 with PyGObject and Pillow.

```bash
python3 test/make_images.py /tmp/mindo-images
WALLPAPER=/tmp/mindo-images/system.png test/run.sh /tmp/mindo-work \
    /tmp/mindo-images/config.json python3 test/test_modes.py /tmp/mindo-images/colours.json
```

| Script | What it checks |
|---|---|
| `test_modes.py` | The image shown in the three places, in the three modes |
| `test_scenarios.py` | Dynamic workspaces, gestures, changes mid-animation, disabling. Run with `DYNAMIC=true` |
| `measure.py` | Memory, CPU and frame timing |
| `evidence.py` | Screenshots of every mode |

Set `EXTENSIONS="uuid uuid"` to load other extensions next to it.
