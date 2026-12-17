"""Memory, CPU and frame timing. Use it with real images: FOLDER=… ORDER=random."""
import json
import time

from common import OUT, SERVICE, cpu_seconds, js, memory, mindo, settle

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


def service_memory():
    with open(f"/proc/{SERVICE['pid']}/smaps_rollup") as f:
        text = f.read()
    return {name: round(int(text.split(f'{name}:')[1].split()[0]) / 1024, 1) for name in ('Rss', 'Pss')}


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
for mode in ('monitor', 'workspace', 'combined'):
    mindo('mode', mode)
    settle()
    switches()              # draw every slot once
    time.sleep(5)
    show(f'{mode}: memory MiB', memory())
show('combined: idle CPU %', idle())
show('combined: switches', switches())
show('combined: overview', overview())

# Wait for the thumbnails, which use the processor, to be ready.
busy = cpu_seconds(SERVICE['pid'])
while True:
    time.sleep(35)
    now = cpu_seconds(SERVICE['pid'])
    if now - busy < 0.1:
        break
    busy = now
start = cpu_seconds(SERVICE['pid'])
time.sleep(60)
show('service: idle CPU %', round(100 * (cpu_seconds(SERVICE['pid']) - start) / 60, 3))
show('service: memory MiB', service_memory())

mindo('interval', '5s')
start, service_start = cpu_seconds(), cpu_seconds(SERVICE['pid'])
time.sleep(60)
show('every 5 s: CPU %', round(100 * (cpu_seconds() - start) / 60, 1))
show('every 5 s: service CPU %', round(100 * (cpu_seconds(SERVICE['pid']) - service_start) / 60, 1))
series, data = [], {'views': [], 'gaps': []}
for _ in range(12):
    part = js(RECORD.format('await T.sleep(10000);'))
    data['views'] += part['views']
    data['gaps'] += part['gaps']
    series.append(memory())
show('every 5 s: frames', summary(data))
show('every 5 s: PSS every 10 s', [m['pss'] for m in series])
show('every 5 s: GPU every 10 s', [m['gpu'] for m in series])
# Long enough for several changes, with pauses like the ones of a person.
data = js(RECORD.format("""for (let i = 1; i <= 120; i++) {
    T.go(i % 3); await T.sleep(i % 5 ? 450 : 1500); }"""))
show('every 5 s: switches', summary(data))
mindo('pause')
time.sleep(10)
show('service after changes: memory MiB', service_memory())


def cooling(label):
    start = time.time()
    for seconds in (5, 15, 30, 60, 120):
        time.sleep(max(0, start + seconds - time.time()))
        show(f'{label}: memory MiB after {seconds} s', memory())


cooling('paused')
js(f'T.Main.extensionManager.disableExtension("{uuid}")')
cooling('off again')
json.dump(results, open(f'{OUT}/measure.json', 'w'), indent=1)
