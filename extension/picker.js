// Opens the wallpaper picker with a shortcut, and tells it where the user is:
// a Wayland program cannot know which workspace is active.

import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const APP_ID = 'io.github.juanfer_rg.Mindo.Picker.desktop';
const SHORTCUT = 'open-picker';
const PATH = '/io/github/juanfer_rg/Mindo/Place';
const INTERFACE = `<node><interface name="io.github.juanfer_rg.Mindo.Place">
  <method name="Get">
    <arg type="u" direction="out" name="workspace"/>
    <arg type="s" direction="out" name="monitor"/>
  </method>
  <method name="IsShortcutFree">
    <arg type="s" direction="in" name="accelerator"/>
    <arg type="b" direction="out" name="free"/>
  </method>
</interface></node>`;

export class Picker {
    constructor(settings) {
        this._settings = settings;
        // It follows the changes of the setting, which may be empty.
        Main.wm.addKeybinding(SHORTCUT, settings,
            Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
            Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW,
            () => this.open());
        this._dbus = Gio.DBusExportedObject.wrapJSObject(INTERFACE, this);
        this._dbus.export(Gio.DBus.session, PATH);
    }

    destroy() {
        Main.wm.removeKeybinding(SHORTCUT);
        this._dbus.unexport();
    }

    open() {
        Main.overview.hide();
        const app = Shell.AppSystem.get_default().lookup_app(APP_ID);
        if (app)
            app.activate();
        else
            console.warn(`Mindo: ${APP_ID} is not installed`);
    }

    // Such as Super+W, or nothing.
    shortcutLabel() {
        const [shortcut] = this._settings.get_strv(SHORTCUT);
        const names = {Control: 'Ctrl', Primary: 'Ctrl', Mod1: 'Alt', Mod4: 'Super'};
        const parts = (shortcut ?? '').split(/[<>]/).filter(part => part);
        const key = parts.pop() ?? '';
        return [...parts.map(name => names[name] ?? name),
            key.charAt(0).toUpperCase() + key.slice(1)].join('+');
    }

    // For the settings window: the Shell does not give a shortcut twice.
    IsShortcutFree(accelerator) {
        const action = global.display.grab_accelerator(accelerator, Meta.KeyBindingFlags.NONE);
        if (action === Meta.KeyBindingAction.NONE)
            return false;
        global.display.ungrab_accelerator(action);
        return true;
    }

    // The workspace, from 1, and the connector of the monitor in use.
    Get() {
        const monitors = global.backend.get_monitor_manager().get_logical_monitors();
        const current = global.display.get_current_monitor();
        const monitor = monitors.find(candidate => candidate.get_number() === current);
        return [
            global.workspace_manager.get_active_workspace_index() + 1,
            monitor?.get_monitors()[0].get_connector() ?? '',
        ];
    }
}
