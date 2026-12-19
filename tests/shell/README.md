# Tests of the extension

They run the real service and the real extension in a headless GNOME Shell with
its own D-Bus buses, home folder, XDG directories and dconf database. They never
touch the real session. They need Python 3 with PyGObject and Pillow.

```bash
python3 tests/shell/make_images.py /tmp/mindo-images
```

```bash
tests/shell/run.sh /tmp/mindo-work /tmp/mindo-images python3 tests/shell/test_modes.py /tmp/mindo-images/colours.json
```

| Script | What it checks |
|---|---|
| `test_modes.py` | The image shown on the desktop, in the workspace switch and in the overview, in the three modes |
| `test_scenarios.py` | Dynamic workspaces, gestures, changes in the middle of an animation, monitors that come and go, restarts of the service, disabling. Run it with `DYNAMIC=true` |
| `test_picker.py` | The picker: every slot in every mode with the keyboard alone, and every slot of the combined mode with the mouse alone |
| `test_settings.py` | The button, the settings window, the shortcut and the import from Variety |
| `measure_settings.py` | Opening time, memory and idle CPU of the settings window, and the menu of the button. Run it with real images and `CACHE=…` |
| `measure.py` | Memory, CPU and frame timing. Run it with real images: `FOLDER=… ORDER=random` |
| `measure_overview.py` | Frame timing of the overview with and without Mindo, in alternate rounds |
| `measure_picker.py` | Opening time, frame timing and memory of the picker. Run it with real images and `CACHE=…`, a folder with their thumbnails |
| `evidence.py` | Screenshots of every mode |

Set `EXTENSIONS="uuid uuid"` to load other extensions next to it. The options are
described in `run.sh`.
