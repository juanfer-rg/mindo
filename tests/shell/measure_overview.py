"""Frame timing of the overview with and without Mindo, in alternate rounds.

Use it with real images: FOLDER=… ORDER=random. An optional argument is the
number of rounds.
"""
import glob
import os
import sys
import time

from common import RECORD, SERVICE, cpu_seconds, js, settle, status, summary

UUID = 'mindo@juanfer-rg.github.io'
ROUNDS = int(sys.argv[1]) if len(sys.argv) > 1 else 5
CYCLES = '''for (let i = 0; i < 30; i++) {
    T.Main.overview.show(); await T.sleep(500); T.Main.overview.hide(); await T.sleep(500); }'''


def wait_for_thumbnails():
    """They use the processor, so nothing is measured until all of them exist."""
    images = status()['images']
    cache = f"{os.environ['XDG_CACHE_HOME']}/mindo"
    while len(glob.glob(f'{cache}/*-t512-*.jpg')) < images:
        time.sleep(0.5)
    busy = -1
    while (now := cpu_seconds(SERVICE['pid'])) > busy:
        busy = now
        time.sleep(1)


def enable(on):
    js(f'T.Main.extensionManager.{"enable" if on else "disable"}Extension("{UUID}"); await T.sleep(3000)')
    if on:
        settle()


js('await T.sleep(1500); T.Main.overview.hide(); await T.sleep(800)')
settle()
wait_for_thumbnails()
totals = {False: [0, 0, 0], True: [0, 0, 0]}
for round_ in range(ROUNDS):
    for on in (False, True) if round_ % 2 else (True, False):
        enable(on)
        js(RECORD.format(CYCLES.replace('30', '3')))        # warm up
        data = js(RECORD.format(CYCLES))
        result = summary(data)
        steps = sum(sum(v['moving'][:-1]) for v in data['views'])
        total = totals[on]
        total[0] += result['late']
        total[1] += steps
        total[2] = max(total[2], result['worst_step_ms'])
        print('with Mindo   ' if on else 'without Mindo', result, flush=True)
for on, (late, steps, worst) in totals.items():
    print(f'{"with Mindo" if on else "without Mindo"}: {late} of {steps} late, '
          f'{100 * late / steps:.2f} %, worst {worst} ms')
