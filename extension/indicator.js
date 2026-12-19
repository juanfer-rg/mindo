// The button in the top bar. It asks the service for its state only when the
// menu opens, so it costs nothing the rest of the time.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Shell from 'gi://Shell';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {control} from './service.js';

const SETTINGS_APP = 'io.github.juanfer_rg.Mindo.Settings.desktop';
const ICON = 'icons/io.github.juanfer_rg.Mindo-symbolic.svg';

export class Indicator {
    constructor(extension, picker) {
        this._picker = picker;
        this._button = new PanelMenu.Button(0.5, 'Mindo');
        this._button.add_child(new St.Icon({
            gicon: Gio.icon_new_for_string(extension.dir.resolve_relative_path(ICON).get_path()),
            style_class: 'system-status-icon',
        }));

        this._next = this._addItem('Next wallpaper', 'media-skip-forward-symbolic',
            () => this._order('Next'));
        this._previous = this._addItem('Previous wallpaper', 'media-skip-backward-symbolic',
            () => this._order('Previous'));
        this._pause = this._addItem('Pause', 'media-playback-pause-symbolic',
            () => this._order(this._paused ? 'Resume' : 'Pause'));
        // Any call starts the service.
        this._start = this._addItem('Start Mindo', 'media-playback-start-symbolic',
            () => this._order('GetStatus'));
        this._button.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this._choose = this._addItem('Choose wallpaper…', 'view-grid-symbolic',
            () => picker.open());
        this._addItem('Settings', 'preferences-system-symbolic', () => this._openSettings());

        this._show(null);
        this._button.menu.connect('open-state-changed', (_menu, open) => {
            if (open)
                this._refresh().catch(logError);
        });
        Main.panel.addToStatusArea(extension.uuid, this._button);
    }

    destroy() {
        this._button.destroy();
        this._button = null;
    }

    // The panel hides every button it does not know when the screen is locked,
    // and leaves them hidden, because extensions are usually disabled then.
    updateVisibility() {
        this._button.container.visible = !Main.sessionMode.isLocked;
    }

    _addItem(text, icon, action) {
        const item = new PopupMenu.PopupImageMenuItem(text, icon);
        item.detail = new St.Label({
            opacity: 160,
            style: 'padding-left: 2em;',
            x_expand: true,
            x_align: Clutter.ActorAlign.END,
            y_align: Clutter.ActorAlign.CENTER,
        });
        item.add_child(item.detail);
        item.connect('activate', action);
        this._button.menu.addMenuItem(item);
        return item;
    }

    async _refresh() {
        this._choose.detail.text = this._picker.shortcutLabel();
        let status = null;
        try {
            const [text] = await control('GetStatus', null, Gio.DBusCallFlags.NO_AUTO_START);
            status = JSON.parse(text);
        } catch {
            // It is not running.
        }
        if (this._button)
            this._show(status);
    }

    _show(status) {
        this._paused = status?.paused ?? false;
        for (const item of [this._next, this._previous, this._pause])
            item.visible = !!status;
        this._start.visible = !status;
        this._pause.label.text = this._paused ? 'Resume' : 'Pause';
        this._pause.setIcon(this._paused
            ? 'media-playback-start-symbolic' : 'media-playback-pause-symbolic');
        this._pause.detail.text = describeNext(status?.next_change_seconds);
    }

    _order(method) {
        control(method, null).catch(error => {
            const message = Gio.DBusError.is_remote_error(error)
                ? (Gio.DBusError.strip_remote_error(error), error.message) : `${error.message}`;
            Main.notify('Mindo', message);
        });
    }

    _openSettings() {
        Main.overview.hide();
        const app = Shell.AppSystem.get_default().lookup_app(SETTINGS_APP);
        if (app)
            app.activate();
        else
            console.warn(`Mindo: ${SETTINGS_APP} is not installed`);
    }
}

function describeNext(seconds) {
    if (seconds === null || seconds === undefined)
        return '';
    if (seconds < 60)
        return `next in ${seconds} s`;
    if (seconds < 3600)
        return `next in ${Math.ceil(seconds / 60)} min`;
    const minutes = Math.floor(seconds / 60) % 60;
    return `next in ${Math.floor(seconds / 3600)} h${minutes ? ` ${minutes} min` : ''}`;
}
