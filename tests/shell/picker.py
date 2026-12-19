"""Helpers for the scripts that use the picker."""
import os
import time

from common import js

TRACE = os.environ['MINDO_PICKER_TRACE']


def until(condition, what, seconds=10):
    end = time.time() + seconds
    while not (value := condition()):
        if time.time() > end:
            raise TimeoutError(what)
        time.sleep(0.01)
    return value


def events():
    """(milliseconds, name) of everything but the frames, since the last clear."""
    if not os.path.exists(TRACE):
        return []
    lines = [line.rstrip('\n').split(' ', 1) for line in open(TRACE) if line.endswith('\n')]
    return [(int(at) / 1000, name) for at, name in lines if not name.startswith('frame')]


def frames():
    """(frame time, presentation time) of every animated frame, in milliseconds."""
    lines = [line.split() for line in open(TRACE) if line.endswith('\n')]
    return sorted({(int(line[2]) / 1000, int(line[3]) / 1000) for line in lines if line[1] == 'frame'})


def clear():
    open(TRACE, 'w').close()


def wait_for(name, count=1):
    return until(lambda: (found := [at for at, event in events() if event.startswith(name)])[count - 1:] and found,
                 f'{name} in {events()}')[count - 1]


def windows():
    return js('''return global.get_window_actors().map(a => a.meta_window)
        .filter(w => w.title === "Mindo")
        .map(w => ({pid: w.get_pid(), fullscreen: w.is_fullscreen(), focus: w.has_focus(),
                    monitor: w.get_monitor()}))''')


def open_picker():
    """Presses the shortcut. Returns the milliseconds until every card is on the screen."""
    clear()
    start = js('const t = T.GLib.get_monotonic_time(); await T.press("Super_L", "w"); return t / 1000')
    elapsed = wait_for('complete') - start
    wait_until_usable()
    return elapsed


def wait_until_usable():
    # Keys pressed before would go to the window below.
    until(lambda: any(w['fullscreen'] and w['focus'] for w in windows()), f'the focus in {windows()}')
    # Meanwhile the Shell shows it at another size, and a click would miss.
    until(lambda: js('return T.Main.wm._mapping.size === 0'), 'the opening animation ends')


def close_picker():
    pid = next(window['pid'] for window in windows() if window['fullscreen'])
    js('await T.press("Escape")')
    until(lambda: not os.path.exists(f'/proc/{pid}'), 'the picker ends')
