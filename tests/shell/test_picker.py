"""The wallpaper picker, with the keyboard alone and with the mouse alone.

The positions of the buttons are the ones on a 1920x1080 monitor.
"""
import os
import re
import shutil
import subprocess
import sys

from common import HERE, OUT, identify, js, mindo, settle, status, stop_service, restart_service
from PIL import Image
from picker import clear, close_picker, events, open_picker, until, wait_for, windows

UUID = 'mindo@juanfer-rg.github.io'
BLUR, PAUSE, CLOSE = (1772, 47), (1824, 47), (1868, 47)
WORKSPACES = {1: (716, 993), 2: (771, 993), 3: (827, 993), 'all': (883, 993)}
MONITORS = {'Meta-0': (1035, 993), 'Meta-1': (1108, 993), 'all': (1172, 993)}
APPLY, CENTRE, NEXT, PREVIOUS = (1270, 993), (960, 560), (1500, 560), (420, 560)
failures = []


def check(what, ok, detail=''):
    print(('ok   ' if ok else 'FAIL ') + what, '' if ok else detail, flush=True)
    if not ok:
        failures.append(what)


def grid():
    """{(workspace, monitor): name}; None where the mode has no such thing."""
    return {(w['workspace'], w['monitor']): os.path.basename(w['image'])[:2] for w in status()['wallpapers']}


def press(*keys):
    js(''.join(f'await T.press({", ".join(map(repr, [k] if isinstance(k, str) else k))});' for k in keys))


def click(point):
    js(f'await T.click({point[0]}, {point[1]})')


def central():
    """The image of the central card, read from the screen."""
    js(f'await T.sleep(700); await T.shot("{OUT}/picker.png")')
    return identify(Image.open(f'{OUT}/picker.png').convert('RGB').getpixel((700, 420)))


def applying(action):
    clear()
    action()
    wait_for('applied')


def search(text):
    press(*['BackSpace'] * 8, *text)


# The virtual mouse has to exist before the programs that use it.
js('''await T.sleep(1500); T.Main.overview.hide(); await T.sleep(800);
    T.device("POINTER_DEVICE").notify_absolute_motion(T.GLib.get_monotonic_time(), 900, 700);''')
settle()

# --- Opening and closing ---
js('T.go(1); await T.sleep(600)')
before = grid()
open_picker()
[window] = until(lambda: [w for w in windows() if w['focus']], 'the focus')
check('the shortcut opens it in full screen with the focus', window['fullscreen'] and window['focus'], window)
check('it starts on the image of the active workspace',
      central() == before[2, 'Meta-0'], (central(), before))
press('Escape')
until(lambda: not os.path.exists(f"/proc/{window['pid']}"), 'the process ends')
check('Esc closes it and the process ends', not windows())

clear()
mindo('picker')
wait_for('complete')
mindo('picker')
js('await T.sleep(500)')
check('mindo picker opens one window, with the focus', [w['focus'] for w in windows()] == [True], windows())
click(CLOSE)
until(lambda: not windows(), 'it closes')
check('the close button closes it', True)

js('T.Main.overview.show(); await T.sleep(800)')
open_picker()
js('await T.sleep(500)')
check('the shortcut also works in the overview', not js('return T.Main.overview.visible') and windows()[0]['focus'])
close_picker()

js('T.device("POINTER_DEVICE").notify_absolute_motion(T.GLib.get_monotonic_time(), 2500, 500); await T.sleep(200)')
open_picker()
check('it opens on the monitor in use', windows()[0]['monitor'] == 1, windows())
close_picker()
js('T.device("POINTER_DEVICE").notify_absolute_motion(T.GLib.get_monotonic_time(), 900, 700); T.go(0); await T.sleep(600)')

# --- Only the keyboard: every slot of the combined mode ---
open_picker()
wanted = {}
number = 0
for monitor in ('Meta-0', 'Meta-1'):
    for workspace in (1, 2, 3):
        number += 1
        search(f'{number:02}')
        applying(lambda: press('Return'))
        wanted[workspace, monitor] = f'{number:02}'
        press('Down')
    press('Down', 'Tab')        # past "all workspaces"
check('keyboard: search and apply to the six slots', grid() == wanted, (grid(), wanted))
press('Tab')                    # past "all monitors"
search('')
press('Home', 'Right', 'Right', 'Right', 'Left')
check('keyboard: the arrows move one image', central() == '03', central())
press('End')
check('keyboard: End goes to the last one', central() == '12', central())
search('nothing')
applied = grid()
press('Return')
check('keyboard: nothing is applied without results', grid() == applied)
search('')
press('Up')
search('11')
applying(lambda: press('Return'))
check('keyboard: all the workspaces of a monitor',
      [grid()[w, 'Meta-0'] for w in (1, 2, 3)] == ['11'] * 3 and grid()[1, 'Meta-1'] == '04', grid())
press(['Control_L', 'p'])
until(lambda: status()['paused'], 'pause')
press(['Control_L', 'p'])
until(lambda: not status()['paused'], 'resume')
check('keyboard: pause and resume', True)
press(['Control_L', 'b'])
until(lambda: not status()['picker_blur'], 'the blur is saved')
check('keyboard: the blur is remembered',
      'picker_blur = false' in open(f"{os.environ['XDG_CONFIG_HOME']}/mindo/config.toml").read())
close_picker()

# --- Only the mouse ---
open_picker()
click(BLUR)
until(lambda: status()['picker_blur'], 'the blur is saved')
click(PAUSE)
until(lambda: status()['paused'], 'pause')
click(PAUSE)
until(lambda: not status()['paused'], 'resume')
check('mouse: blur, pause and resume', True)
click((612, 942))               # the start of the slider
check('mouse: the slider goes anywhere', central() == '01', central())
js('T.device("POINTER_DEVICE").notify_absolute_motion(T.GLib.get_monotonic_time(), 960, 560); await T.sleep(60); await T.wheel(3)')
check('mouse: the wheel moves one image per step', central() == '04', central())
# GNOME may tell that the pointer is there when it has not moved since before opening.
js('T.device("POINTER_DEVICE").notify_absolute_motion(T.GLib.get_monotonic_time(), 850, 162); await T.sleep(60); await T.wheel(-1)')
check('mouse: and back, also over the header', central() == '03', central())
click(PREVIOUS)
check('mouse: clicking another card selects it', central() == '02', central())
wanted, names = {}, iter(range(3, 9))
for monitor in ('Meta-0', 'Meta-1'):
    for workspace in (1, 2, 3):
        click(NEXT)
        js('await T.sleep(700)')
        click(WORKSPACES[workspace])
        click(MONITORS[monitor])
        applying(lambda: click(CENTRE if workspace % 2 else APPLY))
        wanted[workspace, monitor] = f'{next(names):02}'
check('mouse: apply to the six slots, with the card and with the button', grid() == wanted, (grid(), wanted))
click(WORKSPACES['all'])
click(MONITORS['all'])
applying(lambda: click(APPLY))
check('mouse: everywhere', set(grid().values()) == {'08'}, grid())
close_picker()
settle()

# --- The other modes ---
for mode, keys, places in (('workspace', ('Down', 'Tab'), [(1, None), (2, None), (3, None)]),
                           ('monitor', ('Tab', 'Down'), [(None, 'Meta-0'), (None, 'Meta-1')])):
    mindo('mode', mode)
    settle()
    open_picker()
    wanted = {}
    for number, place in enumerate(places, 1):
        search(f'{number:02}')
        applying(lambda: press('Return'))
        wanted[place] = f'{number:02}'
        press(*keys)            # the second one has nothing to choose
    check(f'{mode} mode: apply to every slot', grid() == wanted, (grid(), wanted))
    close_picker()

# --- When something is missing ---
mindo('mode', 'combined')
settle()
stop_service()
restart_service(stop=False)
settle()
open_picker()
stop_service()
press('Return')
js('await T.sleep(1000)')
check('it survives the end of the service', len(windows()) == 1)
restart_service(stop=False)
settle()
search('05')
applying(lambda: press('Return'))
check('and works again when it comes back', '05' in grid().values(), grid())
close_picker()

js(f'T.Main.extensionManager.disableExtension("{UUID}"); await T.sleep(1000)')
clear()
mindo('picker')
wait_for('complete')
press('Return')
wait_for('applied')
check('without the extension it opens and reports the error', len(windows()) == 1)
close_picker()
js(f'T.Main.extensionManager.enableExtension("{UUID}"); await T.sleep(500)')
settle()
open_picker()
check('the shortcut comes back with the extension', len(windows()) == 1)
close_picker()

# --- Names of any length ---
def slider():
    """The first and the last pixel of the slider, over a preview of one colour."""
    central()
    image = Image.open(f'{OUT}/picker.png').convert('RGB')
    widest = (0, 0)
    for y in range(930, 960):  # Its height depends on the fonts of the system.
        row = [image.getpixel((x, y)) for x in range(200, 1720)]
        marked = [x for x, pixel in enumerate(row, 200) if max(abs(a - b) for a, b in zip(pixel, row[0])) > 12]
        if marked and marked[-1] - marked[0] > widest[1] - widest[0]:
            widest = marked[0], marked[-1]
    return widest


folder = f'{OUT}/names'
os.makedirs(folder, exist_ok=True)
for name in ('x1', 'x2', 'x3-' + 'a-very-long-name-' * 8, 'x4'):
    shutil.copy(f'{os.path.dirname(os.path.abspath(sys.argv[-1]))}/wallpapers/03.png', f'{folder}/{name}.png')
for mode in ('workspace', 'combined'):
    mindo('mode', mode)
    mindo('folder', 'add', folder)
    settle()
    open_picker()
    search('x')
    press('Right')
    short = slider()
    press('Right')
    long = slider()
    image = Image.open(f'{OUT}/picker.png').convert('RGB')
    edges = [image.getpixel((x, y)) for x in (*range(200, 500), *range(1420, 1720)) for y in range(870, 895)]
    check(f'{mode} mode: the slider does not depend on the name', short == long and short[1] - short[0] > 600,
          (short, long))
    check(f'{mode} mode: a long name is shortened', max(map(min, edges)) < 150, max(map(min, edges)))
    close_picker()

errors = [line for line in open(f'{OUT}/shell.log') if re.search('JS ERROR|Mindo:|mindo@.*(rror|arning)', line)]
check('no errors in the Shell', not errors, errors[:5])
print(f'{len(failures)} failures')
sys.exit(bool(failures))
