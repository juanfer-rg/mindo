"""Opening time, frame timing and memory of the picker.

Use it with real images and their thumbnails: FOLDER=… CACHE=…
"""
import os
import re
import statistics

from common import OUT, js, settle
from picker import clear, close_picker, events, frames, open_picker, wait_for, windows

MOVES = {
    'one by one': 'for (let i = 0; i < 40; i++) { await T.press("Right"); await T.sleep(250); }',
    # Like a key held down, 30 times per second.
    'held key': 'for (let i = 0; i < 300; i++) await T.press("Right");',
    'wheel': 'for (let i = 0; i < 12; i++) { await T.wheel(i % 3 ? 10 : -10); await T.sleep(300); }',
    'pages': 'for (let i = 0; i < 25; i++) { await T.press("Page_Down"); await T.sleep(400); }',
}


def memory():
    pid = windows()[0]['pid']
    pss = int(re.search(r'^Pss:\s+(\d+)', open(f'/proc/{pid}/smaps_rollup').read(), re.M)[1])
    gpu = {}
    for fd in os.listdir(f'/proc/{pid}/fdinfo'):
        try:
            text = open(f'/proc/{pid}/fdinfo/{fd}').read()
        except OSError:
            continue
        if client := re.search(r'drm-client-id:\s+(\d+)', text):
            gpu[client[1]] = sum(map(int, re.findall(r'drm-memory-(?:vram|gtt):\s+(\d+) KiB', text)))
    return f'{pss // 1024} MiB PSS, {sum(gpu.values()) // 1024} MiB of graphics'


def move(script):
    """Interval between the frames that reached the screen, while moving."""
    clear()
    js(f'await T.sleep(50); {script} await T.sleep(900)', 180)
    # Only the frames of the same animation: between two of them nothing moves.
    names = events()
    starts = [at for at, name in names if name == 'animation starts']
    ends = [at for at, name in names if name == 'animation ends']
    steps = []
    for start, end in zip(starts, ends, strict=True):
        shown = [presented for at, presented in frames() if start <= at <= end]
        steps += [b - a for a, b in zip(shown, shown[1:])]
    late = [step for step in steps if step > 25]
    return (f'{len(steps)} frames, {1000 / statistics.mean(steps):.1f} per second, '
            f'{len(late)} late ({100 * len(late) / len(steps):.2f} %), worst {max(steps):.0f} ms, {[round(step) for step in late[:8]]}')


js('''await T.sleep(1500); T.Main.overview.hide(); await T.sleep(800);
    T.device("POINTER_DEVICE").notify_absolute_motion(T.GLib.get_monotonic_time(), 900, 560)''')
settle()
times = []
for _ in range(10):
    times.append(open_picker())
    js('await T.sleep(600)')
    close_picker()
print('opening, ms:', *(round(t) for t in times), '| median', round(statistics.median(times)), flush=True)

for blur in ('with blur', 'without blur'):
    open_picker()
    js('await T.press("Home"); await T.sleep(1000)')
    print(f'{blur}: {memory()} when open', flush=True)
    for name, script in MOVES.items():
        print(f'{blur}, {name}: {move(script)}', flush=True)
    print(f'{blur}: {memory()} after moving', flush=True)
    clear()
    js(f'await T.sleep(800); await T.shot("{OUT}/{blur.replace(" ", "-")}.png"); await T.press("Control_L", "b"); await T.sleep(800)')
    close_picker()
