"""Dynamic workspaces, awkward moments, monitor changes and disabling.

Run with DYNAMIC=true.
"""
import glob
import os
import subprocess
import sys
import time

from common import HERE, OUT, empty, js, visible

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

# --- Dynamic workspaces, combined mode: workspace n shows 2n-1 and 2n ---
for i, title in enumerate('ABC'):
    open_window(title, i)
check('dynamic: three windows give four workspaces', js(count) == 4, js(count))
for w in range(4):
    js(f'T.go({w}); await T.sleep(700)')
    got = desktop(f'dynamic-{w + 1}')
    check(f'dynamic: workspace {w + 1}', got == [{str(2 * w + 1)}, {str(2 * w + 2)}], got)
js('T.go(2); await T.sleep(700)')
close_window('B')       # The workspace in the middle goes away; C moves to position 2.
got = desktop('dynamic-removed')
check('dynamic: after removing workspace 2, window C shows the second position',
      js(count) == 3 and js('return global.workspace_manager.get_active_workspace_index()') == 1
      and got == [{'3'}, {'4'}], got)
check('dynamic: slots of the removed workspace are released',
      js('return T.mindo._slots.size') == 6, js('return [...T.mindo._slots.keys()]'))
js(f'T.Main.overview.show(); await T.sleep(1000); await T.shot("{OUT}/dynamic-overview.png")')
check('dynamic: overview', '3' in names(f'{OUT}/dynamic-overview.png', 0))
close_window('A')       # Removed while the overview is open.
got = desktop('dynamic-overview-removed')
check('dynamic: workspace removed with the overview open',
      max(visible(f'{OUT}/dynamic-overview-removed.png', 0).items(), key=lambda i: i[1] if i[0] else 0)[0] == '1', got)
js('T.Main.overview.hide(); await T.sleep(800)')
for title in list(windows):
    close_window(title)

# --- Fixed workspaces for the rest ---
js('''new T.Gio.Settings({schema_id: "org.gnome.mutter"}).set_boolean("dynamic-workspaces", false);
      new T.Gio.Settings({schema_id: "org.gnome.desktop.wm.preferences"}).set_int("num-workspaces", 3);
      await T.sleep(1000); T.go(0); await T.sleep(1000)''')

# Fast repeated switches, without waiting for the animation.
js('for (let i = 0; i < 30; i++) { T.go(i % 3); await T.sleep(70); } T.go(1); await T.sleep(900)')
got = desktop('fast')
check('fast switching ends on the right image', got == [{'3'}, {'4'}], got)
check('no leftover actors', js('return T.Main.layoutManager._backgroundGroup.get_n_children()') == 2)

# Switching inside the overview.
js(f'''T.Main.overview.show(); await T.sleep(900); T.go(2); await T.sleep(900);
      T.Main.overview.hide(); await T.sleep(900)''')
got = desktop('overview-switch')
check('switch inside the overview', got == [{'5'}, {'6'}], got)

# Touchpad gesture: swipe half way, then cancel, then complete.
js(f'''T.go(0); await T.sleep(900);
    const wa = T.Main.wm._workspaceAnimation, tr = {{confirmSwipe() {{}}}};
    wa._switchWorkspaceBegin(tr, 0); wa._switchWorkspaceUpdate(tr, 0.5); await T.frame();
    await T.shot("{OUT}/gesture-half.png");
    wa._switchWorkspaceEnd(tr, 200, 0); await T.sleep(500); await T.shot("{OUT}/gesture-cancel.png");
    wa._switchWorkspaceBegin(tr, 0); wa._switchWorkspaceUpdate(tr, 0.5); await T.frame();
    await T.burst("{OUT}/gesture-end", () => wa._switchWorkspaceEnd(tr, 200, 1), 900);''')
check('gesture: half way shows both', [names(f'{OUT}/gesture-half.png', m) for m in (0, 1)] == [{'1', '3'}, {'2', '4'}])
check('gesture: cancelled', [names(f'{OUT}/gesture-cancel.png', m) for m in (0, 1)] == [{'1'}, {'2'}])
bad = frames('gesture-end', [{'1', '3'}, {'2', '4'}])
check('gesture: completed, no wrong frame', not bad and desktop('gesture-done') == [{'3'}, {'4'}], bad)

# Wallpaper change during a switch and with the overview open: only old or new
# images may appear. Crossfades blend two colours, so test for blank areas.
js(f'''T.go(0); await T.sleep(900); T.St.Settings.get().slow_down_factor = 8;
    await T.burst("{OUT}/rotate-switch", () => {{ T.mindo.next(); T.go(1); }}, 3000);
    T.St.Settings.get().slow_down_factor = 1; await T.sleep(7000);''')
blank = [p for p in glob.glob(f'{OUT}/rotate-switch-*.png') for m in (0, 1) if empty(p, m) > 0.3]
check('wallpaper change during a switch: no blank frame', not blank, blank)
got = desktop('rotate-switch')
check('wallpaper change during a switch', got == [{'9'}, {'10'}], got)
js('T.Main.overview.show(); await T.sleep(800); T.mindo.next(); await T.sleep(1800)')
got = desktop('rotate-overview')
check('wallpaper change with the overview open', '3' in got[0] and '4' in got[1], got)
js('T.Main.overview.hide(); await T.sleep(900)')
got = desktop('rotate-after')
check('desktop after that', got == [{'3'}, {'4'}], got)

# A missing file keeps the old image and does not stop the others.
js('''const c = T.mindo._config; c.images = [...c.images]; T.savedImages = [...c.images];
      const at = k => (T.mindo._slots.get(k).slotNumber + T.mindo._offset + 6) % c.images.length;
      c.images[at("w1m0")] = "/nonexistent.png"; c.images[at("w0m0")] = "/nonexistent.png";
      T.mindo.next(); await T.sleep(4500)''')
got = desktop('missing')
check('missing image: old one stays, the rest change', got == [{'3'}, {'10'}], got)
js('T.go(2); await T.sleep(900)')
got = desktop('missing-hidden')
check('missing image: later slots still load', got == [{'11'}, {'12'}], got)
js('''T.mindo._config.images = T.savedImages; T.go(1); await T.sleep(900);
      T.mindo.next(); await T.sleep(4500)''')

# Monitor unplugged and plugged back is not possible with persistent virtual
# monitors; rebuild everything the way the Shell does on that signal.
js('T.Main.layoutManager._monitorsChanged(); await T.sleep(1500)')
got = desktop('monitors')
check('backgrounds rebuilt on monitors-changed', got == [{'3'}, {'4'}], got)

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
got = desktop('enabled-again')
check('enabled again', got == [{'1'}, {'2'}], got)

print(f'{len(failures)} failures')
sys.exit(bool(failures))
