// The service decides which image goes where. This extension tells it which
// monitors and workspaces exist, and draws what it answers.

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {Indicator} from './indicator.js';
import {Picker} from './picker.js';
import {Service} from './service.js';
import {Wallpapers} from './wallpapers.js';

export default class MindoExtension extends Extension {
    enable() {
        this._wallpapers = new Wallpapers();
        this._service = new Service({
            onWallpapers: rows => this._wallpapers.show(rows),
            onLost: () => this._wallpapers.hide(),
        });

        this._picker = new Picker(this.getSettings());
        this._indicator = new Indicator(this, this._picker);

        const sendLayout = () => this._service.queueLayout();
        global.workspace_manager.connectObject(
            'notify::n-workspaces', sendLayout, this);
        Main.layoutManager.connectObject('monitors-changed', sendLayout, this);
        // Locking the screen does not disable the extension.
        Main.sessionMode.connectObject('updated',
            () => {
                this._service.sendLocked();
                this._indicator.updateVisibility();
            }, this);
    }

    disable() {
        global.workspace_manager.disconnectObject(this);
        Main.layoutManager.disconnectObject(this);
        Main.sessionMode.disconnectObject(this);
        this._indicator.destroy();
        this._indicator = null;
        this._picker.destroy();
        this._picker = null;
        this._service.destroy();
        this._service = null;
        this._wallpapers.destroy();
        this._wallpapers = null;
    }
}
