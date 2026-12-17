// Mindo prototype: per-workspace and per-monitor wallpapers.
//
// Every wallpaper in the Shell is drawn by a BackgroundManager, which asks its
// background source for a Meta.Background each time it creates an actor. This
// extension answers that question per "slot" (workspace, monitor or both)
// instead of returning the single system wallpaper.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GDesktopEnums from 'gi://GDesktopEnums';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';

import * as Background from 'resource:///org/gnome/shell/ui/background.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as Workspace from 'resource:///org/gnome/shell/ui/workspace.js';
import * as WorkspaceAnimation from 'resource:///org/gnome/shell/ui/workspaceAnimation.js';
import {Extension, InjectionManager} from 'resource:///org/gnome/shell/extensions/extension.js';

const DESKTOP_SCHEMA = 'org.gnome.desktop.background';
const MODES = ['workspace', 'monitor', 'combined'];

// Exposes the same interface BackgroundManager expects from the Shell's own
// (non-exported) Background class.
const SlotBackground = GObject.registerClass({
    Signals: {'loaded': {}},
}, class MindoSlotBackground extends Meta.Background {
    _init(file) {
        super._init({meta_display: global.display});
        this.file = file;
        this.isLoaded = false;
        this._users = 0;
        this._retired = false;
        this._disposeId = 0;

        this.set_color(Background.DEFAULT_BACKGROUND_COLOR);

        // Keeping the image referenced is what keeps it decoded.
        this._image = Meta.BackgroundImageCache.get_default().load(file);
        if (this._image.is_loaded())
            this._onImageLoaded();
        else
            this._imageId = this._image.connect('loaded', () => this._onImageLoaded());
    }

    _onImageLoaded() {
        if (this._imageId)
            this._image.disconnect(this._imageId);
        this._imageId = 0;

        this.failed = !this._image.get_success();
        if (!this.failed)
            this.set_file(this.file, GDesktopEnums.BackgroundStyle.ZOOM);
        this.isLoaded = true;
        this.emit('loaded');
    }

    hold() {
        this._users++;
    }

    release() {
        this._users--;
        this._maybeDispose();
    }

    retire() {
        this._retired = true;
        this._maybeDispose();
    }

    // Textures would otherwise live until the next JS garbage collection, which
    // does not know how much GPU memory they use.
    _maybeDispose() {
        if (!this._retired || this._users > 0 || this._disposeId)
            return;
        this._disposeId = GLib.idle_add_once(GLib.PRIORITY_DEFAULT_IDLE, () => {
            this._disposeId = 0;
            if (this._imageId)
                this._image.disconnect(this._imageId);
            this._imageId = 0;
            this._image = null;
            this.run_dispose();
        });
    }
});

export default class MindoExtension extends Extension {
    enable() {
        this._config = this._loadConfig();
        this._offset = 0;
        this._slots = new Map();        // slot key -> SlotBackground on display
        this._pending = new Map();      // slot key -> SlotBackground still loading
        this._managers = new Map();     // BackgroundManager -> {workspace, key}
        this._context = null;
        this._injections = new InjectionManager();

        this._preload();
        this._patch();

        const wm = global.workspace_manager;
        wm.connectObject(
            'active-workspace-changed', () => this._sync(true),
            'workspace-added', () => this._onWorkspacesChanged(),
            'workspace-removed', () => this._onWorkspacesChanged(),
            'workspaces-reordered', () => this._onWorkspacesChanged(), this);
        Main.layoutManager.connectObject('monitors-changed',
            () => this._preload(), this);

        this._refreshDefaultManagers();
        this._startTimer();
    }

    disable() {
        this._stopTimer();
        global.workspace_manager.disconnectObject(this);
        Main.layoutManager.disconnectObject(this);
        this._injections.clear();
        this._injections = null;

        // Methods are restored, so each manager goes back to the system source.
        const managers = [...this._managers.keys()];
        this._managers.clear();
        for (const manager of managers)
            manager._updateBackgroundActor();

        this._dropPending();
        for (const background of this._slots.values())
            background.retire();
        this._slots = null;
        this._pending = null;
        this._managers = null;
        this._config = null;
    }

    // --- Public to the test driver; the real extension will expose D-Bus ---

    setMode(mode) {
        if (!MODES.includes(mode))
            throw new Error(`Unknown mode: ${mode}`);
        this._config.mode = mode;
        const old = this._slots;
        this._dropPending();
        this._slots = new Map();
        this._preload();
        this._sync(false);
        for (const background of old.values())
            background.retire();
    }

    setInterval(seconds) {
        this._config.interval = seconds;
        this._startTimer();
    }

    next() {
        this._offset += this._slots.size;

        // Uploading an image to the GPU blocks the Shell for a few
        // milliseconds, so never do it during a fade: load everything on
        // screen first and fade it together, then load the rest one by one.
        const visible = new Set(Main.layoutManager.monitors.map(
            m => this._slotKey(this._workspaceIndex(null), m.index)));
        const keys = [...this._slots.keys()];
        const hidden = keys.filter(key => !visible.has(key));
        const loadHidden = () => {
            if (hidden.length)
                this._replaceSlots([hidden.shift()], loadHidden);
        };
        this._dropPending();
        this._replaceSlots([...visible], () => {
            this._queueId = GLib.timeout_add_once(GLib.PRIORITY_DEFAULT_IDLE,
                Background.FADE_ANIMATION_TIME + 100, () => {
                    this._queueId = 0;
                    loadHidden();
                });
        });
    }

    // --- Configuration ---

    _loadConfig() {
        const config = {mode: 'combined', interval: 0, images: []};
        try {
            const [, bytes] = this.dir.get_child('config.json').load_contents(null);
            Object.assign(config, JSON.parse(new TextDecoder().decode(bytes)));
        } catch (e) {
            console.error(`Mindo: cannot read config.json: ${e.message}`);
        }
        return config;
    }

    _startTimer() {
        this._stopTimer();
        if (this._config.interval > 0) {
            this._timerId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT,
                this._config.interval, () => {
                    this.next();
                    return GLib.SOURCE_CONTINUE;
                });
        }
    }

    _stopTimer() {
        if (this._timerId)
            GLib.source_remove(this._timerId);
        this._timerId = 0;
    }

    // --- Slots ---

    _slotNumber(workspaceIndex, monitorIndex) {
        const nMonitors = Main.layoutManager.monitors.length;
        switch (this._config.mode) {
        case 'workspace': return workspaceIndex;
        case 'monitor': return monitorIndex;
        default: return workspaceIndex * nMonitors + monitorIndex;
        }
    }

    _slotKey(workspaceIndex, monitorIndex) {
        switch (this._config.mode) {
        case 'workspace': return `w${workspaceIndex}`;
        case 'monitor': return `m${monitorIndex}`;
        default: return `w${workspaceIndex}m${monitorIndex}`;
        }
    }

    _imageFor(slotNumber) {
        const {images} = this._config;
        return Gio.File.new_for_path(images[(slotNumber + this._offset) % images.length]);
    }

    _ensureSlot(workspaceIndex, monitorIndex) {
        const key = this._slotKey(workspaceIndex, monitorIndex);
        if (!this._slots.has(key)) {
            const background = new SlotBackground(
                this._imageFor(this._slotNumber(workspaceIndex, monitorIndex)));
            background.slotNumber = this._slotNumber(workspaceIndex, monitorIndex);
            this._slots.set(key, background);
        }
        return key;
    }

    // Load every slot up front, and drop the ones that no longer exist.
    _preload() {
        if (!this._config.images.length)
            return;
        const wanted = new Set();
        for (let w = 0; w < global.workspace_manager.n_workspaces; w++) {
            for (const monitor of Main.layoutManager.monitors)
                wanted.add(this._ensureSlot(w, monitor.index));
        }
        for (const [key, background] of this._slots) {
            if (wanted.has(key))
                continue;
            this._slots.delete(key);
            this._pending.get(key)?.retire();
            this._pending.delete(key);
            background.retire();
        }
    }

    _dropPending() {
        this._stopQueue();
        for (const background of this._pending.values())
            background.retire();
        this._pending.clear();
    }

    _stopQueue() {
        if (this._queueId)
            GLib.source_remove(this._queueId);
        this._queueId = 0;
    }

    // Change the image of some slots at once. The old images stay on screen
    // until all the new ones are fully loaded.
    _replaceSlots(keys, onDone) {
        const batch = new Map();
        for (const key of keys) {
            const old = this._slots.get(key);
            if (!old)
                continue;
            const next = new SlotBackground(this._imageFor(old.slotNumber));
            next.slotNumber = old.slotNumber;
            batch.set(key, next);
            this._pending.set(key, next);
        }

        let remaining = batch.size;
        const commit = () => {
            if (--remaining > 0)
                return;
            const retired = [];
            let superseded = true;
            for (const [key, next] of batch) {
                // Replaced by a later change, or its workspace is gone.
                if (this._pending?.get(key) !== next)
                    continue;
                superseded = false;
                this._pending.delete(key);
                if (next.failed) {
                    next.retire();
                } else {
                    retired.push(this._slots.get(key));
                    this._slots.set(key, next);
                }
            }
            if (superseded)
                return;
            this._sync(false);
            retired.forEach(background => background.retire());
            onDone();
        };
        for (const next of [...batch.values()]) {
            if (next.isLoaded)
                commit();
            else
                next.connect('loaded', commit);
        }
    }

    // --- Shell integration ---

    _patch() {
        const ext = this;
        const managerProto = Background.BackgroundManager.prototype;

        // Workspace switch animation: workspace and monitor are both known.
        this._injections.overrideMethod(
            WorkspaceAnimation.WorkspaceBackground.prototype, '_createBackground',
            original => function (...args) {
                return ext._withWorkspace(this._workspace, () => original.apply(this, args));
            });

        // Overview: WorkspaceBackground is built inside Workspace._init(), the
        // only place that knows which workspace it belongs to.
        this._injections.overrideMethod(
            Workspace.Workspace.prototype, '_init',
            original => function (metaWorkspace, ...args) {
                return ext._withWorkspace(metaWorkspace,
                    () => original.call(this, metaWorkspace, ...args));
            });

        this._injections.overrideMethod(managerProto, '_createBackgroundActor',
            original => function (...args) {
                return ext._createActor(this, original, args);
            });

        this._injections.overrideMethod(managerProto, 'destroy',
            original => function (...args) {
                ext._managers?.delete(this);
                return original.apply(this, args);
            });
    }

    _withWorkspace(workspace, callback) {
        const previous = this._context;
        this._context = workspace;
        try {
            return callback();
        } finally {
            this._context = previous;
        }
    }

    // A manager without a workspace shows the active one: that is the desktop
    // itself, and also wallpaper copies made by other extensions.
    _createActor(manager, original, args) {
        if (manager._settingsSchema !== DESKTOP_SCHEMA || !this._config.images.length)
            return original.apply(manager, args);

        let record = this._managers.get(manager);
        if (!record) {
            record = {workspace: this._context, key: null};
            this._managers.set(manager, record);
        }
        record.key = this._keyFor(manager, record);

        // Same actor the Shell would create. It is built here because the
        // original ties the actor to one background for its whole life, and
        // _swapNow() needs to change it.
        const monitorIndex = manager._monitorIndex;
        const fixedSize = manager._useContentSize;
        const actor = new Meta.BackgroundActor({
            meta_display: global.display,
            monitor: monitorIndex,
            request_mode: fixedSize
                ? Clutter.RequestMode.CONTENT_SIZE
                : Clutter.RequestMode.HEIGHT_FOR_WIDTH,
            x_expand: !fixedSize,
            y_expand: !fixedSize,
        });
        actor.content.set({
            vignette: manager._vignette,
            vignette_sharpness: 0.5,
            brightness: 0.5,
        });
        actor._mindoManager = manager;
        this._setBackground(actor, this._slots.get(record.key));
        actor.connect('destroy', () => {
            const {background} = actor.content;
            if (actor.loadedSignalId)
                background.disconnect(actor.loadedSignalId);
            background.release();
        });

        // New actors go below the old one so the fade-out reveals them.
        manager._container.insert_child_at_index(actor, 0);
        if (manager._controlPosition) {
            const monitor = manager._layoutManager.monitors[monitorIndex];
            actor.set_position(monitor.x, monitor.y);
        }

        this._emitWhenLoaded(manager, actor.content.background);
        return actor;
    }

    _setBackground(actor, background) {
        const old = actor.content.background;
        background.hold();
        actor.content.background = background;
        old?.release();
    }

    // The Shell waits for this signal during startup.
    _emitWhenLoaded(manager, background) {
        if (background.isLoaded) {
            GLib.idle_add_once(GLib.PRIORITY_DEFAULT, () => manager.emit('loaded'));
        } else {
            const id = background.connect('loaded', () => {
                background.disconnect(id);
                manager.emit('loaded');
            });
        }
    }

    _workspaceIndex(workspace) {
        const wm = global.workspace_manager;
        if (workspace) {
            for (let i = 0; i < wm.n_workspaces; i++) {
                if (wm.get_workspace_by_index(i) === workspace)
                    return i;
            }
        }
        return wm.get_active_workspace_index();
    }

    _keyFor(manager, record) {
        return this._ensureSlot(this._workspaceIndex(record.workspace), manager._monitorIndex);
    }

    _onWorkspacesChanged() {
        this._preload();
        this._sync(false);
    }

    // Point every manager at its current slot.
    _sync(instant) {
        for (const [manager, record] of [...this._managers]) {
            if (this._keyFor(manager, record) === record.key &&
                manager.backgroundActor.content.background === this._slots.get(record.key))
                continue;
            const isDesktop = Main.layoutManager._bgManagers.includes(manager);
            if (instant && isDesktop && this._slots.get(this._keyFor(manager, record)).isLoaded)
                this._swapNow(manager, record);
            else
                manager._updateBackgroundActor();
        }
    }

    // The switch animation covers the desktop, so it must already show the
    // right image, without the Shell's one second fade, when that ends.
    // Keeping the actor matters: a new one makes the Shell rebuild its context
    // menu, which takes about 5 ms per monitor.
    _swapNow(manager, record) {
        manager._newBackgroundActor?.destroy();
        manager._newBackgroundActor = null;

        // Drop actors still fading out from a previous change.
        const actor = manager.backgroundActor;
        for (const child of manager._container.get_children()) {
            if (child !== actor && child._mindoManager === manager)
                child.destroy();
        }

        record.key = this._keyFor(manager, record);
        this._setBackground(actor, this._slots.get(record.key));
    }

    // Managers that existed before enable() share one source; tell them that
    // the system background changed so that they ask again.
    _refreshDefaultManagers() {
        const source = Main.layoutManager._bgManagers[0]?._backgroundSource;
        for (const background of Object.values(source?._backgrounds ?? {}))
            background.emit('bg-changed');
    }
}
