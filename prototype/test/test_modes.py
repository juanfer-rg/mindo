"""Checks which image is drawn on every slot, in every place, in every mode.

Uses images of a single known colour, so each pixel identifies its image.
"""
import glob
import sys

from common import OUT, js, visible

W, MONITORS, WORKSPACES = 1920, 2, 3
failures = []


def expected(mode, workspace, monitor):
    return str({'workspace': workspace, 'monitor': monitor,
                'combined': workspace * MONITORS + monitor}[mode] + 1)


def check(what, ok, detail=''):
    print(('ok   ' if ok else 'FAIL ') + what, detail if not ok else '')
    if not ok:
        failures.append(what)


js('await T.sleep(1500); T.Main.overview.hide(); await T.sleep(800)')
for mode in ('workspace', 'monitor', 'combined'):
    js(f'T.go(0); await T.sleep(700); T.mindo.setMode("{mode}"); await T.sleep(1800)')
    used = set()

    # 1. Desktop.
    for w in range(WORKSPACES):
        js(f'T.go({w}); await T.sleep(700); await T.shot("{OUT}/{mode}-desktop-{w + 1}.png")')
        for m in range(MONITORS):
            seen = visible(f'{OUT}/{mode}-desktop-{w + 1}.png', m)
            used |= seen.keys() - {None}
            want = expected(mode, w, m)
            check(f'{mode}: desktop, workspace {w + 1}, monitor {m + 1}',
                  seen.get(want, 0) > 0.8 and set(seen) <= {want, None}, seen)
    check(f'{mode}: number of wallpapers', len(used) ==
          {'workspace': 3, 'monitor': 2, 'combined': 6}[mode], used)

    # 2. Switch animation, slowed down and captured back to back, plus 400 ms
    # after it ends to catch a wrong image when the animation is removed.
    for a, b in ((0, 1), (1, 2), (2, 0), (0, 2)):
        prefix = f'{OUT}/{mode}-switch-{a + 1}{b + 1}'
        n = js(f'''T.go({a}); await T.sleep(900);
            T.St.Settings.get().slow_down_factor = 12;
            const n = await T.burst("{prefix}", () => T.go({b}), 3600);
            T.St.Settings.get().slow_down_factor = 1; return n''')
        bad, mixed = [], 0
        for path in sorted(glob.glob(prefix + '-*.png')):
            for m in range(MONITORS):
                names = set(visible(path, m)) - {None}
                allowed = {expected(mode, a, m), expected(mode, b, m)}
                mixed += len(names) == 2
                if not names or not names <= allowed:
                    bad.append((path.rsplit('/', 1)[1], m, names))
        last = [set(visible(sorted(glob.glob(prefix + '-*.png'))[-1], m)) - {None} for m in range(MONITORS)]
        check(f'{mode}: switch {a + 1}->{b + 1}, {n} frames, {mixed} showing both', not bad and
              (mode == 'monitor' or mixed) and
              last == [{expected(mode, b, m)} for m in range(MONITORS)], (bad[:4], last))

    # 3. Overview, opening, open and closing.
    for w in range(WORKSPACES):
        prefix = f'{OUT}/{mode}-overview-{w + 1}'
        js(f'''T.go({w}); await T.sleep(900);
            T.St.Settings.get().slow_down_factor = 6;
            await T.burst("{prefix}-opening", () => T.Main.overview.show(), 1800);
            await T.shot("{prefix}.png");
            await T.burst("{prefix}-closing", () => T.Main.overview.hide(), 1800);
            T.St.Settings.get().slow_down_factor = 1;''')
        bad = []
        for path in glob.glob(prefix + '*.png'):
            for m in range(MONITORS):
                seen = {k: v for k, v in visible(path, m).items() if k}
                near = {expected(mode, i, m) for i in range(WORKSPACES) if abs(i - w) <= 2}
                want = expected(mode, w, m)
                if not set(seen) <= near or max(seen, key=seen.get, default=None) != want:
                    bad.append((path.rsplit('/', 1)[1], m, seen))
        check(f'{mode}: overview on workspace {w + 1}', not bad, bad[:4])

print(f'{len(failures)} failures')
sys.exit(bool(failures))
