"""Helpers for the test scripts that run next to the isolated Shell."""
import json
import os
import re
import signal
import subprocess
import sys
import time
from collections import Counter

import gi
gi.require_version('Gio', '2.0')
from gi.repository import Gio, GLib
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.environ['OUT']
PID = os.environ['SHELL_PID']
_bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def js(code, timeout=120):
    reply = _bus.call_sync(
        'io.github.juanfer_rg.MindoTest', '/io/github/juanfer_rg/MindoTest',
        'io.github.juanfer_rg.MindoTest', 'Eval', GLib.Variant('(s)', (code,)),
        None, Gio.DBusCallFlags.NONE, timeout * 1000, None)
    reply = json.loads(reply.unpack()[0])
    if not reply['ok']:
        raise RuntimeError(reply['error'])
    return reply['result']


def mindo(*args):
    subprocess.run(['mindo', *map(str, args)], check=True, capture_output=True)


def status():
    return json.loads(subprocess.check_output(['mindo', 'status', '--json']))


SERVICE = {'pid': int(os.environ['SERVICE_PID'])}


def stop_service(kill=False):
    pid = SERVICE['pid']
    os.kill(pid, signal.SIGKILL if kill else signal.SIGTERM)
    while os.path.exists(f'/proc/{pid}/exe'):
        time.sleep(0.05)


def restart_service(stop=True):
    if stop:
        stop_service()
    with open(f'{OUT}/service.log', 'a') as log:
        SERVICE['pid'] = subprocess.Popen(['mindo-service'], stderr=log).pid
    while subprocess.run(['mindo', 'status'], capture_output=True).returncode:
        time.sleep(0.05)


def settle():
    """Waits until what the service wants is on display and the fades are over."""
    js("""const w = () => T.mindo._wallpapers;
        const done = () => w()._wanted.size && !w()._loading && !w()._waitId &&
            [...w()._shown].every(([k, b]) => b.path === w()._wanted.get(k)) &&
            w()._shown.size === w()._wanted.size;
        await T.sleep(250);
        for (let i = 0; i < 400 && !done(); i++)
            await T.sleep(50);
        if (!done())
            throw new Error(`not settled: ${[...w()._wanted]} / ${[...w()._shown].map(([k, b]) => [k, b.path])}`);
        await T.sleep(150);""")


def expected():
    """What the service says: {(workspace, monitor), both from 0: image name}"""
    monitors = js("return T.mindo._wallpapers._connectors()")
    workspaces = js('return global.workspace_manager.n_workspaces')
    result = {}
    for item in status()['wallpapers']:
        name = os.path.splitext(os.path.basename(item['image']))[0]
        for w in range(workspaces):
            for m, connector in enumerate(monitors):
                if item['workspace'] in (None, w + 1) and item['monitor'] in (None, connector):
                    result[w, m] = name
    return result


def memory():
    """PSS of the Shell and graphics memory owned by it, in MiB."""
    with open(f'/proc/{PID}/smaps_rollup') as f:
        pss = int(re.search(r'^Pss:\s+(\d+)', f.read(), re.M)[1]) / 1024
    gpu, seen = 0, set()
    for fd in os.listdir(f'/proc/{PID}/fdinfo'):
        try:
            text = open(f'/proc/{PID}/fdinfo/{fd}').read()
        except OSError:
            continue
        client = re.search(r'drm-client-id:\s+(\d+)', text)
        if not client or client[1] in seen:
            continue
        seen.add(client[1])
        gpu += sum(int(v) for v in re.findall(r'drm-memory-(?:vram|gtt):\s+(\d+) KiB', text)) / 1024
    return {'pss': round(pss), 'gpu': round(gpu)}


def cpu_seconds(pid=PID):
    fields = open(f'/proc/{pid}/stat').read().rsplit(')', 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK')


RECORD = '''const stop = T.record(); {} const r = stop();
    return {{views: r.views, gaps: r.gaps}}'''


def summary(data):
    cpu = sorted(c for v in data['views'] for c in v['cpu'])
    # Only the frames that follow another one of the same animation.
    steps = [b - a for v in data['views']
             for a, b, moving in zip(v['at'], v['at'][1:], v['moving']) if moving]
    late = [s for s in steps if s > 25]        # 60 Hz is 16.7 ms
    pick = lambda q: round(cpu[min(len(cpu) - 1, int(len(cpu) * q))], 1) if cpu else 0
    return {'frames': len(cpu), 'late': len(late), 'late_%': round(100 * len(late) / max(1, len(steps)), 1),
            'worst_step_ms': round(max(steps, default=0)), 'late_steps': [round(s) for s in late[:12]], 'cpu_ms_p50/p95/max': [pick(.5), pick(.95), pick(1)],
            'stalls>16ms': sum(g > 16 for g in data['gaps']), 'worst_stall_ms': round(max(data['gaps'], default=0))}


COLOURS = {}
if sys.argv[-1].endswith('.json'):
    COLOURS = {n: tuple(c) for n, c in json.load(open(sys.argv[-1])).items()}
W = 1920


def identify(pixel):
    for name, colour in COLOURS.items():
        if max(abs(a - b) for a, b in zip(pixel, colour)) <= 6:
            return name
    return None


def visible(path, monitor):
    """Images seen on a monitor, with the share of sampled pixels of each."""
    im = Image.open(path).convert('RGB').crop((monitor * W, 60, (monitor + 1) * W, 1080))
    px = im.load()
    count = Counter(identify(px[x, y]) for x in range(4, W, 16) for y in range(4, 1020, 16))
    total = sum(count.values())
    return {k: v / total for k, v in count.items() if v / total > 0.004}


def visible_at_the_end(path):
    """Images in the last pixels on the right, whatever the size."""
    im = Image.open(path).convert('RGB')
    return {identify(im.getpixel((im.width - 40, y))) for y in range(100, im.height // 2, 20)}


def empty(path, monitor):
    """Share of a monitor with nothing drawn, or only the fallback colour."""
    im = Image.open(path).convert('RGB').crop((monitor * W, 60, (monitor + 1) * W, 1080))
    px = im.load()
    points = [px[x, y] for x in range(4, W, 16) for y in range(4, 1020, 16)]
    return sum(max(p) - min(p) <= 6 and max(p) < 60 for p in points) / len(points)
