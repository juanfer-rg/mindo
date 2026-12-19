"""The settings window and the button in the top bar, with the mouse and the
keyboard.

The positions are relative to the window, which opens with a fixed size.
"""
import os
import re
import subprocess
import sys

from common import OUT, SERVICE, js, mindo, restart_service, settle, status, stop_service
from picker import clear, close_picker, events, until, wait_for, wait_until_usable

UUID = 'mindo@juanfer-rg.github.io'
SECTIONS = {'General': 69, 'Places': 107, 'Folders': 145, 'History': 183, 'Picker': 221}
PER_WORKSPACE, PER_MONITOR, COMBINED = (390, 170), (610, 170), (830, 170)
AUTOMATIC, NUMBER, UNIT, ORDER = (930, 365), (770, 420), (912, 420), (900, 474)
FIRST_PLACE = (525, 245)
IMPORT, REMOVE_FOLDER = (610, 305), (936, 178)
FIRST_RECENT = (360, 150)
CHANGE, NO_SHORTCUT, BLUR = (905, 152), (833, 152), (930, 207)
failures = []


def check(what, ok, detail=''):
    print(('ok   ' if ok else 'FAIL ') + what, '' if ok else detail, flush=True)
    if not ok:
        failures.append(what)


def becomes(what, condition, detail=lambda: ''):
    try:
        until(condition, what)
        check(what, True)
    except TimeoutError:
        js(f'await T.shot("{OUT}/failure-{len(failures)}.png")')
        check(what, False, detail())


def press(*keys):
    js(''.join(f'await T.press({", ".join(map(repr, [k] if isinstance(k, str) else k))});' for k in keys))


def window():
    found = js('''return global.get_window_actors().map(a => a.meta_window)
        .filter(w => w.get_wm_class() === "io.github.juanfer_rg.Mindo.Settings")
        .map(w => [w.get_pid(), w.get_frame_rect().x, w.get_frame_rect().y])''')
    return found[0] if found else None


def click(point):
    _, x, y = window()
    js(f'await T.click({x + point[0]}, {y + point[1]}); await T.sleep(350)')


def go(section):
    click((100, SECTIONS[section]))


def settings_value():
    return js('return T.mindo._picker._settings.get_strv("open-picker")')


def open_menu():
    js('''const box = T.mindo._indicator._button.container;
        const [x] = box.get_transformed_position();
        await T.click(x + box.width / 2, 12);''')
    # The answer of the service arrives while the menu is opening.
    js('await T.sleep(600)')
    return js('''const i = T.mindo._indicator;
        return i._button.menu._getMenuItems().filter(item => item.visible && item.label)
            .map(item => [item.label.text, item.detail?.text ?? ""])''')


def choose(text):
    js(f'''const item = T.mindo._indicator._button.menu._getMenuItems()
            .find(item => item.label?.text === {text!r});
        const [x, y] = item.get_transformed_position();
        await T.click(x + 40, y + item.height / 2); await T.sleep(400);''')


def images():
    return [os.path.basename(w['image'])[:2] for w in status()['wallpapers']]


variety = f"{os.environ['XDG_CONFIG_HOME']}/variety"
extra = f"{os.environ['WORK']}/variety"
os.makedirs(variety)
for name in ('on', 'off'):
    os.makedirs(f'{extra}/{name}', exist_ok=True)
original = (f'src1 = False|folder|{extra}/off\nsrc2 = True|folder|{extra}/on\n'
            f'src3 = True|bing|Bing\nsrc4 = True|folder|{extra}/gone\n')
open(f'{variety}/variety.conf', 'w').write(original)

# The virtual devices have to exist before the programs that use them.
js('''await T.sleep(1500); T.Main.overview.hide(); await T.sleep(800);
    T.device("KEYBOARD_DEVICE");
    T.device("POINTER_DEVICE").notify_absolute_motion(T.GLib.get_monotonic_time(), 900, 1000);''')
settle()

# --- The top bar ---
items = open_menu()
check('the menu has the five actions', [name for name, _ in items if name] ==
      ['Next wallpaper', 'Previous wallpaper', 'Pause', 'Choose wallpaper…', 'Settings'], items)
check('it shows the time left and the shortcut',
      items[2][1].startswith('next in') and 'Super+W' in [detail for _, detail in items], items)
choose('Next wallpaper')
becomes('next', lambda: images()[0] == '07', images)
open_menu()
choose('Previous wallpaper')
becomes('previous', lambda: images()[0] == '01', images)
open_menu()
choose('Pause')
becomes('pause', lambda: status()['paused'])
items = open_menu()
check('then it offers to resume, without a time', ['Resume', ''] in items, items)
choose('Resume')
becomes('resume', lambda: not status()['paused'])
clear()
open_menu()
choose('Choose wallpaper…')
wait_for('complete')
wait_until_usable()
check('it opens the picker', True)
close_picker()

stop_service()
items = open_menu()
check('without the service it offers to start it',
      [name for name, _ in items if name] == ['Start Mindo', 'Choose wallpaper…', 'Settings'], items)
press('Escape')
restart_service(stop=False)
settle()

visible = js('''const button = T.mindo._indicator._button;
    const now = () => button.container.visible;
    const seen = [now()];
    T.Main.sessionMode.pushMode("unlock-dialog"); await T.sleep(800); seen.push(now());
    T.Main.sessionMode.popMode("unlock-dialog"); await T.sleep(1500); seen.push(now());
    return [seen, button === T.mindo._indicator._button]''')
check('the button hides while the screen is locked and comes back', visible == [[True, False, True], True], visible)
settle()

# --- General ---
clear()
open_menu()
choose('Settings')
wait_for('status')
js('await T.sleep(1200)')
pid = window()[0]
click(PER_WORKSPACE)
becomes('mode: per workspace', lambda: status()['mode'] == 'workspace')
click(PER_MONITOR)
becomes('mode: per monitor', lambda: status()['mode'] == 'monitor')
click(COMBINED)
becomes('mode: combined', lambda: status()['mode'] == 'combined')
click(AUTOMATIC)
becomes('the automatic changes stop', lambda: status()['paused'])
clear()
mindo('resume')
wait_for('status')
js('await T.sleep(400)')
click(AUTOMATIC)
becomes('it follows what changes outside', lambda: status()['paused'])
click(AUTOMATIC)
until(lambda: not status()['paused'], 'resume')
js(f'const [x, y] = {window()[1:]}; await T.click(x + {NUMBER[0]}, y + {NUMBER[1]}); await T.click(x + {NUMBER[0]}, y + {NUMBER[1]});')
press(['Control_L', 'a'], '3', 'Return')
becomes('the interval', lambda: status()['interval'] == '3h', lambda: status()['interval'])
click(UNIT)
press('Return')                 # seconds
js('await T.sleep(1000)')
check('three seconds are too few', status()['interval'] == '3h', status()['interval'])
click(UNIT)
press('Home', 'Down', 'Return')
becomes('and its unit', lambda: status()['interval'] == '3m', lambda: status()['interval'])
click(ORDER)
press('Up', 'Return')
becomes('the order', lambda: status()['order'] == 'random')
mindo('order', 'sequential')
settle()

# --- Places ---
go('Places')
first = images()[0]
click(FIRST_PLACE)
press('Down', 'Return')         # Keep This Wallpaper
becomes('a place keeps its wallpaper', lambda: 'image' in (status()['wallpapers'][0].get('source') or {}),
        lambda: status()['wallpapers'][0])
before = images()
mindo('next')
settle()
check('and the others change', images()[0] == first and not set(images()[1:]) & set(before), (before, images()))
js('await T.sleep(400)')
click(FIRST_PLACE)
press('Return')
becomes('and free again', lambda: 'source' not in status()['wallpapers'][0], lambda: status()['wallpapers'][0])

# --- Folders ---
go('Folders')
click(IMPORT)
js('await T.sleep(400)')
press('Return')
becomes('only the folder in use is imported from Variety',
        lambda: status()['folders'][1:] == [f'{extra}/on'], lambda: status()['folders'])
check('and Variety keeps its configuration', open(f'{variety}/variety.conf').read() == original)
js('await T.sleep(500)')
click((REMOVE_FOLDER[0], REMOVE_FOLDER[1] + 54))
becomes('a folder is removed', lambda: len(status()['folders']) == 1, lambda: status()['folders'])
check('and not its files', os.path.isdir(f'{extra}/on'))

# The limit, when there is room for one of two.
more = [f'{extra}/more-{i}' for i in range(4)]
for folder in more:
    os.makedirs(folder, exist_ok=True)
for folder in more[:3]:
    mindo('folder', 'add', folder)
with open(f'{variety}/variety.conf', 'a') as file:
    file.write(f'src5 = True|folder|{more[3]}\n')
js('await T.sleep(500)')
click((IMPORT[0], IMPORT[1] + 3 * 54))
js('await T.sleep(400)')
press('Return')
becomes('the import stops at five folders',
        lambda: status()['folders'][1:] == more[:3] + [f'{extra}/on'], lambda: status()['folders'])
js(f'await T.sleep(800); await T.shot("{OUT}/limit.png")')
press('Escape')
for folder in status()['folders'][1:]:
    mindo('folder', 'remove', folder)
settle()

# --- History ---
go('History')
js('await T.sleep(400)')
latest = os.path.basename(status()['recent'][0])[:2]
click(FIRST_RECENT)
press(*['Down'] * 6, 'Return')  # Everywhere
becomes('a recent image can be shown again', lambda: set(images()) == {latest}, images)

# --- The shortcut ---
go('Picker')
click(CHANGE)
js('await T.sleep(700)')
press('Return')                 # GNOME asks for permission the first time
js('await T.sleep(500)')
press(['Super_L', 'h'])
js('await T.sleep(400)')
press('Return')
js('await T.sleep(300)')
check('a shortcut in use is not accepted', settings_value() == ['<Super>w'], settings_value())
press(['Super_L', 'b'])
js('await T.sleep(400)')
press('Return')
becomes('the shortcut changes', lambda: settings_value() == ['<Super>b'], settings_value)
js('await T.sleep(500)')
clear()
press(['Super_L', 'w'])
js('await T.sleep(1200)')
check('the old one does nothing', not any(name == 'start' for _, name in events()), events())
press(['Super_L', 'b'])
wait_for('complete')
wait_until_usable()
check('the new one opens the picker at once', True)
close_picker()
items = open_menu()
check('and the menu shows it', 'Super+B' in [detail for _, detail in items], items)
press('Escape')
click(NO_SHORTCUT)
becomes('it can be removed', lambda: settings_value() == [], settings_value)
items = open_menu()
check('and then the menu shows none', ['Choose wallpaper…', ''] in items, items)
press('Escape')
click(BLUR)
becomes('the blur', lambda: not status()['picker_blur'])

# --- Around it ---
stop_service(kill=True)
restart_service(stop=False)
settle()
clear()
mindo('pause')
wait_for('status')
check('it continues when the service restarts', os.path.exists(f'/proc/{pid}'))
clear()
mindo('settings')
js('await T.sleep(600)')
check('there is a single window', window()[0] == pid)
js('global.get_window_actors().map(a => a.meta_window).find(w => w.get_pid() === %d).delete(global.get_current_time())' % pid)
becomes('closing the window ends the program', lambda: not os.path.exists(f'/proc/{pid}'))

js(f'T.Main.extensionManager.disableExtension("{UUID}"); await T.sleep(800)')
gone = js(f'return !("{UUID}" in T.Main.panel.statusArea)')
js(f'T.Main.extensionManager.enableExtension("{UUID}"); await T.sleep(800)')
check('the button goes and comes back with the extension', gone and js(f'return "{UUID}" in T.Main.panel.statusArea'))

errors = [line for line in open(f'{OUT}/shell.log') if re.search('JS ERROR|Mindo:|mindo@.*(rror|arning)', line)]
check('no errors in the Shell', not errors, errors[:5])
print(f'{len(failures)} failures')
sys.exit(bool(failures))
