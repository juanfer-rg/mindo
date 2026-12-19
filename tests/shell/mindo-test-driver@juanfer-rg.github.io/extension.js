// Test-only: evaluates code sent over D-Bus. Refuses to load outside the
// isolated session started by run.sh.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

Gio._promisify(Shell.Screenshot.prototype, 'screenshot', 'screenshot_finish');

const IFACE = `<node><interface name="io.github.juanfer_rg.MindoTest">
  <method name="Eval"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
</interface></node>`;
const AsyncFunction = (async () => {}).constructor;

const T = {
    Main, Meta, St, Shell, Clutter, GLib, Gio,

    sleep: ms => new Promise(resolve => {
        GLib.timeout_add_once(GLib.PRIORITY_DEFAULT, ms, resolve);
    }),

    ext: uuid => Main.extensionManager.lookup(uuid),
    get mindo() {
        return T.ext('mindo@juanfer-rg.github.io').stateObj;
    },

    ws: i => global.workspace_manager.get_workspace_by_index(i),
    go: i => T.ws(i).activate(global.get_current_time()),

    async shot(path) {
        const stream = Gio.File.new_for_path(path).replace(null, false, 0, null);
        await new Shell.Screenshot().screenshot(false, stream);
        stream.close(null);
    },

    // Input as if it came from a real keyboard and mouse.
    device(type) {
        T._devices ??= {};
        T._devices[type] ??= Clutter.get_default_backend().get_default_seat()
            .create_virtual_device(Clutter.InputDeviceType[type]);
        return T._devices[type];
    },

    // Keys held together, such as ['Super_L', 'w'].
    async press(...names) {
        const keyboard = T.device('KEYBOARD_DEVICE');
        const keys = names.map(name => Clutter[`KEY_${name}`]);
        const notify = (key, state) =>
            keyboard.notify_keyval(GLib.get_monotonic_time(), key, state);
        keys.forEach(key => notify(key, Clutter.KeyState.PRESSED));
        await T.sleep(15);
        keys.reverse().forEach(key => notify(key, Clutter.KeyState.RELEASED));
        await T.sleep(15);
    },

    async click(x, y) {
        const pointer = T.device('POINTER_DEVICE');
        pointer.notify_absolute_motion(GLib.get_monotonic_time(), x, y);
        await T.sleep(60);
        for (const state of [Clutter.ButtonState.PRESSED, Clutter.ButtonState.RELEASED]) {
            pointer.notify_button(GLib.get_monotonic_time(), Clutter.BUTTON_PRIMARY, state);
            // eslint-disable-next-line no-await-in-loop
            await T.sleep(40);
        }
    },

    async wheel(steps) {
        const direction = Clutter.ScrollDirection[steps > 0 ? 'DOWN' : 'UP'];
        for (let i = 0; i < Math.abs(steps); i++) {
            T.device('POINTER_DEVICE').notify_discrete_scroll(
                GLib.get_monotonic_time(), direction, Clutter.ScrollSource.WHEEL);
            // eslint-disable-next-line no-await-in-loop
            await T.sleep(30);
        }
    },

    // Resolves once the Shell has laid out and painted one more real frame.
    frame: () => new Promise(resolve => {
        const id = global.stage.connect('after-update', () => {
            global.stage.disconnect(id);
            resolve();
        });
        global.stage.queue_redraw();
    }),

    // Runs `action`, then captures from its first painted frame onwards for
    // `ms`. Capturing before that frame would show actors with no size yet.
    async burst(prefix, action, ms) {
        const first = T.frame();
        action();
        await first;
        const end = GLib.get_monotonic_time() + ms * 1000;
        let n = 0;
        do {
            // eslint-disable-next-line no-await-in-loop
            await T.shot(`${prefix}-${String(n++).padStart(3, '0')}.png`);
            // eslint-disable-next-line no-await-in-loop
            await T.frame();
        } while (GLib.get_monotonic_time() < end);
        return n;
    },

    // Whether something is moving, so that every frame counts. Otherwise the
    // time between two frames means nothing: the Shell only draws on demand.
    isAnimating: () => !!Main.wm._workspaceAnimation._switchData ||
        Main.overview.animationInProgress ||
        Main.layoutManager._backgroundGroup.get_n_children() > Main.layoutManager.monitors.length,

    // Frame timing per stage view, in milliseconds.
    record() {
        const views = new Map();
        const starts = new Map();
        const get = view => {
            if (!views.has(view))
                views.set(view, {at: [], cpu: [], moving: []});
            return views.get(view);
        };
        const ids = [
            global.stage.connect('before-update', (_s, view) => {
                starts.set(view, GLib.get_monotonic_time());
            }),
            global.stage.connect('after-update', (_s, view) => {
                const now = GLib.get_monotonic_time();
                const data = get(view);
                data.at.push(starts.get(view) / 1000);
                data.cpu.push((now - starts.get(view)) / 1000);
                data.moving.push(T.isAnimating());
            }),
        ];
        // Main loop stalls, whatever their cause.
        let last = GLib.get_monotonic_time();
        const gaps = [];
        const tick = GLib.timeout_add(GLib.PRIORITY_HIGH, 2, () => {
            const now = GLib.get_monotonic_time();
            gaps.push((now - last) / 1000);
            last = now;
            return GLib.SOURCE_CONTINUE;
        });
        return () => {
            ids.forEach(id => global.stage.disconnect(id));
            GLib.source_remove(tick);
            return {views: [...views.values()], gaps: gaps.filter(g => g > 8)};
        };
    },
};

export default class TestDriver extends Extension {
    enable() {
        if (GLib.getenv('MINDO_TEST_SESSION') !== '1')
            throw new Error('Refusing to run outside the isolated test session');
        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, this);
        this._dbus.export(Gio.DBus.session, '/io/github/juanfer_rg/MindoTest');
        this._name = Gio.bus_own_name(Gio.BusType.SESSION,
            'io.github.juanfer_rg.MindoTest', 0, null, null, null);
    }

    disable() {
        this._dbus?.unexport();
        if (this._name)
            Gio.bus_unown_name(this._name);
    }

    async EvalAsync([code], invocation) {
        let reply;
        try {
            const result = await new AsyncFunction('T', code)(T);
            reply = {ok: true, result: result ?? null};
        } catch (e) {
            reply = {ok: false, error: `${e}\n${e.stack}`};
        }
        invocation.return_value(new GLib.Variant('(s)', [JSON.stringify(reply)]));
    }
}
