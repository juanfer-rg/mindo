"""Memory, CPU and frame timing. Usage: measure.py [--no-dispose]"""
import json
import sys
import time

from common import OUT, cpu_seconds, js, memory

RECORD = '''const stop = T.record(); {} const r = stop();
    return {{views: r.views, gaps: r.gaps}}'''


def summary(data):
    cpu = sorted(c for v in data['views'] for c in v['cpu'])
    steps = [b - a for v in data['views'] for a, b in zip(v['at'], v['at'][1:])]
    steps = [s for s in steps if s < 120]      # longer ones are idle time
    late = [s for s in steps if s > 25]        # 60 Hz is 16.7 ms
    pick = lambda q: round(cpu[min(len(cpu) - 1, int(len(cpu) * q))], 1) if cpu else 0
    return {'frames': len(cpu), 'late': len(late), 'late_%': round(100 * len(late) / max(1, len(steps)), 1),
            'worst_step_ms': round(max(steps, default=0)), 'cpu_ms_p50/p95/max': [pick(.5), pick(.95), pick(1)],
            'stalls>16ms': sum(g > 16 for g in data['gaps']), 'worst_stall_ms': round(max(data['gaps'], default=0))}


def switches():
    return summary(js(RECORD.format(
        'for (let i = 1; i <= 30; i++) { T.go(i % 3); await T.sleep(450); }')))


def overview():
    return summary(js(RECORD.format('''for (let i = 0; i < 10; i++) {
        T.Main.overview.show(); await T.sleep(500); T.Main.overview.hide(); await T.sleep(500); }''')))


def idle(seconds=15):
    time.sleep(2)
    start = cpu_seconds()
    time.sleep(seconds)
    return round(100 * (cpu_seconds() - start) / seconds, 2)


def show(name, value):
    print(f'{name:34} {value}', flush=True)
    results[name] = value


results = {}
uuid = 'mindo@juanfer-rg.github.io'
js(f'''await T.sleep(1500); T.Main.overview.hide(); await T.sleep(800);
    T.Main.extensionManager.disableExtension("{uuid}"); await T.sleep(4000); T.gc?.()''')
switches(); overview()      # warm up shaders and caches
show('off: memory MiB', memory())
show('off: idle CPU %', idle())
show('off: switches', switches())
show('off: overview', overview())

js(f'T.Main.extensionManager.enableExtension("{uuid}"); await T.sleep(1000)')
for _ in range(60):
    if js('return [...T.mindo._slots.values()].every(b => b.isLoaded)'):
        break
    time.sleep(0.5)
if '--no-dispose' in sys.argv:
    js('''const p = Object.getPrototypeOf([...T.mindo._slots.values()][0]);
        p._maybeDispose = function () {}''')
time.sleep(3)
for mode in ('monitor', 'workspace', 'combined'):
    js(f'T.mindo.setMode("{mode}"); await T.sleep(6000)')
    switches()              # draw every slot once
    show(f'{mode}: memory MiB', memory())
show('combined: idle CPU %', idle())
show('combined: switches', switches())
show('combined: overview', overview())

js('T.mindo.setInterval(5)')
start = cpu_seconds()
time.sleep(60)
show('every 5 s: CPU %', round(100 * (cpu_seconds() - start) / 60, 1))
series, data = [], {'views': [], 'gaps': []}
for _ in range(12):
    part = js(RECORD.format('await T.sleep(10000);'))
    data['views'] += part['views']
    data['gaps'] += part['gaps']
    series.append(memory())
show('every 5 s: frames', summary(data))
show('every 5 s: PSS every 10 s', [m['pss'] for m in series])
show('every 5 s: GPU every 10 s', [m['gpu'] for m in series])
data = js(RECORD.format('for (let i = 1; i <= 30; i++) { T.go(i % 3); await T.sleep(450); }'))
show('every 5 s: switches', summary(data))
js('T.mindo.setInterval(0); await T.sleep(5000)')
show('after stopping: memory MiB', memory())
js(f'T.Main.extensionManager.disableExtension("{uuid}"); await T.sleep(5000)')
show('off again: memory MiB', memory())
json.dump(results, open(f'{OUT}/measure.json', 'w'), indent=1)
