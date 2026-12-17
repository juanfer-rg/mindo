"""Helpers for the test scripts that run next to the isolated Shell."""
import json
import os
import re
import sys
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


def cpu_seconds():
    fields = open(f'/proc/{PID}/stat').read().rsplit(')', 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK')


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


def empty(path, monitor):
    """Share of a monitor with nothing drawn, or only the fallback colour."""
    im = Image.open(path).convert('RGB').crop((monitor * W, 60, (monitor + 1) * W, 1080))
    px = im.load()
    points = [px[x, y] for x in range(4, W, 16) for y in range(4, 1020, 16)]
    return sum(max(p) - min(p) <= 6 and max(p) < 60 for p in points) / len(points)
