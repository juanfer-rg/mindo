// The connection with the Mindo service over D-Bus.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const NAME = 'io.github.juanfer_rg.Mindo';
const PATH = '/io/github/juanfer_rg/Mindo';
const INTERFACE = 'io.github.juanfer_rg.Mindo.Shell';

// Time the service has to come back before the system wallpaper returns.
const RESTART_GRACE_SECONDS = 5;

// Asks the service for something, as the mindo command does.
export function control(method, parameters, flags = Gio.DBusCallFlags.NONE) {
    return new Promise((resolve, reject) => {
        Gio.DBus.session.call(NAME, PATH, NAME, method, parameters, null, flags, -1, null,
            (connection, result) => {
                try {
                    resolve(connection.call_finish(result).recursiveUnpack());
                } catch (e) {
                    reject(e);
                }
            });
    });
}

export class Service {
    // onWallpapers receives [workspace from 1, connector, file] for every
    // combination. onLost is called when the service is gone for good.
    constructor({onWallpapers, onLost}) {
        this._onLost = onLost;
        this._running = false;
        this._layoutId = 0;
        this._lostId = 0;

        this._signalId = Gio.DBus.session.signal_subscribe(
            NAME, INTERFACE, 'Wallpapers', PATH, null, Gio.DBusSignalFlags.NONE,
            (_connection, _sender, _path, _interface, _signal, parameters) => {
                onWallpapers(parameters.recursiveUnpack()[0]);
            });
        // It does not start the service: the user decides that.
        this._watchId = Gio.DBus.session.watch_name(NAME, Gio.BusNameWatcherFlags.NONE,
            () => this._onAppeared(), () => this._onVanished());
    }

    destroy() {
        this._call('Release', null);
        Gio.DBus.session.unwatch_name(this._watchId);
        Gio.DBus.session.signal_unsubscribe(this._signalId);
        this._cancelLost();
        if (this._layoutId)
            GLib.source_remove(this._layoutId);
        this._layoutId = 0;
        this._running = false;
    }

    // Several changes usually arrive together.
    queueLayout() {
        this._layoutId ||= GLib.idle_add_once(GLib.PRIORITY_DEFAULT, () => {
            this._layoutId = 0;
            this._sendLayout();
        });
    }

    sendLocked() {
        this._call('SetLocked', new GLib.Variant('(b)', [Main.sessionMode.isLocked]));
    }

    _onAppeared() {
        this._cancelLost();
        this._running = true;
        this._sendLayout();
        this.sendLocked();
    }

    _onVanished() {
        this._running = false;
        this._lostId ||= GLib.timeout_add_seconds_once(
            GLib.PRIORITY_DEFAULT, RESTART_GRACE_SECONDS, () => {
                this._lostId = 0;
                this._onLost();
            });
    }

    _cancelLost() {
        if (this._lostId)
            GLib.source_remove(this._lostId);
        this._lostId = 0;
    }

    _sendLayout() {
        // With logical coordinates this is 1, and the scale of each monitor
        // turns them into pixels. Otherwise they already are pixels.
        const uiScale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const monitorManager = global.backend.get_monitor_manager();
        const monitors = monitorManager.get_logical_monitors().map(logicalMonitor => {
            const index = logicalMonitor.get_number();
            // Any other monitor in the list is a mirror of the first one.
            const [monitor] = logicalMonitor.get_monitors();
            const {width, height} = global.display.get_monitor_geometry(index);
            const scale = global.display.get_monitor_scale(index) / uiScale;
            return [
                monitor.get_connector(),
                monitor.get_vendor() ?? '',
                monitor.get_product() ?? '',
                monitor.get_serial() ?? '',
                Math.round(width * scale),
                Math.round(height * scale),
            ];
        });
        // The answer is a Wallpapers signal.
        this._call('SetLayout', new GLib.Variant('(ua(ssssuu))',
            [global.workspace_manager.n_workspaces, monitors]));
    }

    _call(method, parameters) {
        if (!this._running)
            return;
        Gio.DBus.session.call(NAME, PATH, INTERFACE, method, parameters, null,
            Gio.DBusCallFlags.NO_AUTO_START, -1, null, (connection, result) => {
                try {
                    connection.call_finish(result);
                } catch (e) {
                    // If it has just stopped, it will be told everything again
                    // when it comes back.
                    if (this._running)
                        console.warn(`Mindo: ${method} failed: ${e.message}`);
                }
            });
    }
}
