"""Dynamic workspaces, awkward moments, monitor changes and disabling.

Run with DYNAMIC=true.
"""
import glob
import os
import re
import subprocess
import sys
import time

from gi.repository import Gio, GLib

from common import HERE, OUT, empty, expected, js, mindo, restart_service, settle, status, stop_service, visible, visible_at_the_end

UUID = 'mindo@juanfer-rg.github.io'
failures = []


def names(path, monitor, minimum=0.004):
    return {k for k, v in visible(path, monitor).items() if k and v > minimum}


def check(what, ok, detail=''):
    print(('ok   ' if ok else 'FAIL ') + what, '' if ok else detail)
    if not ok:
        failures.append(what)


def desktop(label):
    js(f'await T.shot("{OUT}/{label}.png")')
    return [names(f'{OUT}/{label}.png', m) for m in (0, 1)]


def shows(label, workspace):
    """Whether both monitors show what the service wants on a workspace."""
    settle()
    want = expected()
    got = desktop(label)
    return got == [{want[workspace, m]} for m in (0, 1)], (got, want)


def frames(label, allowed):
    """Frames of a burst with no known image, or with one not allowed."""
    bad = []
    for path in sorted(glob.glob(f'{OUT}/{label}-*.png')):
        for m in (0, 1):
            seen = names(path, m)
            if not seen or not seen <= allowed[m]:
                bad.append((os.path.basename(path), m, seen))
    return bad


env = dict(os.environ, WAYLAND_DISPLAY='wayland-0', GDK_BACKEND='wayland', GSK_RENDERER='cairo')
windows = {}


def shot(label):
    js(f'await T.shot("{OUT}/{label}.png")')
    return f'{OUT}/{label}.png'


def set_monitors(number, swapped=False, scale=1.0):
    """Turns the virtual monitors on and off, as the display settings do."""
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)

    def call(method, parameters=None):
        return bus.call_sync(
            'org.gnome.Mutter.DisplayConfig', '/org/gnome/Mutter/DisplayConfig',
            'org.gnome.Mutter.DisplayConfig', method, parameters, None, 0, -1, None)

    serial, monitors, _, _ = call('GetCurrentState').unpack()
    found = []
    for (connector, *_), modes, _ in sorted(monitors, key=lambda m: m[0][0]):
        found.append((connector, modes[0][0]))
    found = found[:number]
    if swapped:
        found.reverse()
    # The scale is for the second one.
    logical = [(1920 * i, 0, scale if i else 1.0, 0, i == 0, [(connector, mode, {})])
               for i, (connector, mode) in enumerate(found)]
    call('ApplyMonitorsConfig', GLib.Variant(
        '(uua(iiduba(ssa{sv}))a{sv})', (serial, 1, logical, {})))
    js('await T.sleep(1500)')


def open_window(title, workspace):
    js(f'T.go({workspace}); await T.sleep(600)')
    windows[title] = subprocess.Popen(
        [sys.executable, f'{HERE}/window.py', title], env=env, stderr=subprocess.DEVNULL)
    for _ in range(50):
        if js(f'return global.get_window_actors().some(a => a.meta_window.title === "{title}")'):
            break
        time.sleep(0.1)
    time.sleep(0.8)


def close_window(title):
    windows.pop(title).terminate()
    time.sleep(1.8)


js('await T.sleep(1500); T.Main.overview.hide(); await T.sleep(800)')
count = 'return global.workspace_manager.n_workspaces'

# --- Dynamic workspaces ---
for i, title in enumerate('ABC'):
    open_window(title, i)
check('dynamic: three windows give four workspaces', js(count) == 4, js(count))
for w in range(4):
    js(f'T.go({w}); await T.sleep(700)')
    check(f'dynamic: workspace {w + 1}', *shows(f'dynamic-{w + 1}', w))
settle()
check('dynamic: eight different wallpapers', len(set(expected().values())) == 8, expected())
js('T.go(2); await T.sleep(700)')
before = expected()
close_window('B')       # The workspace in the middle goes away; C moves to position 2.
check('dynamic: after removing workspace 2, window C shows the second position',
      js(count) == 3 and js('return global.workspace_manager.get_active_workspace_index()') == 1
      and shows('dynamic-removed', 1)[0] and expected()[1, 0] == before[1, 0], expected())
check('dynamic: slots of the removed workspace are released',
      js('return T.mindo._wallpapers._shown.size') == 6)
js(f'T.Main.overview.show(); await T.sleep(1000); await T.shot("{OUT}/dynamic-overview.png")')
check('dynamic: overview', expected()[1, 0] in names(f'{OUT}/dynamic-overview.png', 0))
close_window('A')       # Removed while the overview is open.
settle()
got = desktop('dynamic-overview-removed')
seen = {k: v for k, v in visible(f'{OUT}/dynamic-overview-removed.png', 0).items() if k}
check('dynamic: workspace removed with the overview open',
      max(seen, key=seen.get) == expected()[0, 0], (seen, expected()))
js('T.Main.overview.hide(); await T.sleep(800)')
for title in list(windows):
    close_window(title)

# --- Fixed workspaces for the rest ---
js('''new T.Gio.Settings({schema_id: "org.gnome.mutter"}).set_boolean("dynamic-workspaces", false);
      new T.Gio.Settings({schema_id: "org.gnome.desktop.wm.preferences"}).set_int("num-workspaces", 3);
      await T.sleep(1000); T.go(0); await T.sleep(1000)''')
settle()
want = expected()


def both(*workspaces):
    return [{want[w, m] for w in workspaces} for m in (0, 1)]


# Fast repeated switches, without waiting for the animation.
js('for (let i = 0; i < 30; i++) { T.go(i % 3); await T.sleep(70); } T.go(1); await T.sleep(900)')
got = desktop('fast')
check('fast switching ends on the right image', got == both(1), got)
check('no leftover actors', js('return T.Main.layoutManager._backgroundGroup.get_n_children()') == 2)

# Switching inside the overview.
js(f'''T.Main.overview.show(); await T.sleep(900); T.go(2); await T.sleep(900);
      T.Main.overview.hide(); await T.sleep(900)''')
got = desktop('overview-switch')
check('switch inside the overview', got == both(2), got)

# Touchpad gesture: swipe half way, then cancel, then complete.
js(f'''T.go(0); await T.sleep(900);
    const wa = T.Main.wm._workspaceAnimation, tr = {{confirmSwipe() {{}}}};
    wa._switchWorkspaceBegin(tr, 0); wa._switchWorkspaceUpdate(tr, 0.5); await T.frame();
    await T.shot("{OUT}/gesture-half.png");
    wa._switchWorkspaceEnd(tr, 200, 0); await T.sleep(500); await T.shot("{OUT}/gesture-cancel.png");
    wa._switchWorkspaceBegin(tr, 0); wa._switchWorkspaceUpdate(tr, 0.5); await T.frame();
    await T.burst("{OUT}/gesture-end", () => wa._switchWorkspaceEnd(tr, 200, 1), 900);''')
check('gesture: half way shows both', [names(f'{OUT}/gesture-half.png', m) for m in (0, 1)] == both(0, 1))
check('gesture: cancelled', [names(f'{OUT}/gesture-cancel.png', m) for m in (0, 1)] == both(0))
bad = frames('gesture-end', both(0, 1))
check('gesture: completed, no wrong frame', not bad and desktop('gesture-done') == both(1), bad)

# Wallpaper change during a switch and with the overview open: only old or new
# images may appear. Crossfades blend two colours, so test for blank areas.
js('T.go(0); await T.sleep(900); T.St.Settings.get().slow_down_factor = 8')
mindo('next')
js(f'''await T.burst("{OUT}/rotate-switch", () => T.go(1), 3000);
    T.St.Settings.get().slow_down_factor = 1; await T.sleep(7000);''')
blank = [p for p in glob.glob(f'{OUT}/rotate-switch-*.png') for m in (0, 1) if empty(p, m) > 0.3]
check('wallpaper change during a switch: no blank frame', not blank, blank)
check('wallpaper change during a switch', *shows('rotate-switch', 1))
js('T.Main.overview.show(); await T.sleep(800)')
mindo('next')
settle()
want = expected()
got = desktop('rotate-overview')
check('wallpaper change with the overview open', all(want[1, m] in got[m] for m in (0, 1)), got)
js('T.Main.overview.hide(); await T.sleep(900)')
check('desktop after that', *shows('rotate-after', 1))

# A file that cannot be loaded keeps the old image and does not stop the others.
js('''const w = T.mindo._wallpapers;
      const rows = [...w._wanted].map(([key, path]) => {
          const [index, connector] = key.split("/");
          return [Number(index) + 1, connector, path];
      });
      T.savedRows = rows;
      // Workspace 2 takes the images of workspace 1, except on the first monitor.
      const row = (n, c) => rows.find(r => r[0] === n && r[1] === c);
      const [first, second] = w._connectors();
      w.show([[2, first, "/nonexistent.jpg"], [2, second, row(1, second)[2]],
          [1, first, "/nonexistent.jpg"], [1, second, row(1, second)[2]],
          [3, first, row(1, first)[2]], [3, second, row(1, second)[2]]]);
      await T.sleep(5000)''')
got = desktop('missing')
check('missing image: old one stays, the rest change', got == [{want[1, 0]}, {want[0, 1]}], (got, want))
js('T.go(2); await T.sleep(900)')
got = desktop('missing-hidden')
check('missing image: later slots still load', got == [{want[0, 0]}, {want[0, 1]}], got)
js('T.mindo._wallpapers.show(T.savedRows); T.go(1); await T.sleep(900)')
settle()

# --- A workspace that disappears in the middle of a change ---
# Every delay hits another step of the loading.
workspaces = 'new T.Gio.Settings({schema_id: "org.gnome.desktop.wm.preferences"}).set_int("num-workspaces", %d)'
for delay in (0, 30, 60, 120, 250, 1300, 1500):
    js(f'{workspaces % 3}; await T.sleep(500)')
    settle()
    js('T.go(2); await T.sleep(700)')
    old = expected()
    mindo('next')
    js(f'await T.sleep({delay}); {workspaces % 2}; await T.sleep(500)')
    ok, detail = shows(f'removed-{delay}', 1)
    js('T.go(0); await T.sleep(700)')
    also, more = shows(f'removed-{delay}-other', 0)
    new = expected()
    changed = all(old[key] != new[key] for key in new)
    check(f'workspace removed {delay} ms after asking for a change: the rest change',
          ok and also and changed, (detail, more, old, new))
js(f'{workspaces % 3}; await T.sleep(500); T.go(1); await T.sleep(700)')
settle()

# --- A monitor that goes away and comes back ---
def shell_errors():
    """JS errors that went through Mindo or a background change. With a monitor
    gone, the Shell logs some of its own, which do not count."""
    with open(f'{OUT}/shell.log', errors='replace') as log:
        reports = re.split('JS ERROR|Exception in callback', log.read())[1:]
    return sum(any(mark in report.split('(gnome-shell:')[0] for mark in ('mindo@', 'background.js'))
               for report in reports)


errors = shell_errors()
before = expected()
set_monitors(1)
check('monitor removed', js('return T.Main.layoutManager.monitors.length') == 1)
settle()
check('monitor removed: no errors in the Shell', shell_errors() == errors, shell_errors() - errors)
after = expected()
check('monitor removed: the other one keeps its wallpapers',
      after == {(w, 0): before[w, 0] for w in range(3)}, (before, after))
check('monitor removed: desktop', names(shot('monitor-removed'), 0) == {after[1, 0]})
mindo('next')
settle()
set_monitors(2)
settle()
js('T.Main.overview.show(); await T.sleep(1500)')
errors = shell_errors()
set_monitors(1)
settle()
set_monitors(2)
settle()
js('T.Main.overview.hide(); await T.sleep(1500)')
check('monitor removed in the overview: no errors in the Shell', shell_errors() == errors,
      shell_errors() - errors)
after = expected()
check('monitor back: six different wallpapers', len(after) == 6 and len(set(after.values())) == 6, after)
for w in (0, 2, 1):
    js(f'T.go({w}); await T.sleep(700)')
    check(f'monitor back: workspace {w + 1}', *shows(f'monitor-back-{w + 1}', w))
set_monitors(2, swapped=True)
settle()
check('monitors swapped: each one keeps its wallpapers',
      expected() == {(w, 1 - m): name for (w, m), name in after.items()}
      or expected() == after, (after, expected()))
check('monitors swapped: desktop', *shows('monitors-swapped', 1))
set_monitors(2)
settle()

# --- The service restarts, or stops ---
before = expected()
restart_service()
settle()
check('service restarted: same wallpapers', expected() == before)
mindo('next')
check('service restarted: still connected', *shows('service-restarted', 1))
stop_service(kill=True)
js(f'await T.burst("{OUT}/service-killed", () => {{}}, 1000); await T.sleep(2000)')
check('service killed: the images stay for a while', desktop('service-killed')[0] != {'system'})
restart_service(stop=False)
settle()
check('service killed and started: desktop', *shows('service-killed-started', 1))
stop_service()
js('await T.sleep(8000)')
got = desktop('service-stopped')
check('service stopped: system wallpaper', got == [{'system'}, {'system'}], got)
restart_service(stop=False)
check('service started again', *shows('service-started', 1))

# --- Disabling, in three different moments ---
disable = f'T.Main.extensionManager.disableExtension("{UUID}")'
enable = f'T.Main.extensionManager.enableExtension("{UUID}"); await T.sleep(2500)'
originals = '''const b = await import("resource:///org/gnome/shell/ui/background.js");
    return /mindo|ext\\./i.test(Object.getOwnPropertyNames(b.BackgroundManager.prototype)
        .map(n => String(b.BackgroundManager.prototype[n])).join())'''
system = [{'system'}, {'system'}]

js(f'{disable}; await T.sleep(2500)')
got = desktop('disabled')
check('disabled: system wallpaper back on the desktop', got == system, got)
check('disabled: methods restored', js(originals) is False)
js(f'await T.burst("{OUT}/disabled-switch", () => T.go(2), 600)')
check('disabled: switch animation', not frames('disabled-switch', system))
js(f'T.Main.overview.show(); await T.sleep(900)')
got = desktop('disabled-overview')
check('disabled: overview', got == system, got)
js('T.Main.overview.hide(); await T.sleep(900)')

js(f'{enable}; T.Main.overview.show(); await T.sleep(900); {disable}; await T.sleep(2500)')
got = desktop('disabled-in-overview')
check('disabled with the overview open', got == system, got)
js('T.Main.overview.hide(); await T.sleep(900)')
check('and the desktop after closing it', desktop('disabled-in-overview-after') == system)

js(f'{enable}; T.St.Settings.get().slow_down_factor = 6; T.go(0); await T.sleep(500); {disable}; await T.sleep(3500); T.St.Settings.get().slow_down_factor = 1; await T.sleep(1500)')
got = desktop('disabled-in-switch')
check('disabled during a switch', got == system, got)

js(enable)
check('enabled again', *shows('enabled-again', 0))

# --- Monitor mode without the extension ---
mindo('mode', 'monitor')
settle()
want = expected()
js(f'{disable}; await T.sleep(9000)')
got = desktop('spanned')
check('spanned: one wallpaper per monitor', got == [{want[0, 0]}, {want[0, 1]}], (got, want))
check('spanned: reported', status()['display'] == 'spanned')
set_monitors(2, scale=1.25)
js('await T.sleep(3000)')
path = shot('spanned-scaled')
check('spanned: with another scale', names(path, 0) == {want[0, 0]} and
      # It is narrower now, and the screenshot has the highest scale.
      want[0, 1] in visible_at_the_end(path), path)
set_monitors(2)
js(f'{enable}')
settle()
check('spanned: the extension takes over', *shows('spanned-over', 0))
settings = 'return new T.Gio.Settings({schema_id: "org.gnome.desktop.background"}).get_string("picture-options")'
check('spanned: original setting back', js(settings) == 'zoom', js(settings))

print(f'{len(failures)} failures')
sys.exit(bool(failures))
