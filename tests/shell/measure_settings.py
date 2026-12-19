"""Opening time, memory and idle processor use of the settings window, and what
the menu of the top bar costs.

Use it with real images and their thumbnails: FOLDER=… CACHE=…
"""
import re
import statistics
import time

from common import OUT, SERVICE, cpu_seconds, js, settle
from picker import clear, until, wait_for

MENU = '''const menu = T.mindo._indicator._button.menu;
    const times = [];
    for (let i = 0; i < 20; i++) {
        const start = T.GLib.get_monotonic_time();
        menu.open(); await T.frame();
        times.push((T.GLib.get_monotonic_time() - start) / 1000);
        await T.sleep(400); menu.close(); await T.sleep(400);
    }
    return times;'''
WINDOW = '''return global.get_window_actors().map(a => a.meta_window)
    .filter(w => w.get_wm_class() === "io.github.juanfer_rg.Mindo.Settings").map(w => w.get_pid())'''
CLOSE = 'global.get_window_actors().forEach(a => a.meta_window.delete(global.get_current_time()))'

js('await T.sleep(1500); T.Main.overview.hide(); await T.sleep(800)')
settle()
times = js(MENU)
print('menu, ms until its first frame: median', round(statistics.median(times), 1), 'worst', round(max(times), 1), flush=True)

opening = []
for _ in range(8):
    clear()
    start = js('const t = T.GLib.get_monotonic_time(); T.mindo._indicator._openSettings(); return t / 1000')
    opening.append(wait_for('status') - start)
    js('await T.sleep(1000)')
    [pid] = js(WINDOW)
    if len(opening) < 8:
        js(CLOSE)
        until(lambda: not js(WINDOW), 'it closes')
print('opening, ms until it shows the state:', *map(round, opening), '| median', round(statistics.median(opening)))
pss = re.search(r'^Pss:\s+(\d+)', open(f'/proc/{pid}/smaps_rollup').read(), re.M)[1]
print('memory:', int(pss) // 1024, 'MiB PSS')
before = [cpu_seconds(pid), cpu_seconds(SERVICE['pid'])]
time.sleep(20)
after = [cpu_seconds(pid), cpu_seconds(SERVICE['pid'])]
print('open and idle, CPU % of the window and of the service:', *(round(100 * (b - a) / 20, 2) for a, b in zip(before, after)))
js(CLOSE)
