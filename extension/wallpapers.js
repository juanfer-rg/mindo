// Draws one image per workspace and monitor.
//
// Every wallpaper in the Shell is drawn by a BackgroundManager, which asks its
// background source for a Meta.Background each time it creates an actor. This
// module answers that question per "slot", a workspace and a monitor, instead
// of returning the single system wallpaper. Slots with the same file share the
// same background, so the mode in use makes no difference here.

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
import {InjectionManager} from 'resource:///org/gnome/shell/extensions/extension.js';

const DESKTOP_SCHEMA = 'org.gnome.desktop.background';

// Loading an image blocks the Shell for a few milliseconds, so it waits until
// the fade, or the workspace switch, has ended.
const AFTER_FADE_MS = Background.FADE_ANIMATION_TIME + 100;
const AFTER_SWITCH_MS = 150;

// Exposes the same interface BackgroundManager expects from the Shell's own
// (non-exported) Background class.
const SlotBackground = GObject.registerClass({
    Signals: {'loaded': {}},
}, class MindoSlotBackground extends Meta.Background {
    _init(path) {
        super._init({meta_display: global.display});
        this.path = path;
        this.isLoaded = false;
        this.failed = false;
        this._users = 0;
        this._retired = false;
        this._disposeId = 0;

        this.set_color(Background.DEFAULT_BACKGROUND_COLOR);

        // Keeping the image referenced is what keeps it decoded.
        this._file = Gio.File.new_for_path(path);
        this._image = Meta.BackgroundImageCache.get_default().load(this._file);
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
            this.set_file(this._file, GDesktopEnums.BackgroundStyle.ZOOM);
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

    // Not needed any more, once the actors that use it are gone.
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

export class Wallpapers {
    constructor() {
        this._wanted = new Map();       // slot key -> path, as the service said
        this._shown = new Map();        // slot key -> SlotBackground on display
        this._ready = new Map();        // path -> SlotBackground, not shown yet
        this._failed = new Set();       // paths that could not be loaded
        this._loading = null;           // SlotBackground
        this._waitId = 0;
        this._active = false;           // whether the system wallpaper is hidden
        this._managers = new Map();     // BackgroundManager -> workspace or null
        this._context = null;
        this._injections = new InjectionManager();

        this._patch();

        global.workspace_manager.connectObject(
            'active-workspace-changed', () => this._sync(true),
            // The workspace is still counted when 'workspace-removed' is emitted.
            'notify::n-workspaces', () => this._onLayoutChanged(),
            'workspaces-reordered', () => this._onLayoutChanged(), this);
        Main.layoutManager.connectObject('monitors-changed',
            () => this._onLayoutChanged(), this);
        Main.overview.connectObject(
            'shown', () => this._wait(AFTER_SWITCH_MS),
            'hidden', () => this._wait(AFTER_SWITCH_MS), this);
    }

    destroy() {
        global.workspace_manager.disconnectObject(this);
        Main.layoutManager.disconnectObject(this);
        Main.overview.disconnectObject(this);
        // With the methods restored, managers go back to the system source.
        this._injections.clear();
        this._injections = null;
        this.hide();
        this._managers.clear();
    }

    // Receives every slot: [workspace from 1, connector, path]. What is on
    // display stays there until the new images are loaded.
    show(rows) {
        this._wanted = new Map(rows.map(([workspace, connector, path]) =>
            [this._key(workspace - 1, connector), path]));
        this._failed.clear();
        this._advance();
    }

    // Goes back to the system wallpaper.
    hide() {
        this._stopWaiting();
        this._wanted.clear();
        this._loading?.retire();
        this._loading = null;

        if (this._active) {
            this._active = false;
            for (const manager of this._liveManagers())
                manager._updateBackgroundActor();
        }
        for (const background of new Set([...this._shown.values(), ...this._ready.values()]))
            background.retire();
        this._shown.clear();
        this._ready.clear();
    }

    // --- Slots ---

    _key(workspaceIndex, connector) {
        return `${workspaceIndex}/${connector}`;
    }

    _connectors() {
        const connectors = [];
        for (const monitor of global.backend.get_monitor_manager().get_logical_monitors())
            connectors[monitor.get_number()] = monitor.get_monitors()[0].get_connector();
        return connectors;
    }

    // The slots that exist now. The ones on screen go first.
    _slots() {
        const connectors = this._connectors();
        const wm = global.workspace_manager;
        const active = wm.get_active_workspace_index();
        const visible = connectors.map(connector => this._key(active, connector));
        const hidden = [];
        for (let i = 0; i < wm.n_workspaces; i++) {
            if (i !== active)
                hidden.push(...connectors.map(connector => this._key(i, connector)));
        }
        return {visible, hidden};
    }

    _onLayoutChanged() {
        const {visible, hidden} = this._slots();
        const existing = new Set([...visible, ...hidden]);
        for (const key of [...this._shown.keys()]) {
            if (!existing.has(key))
                this._replace(key, null);
        }
        this._sync(false);
        this._advance();
    }

    _replace(key, background) {
        const old = this._shown.get(key);
        if (background)
            this._shown.set(key, background);
        else
            this._shown.delete(key);
        if (old && old !== background && ![...this._shown.values()].includes(old))
            old.retire();
    }

    // --- Loading ---

    // Takes the next step towards what is wanted. It looks at the present
    // state every time, so it does not matter what changed since the last
    // step: workspaces or monitors that are gone, or other images.
    _advance() {
        if (this._loading || this._waitId || this._isAnimating())
            return;

        const {visible, hidden} = this._slots();
        const isPending = key => {
            const path = this._wanted.get(key);
            return path && path !== this._shown.get(key)?.path && !this._failed.has(path);
        };
        let keys = visible.filter(isPending);
        const changesScreen = keys.length > 0;
        if (!changesScreen)
            keys = hidden.filter(isPending).slice(0, 1);
        if (!keys.length) {
            this._discardUnused();
            return;
        }

        // Every image on screen has to be ready before changing any of them,
        // so that they fade together.
        const missing = keys.find(key => !this._find(this._wanted.get(key)));
        if (missing) {
            this._load(this._wanted.get(missing));
            return;
        }

        for (const key of keys) {
            const path = this._wanted.get(key);
            const background = this._find(path);
            this._replace(key, background);
            this._ready.delete(path);
        }
        if (this._active)
            this._sync(false);
        else
            this._activate();
        this._wait(changesScreen ? AFTER_FADE_MS : 0);
    }

    _find(path) {
        return this._ready.get(path) ??
            [...this._shown.values()].find(background => background.path === path);
    }

    _load(path) {
        const background = new SlotBackground(path);
        const finish = () => {
            if (background !== this._loading)
                return;
            this._loading = null;
            if (background.failed) {
                console.warn(`Mindo: cannot load ${path}`);
                this._failed.add(path);
                background.retire();
            } else {
                this._ready.set(path, background);
            }
            // The next step goes in another frame.
            this._wait(0);
        };
        this._loading = background;
        if (background.isLoaded)
            finish();
        else
            background.connect('loaded', finish);
    }

    // Images that another change made unnecessary before being shown.
    _discardUnused() {
        for (const background of this._ready.values())
            background.retire();
        this._ready.clear();
    }

    _isAnimating() {
        return !!Main.wm._workspaceAnimation._switchData || Main.overview.animationInProgress;
    }

    _wait(ms) {
        this._stopWaiting();
        const advance = () => {
            this._waitId = 0;
            this._advance();
        };
        this._waitId = ms > 0
            ? GLib.timeout_add_once(GLib.PRIORITY_DEFAULT_IDLE, ms, advance)
            : GLib.idle_add_once(GLib.PRIORITY_DEFAULT_IDLE, advance);
    }

    _stopWaiting() {
        if (this._waitId)
            GLib.source_remove(this._waitId);
        this._waitId = 0;
    }

    // --- Shell integration ---

    _patch() {
        const self = this;
        const managerProto = Background.BackgroundManager.prototype;
        const controllerProto = WorkspaceAnimation.WorkspaceAnimationController.prototype;

        // Workspace switch animation: workspace and monitor are both known.
        this._injections.overrideMethod(
            WorkspaceAnimation.WorkspaceBackground.prototype, '_createBackground',
            original => function (...args) {
                return self._withWorkspace(this._workspace, () => original.apply(this, args));
            });

        // Overview: WorkspaceBackground is built inside Workspace._init(), the
        // only place that knows which workspace it belongs to.
        this._injections.overrideMethod(
            Workspace.Workspace.prototype, '_init',
            original => function (metaWorkspace, ...args) {
                return self._withWorkspace(metaWorkspace,
                    () => original.call(this, metaWorkspace, ...args));
            });

        this._injections.overrideMethod(managerProto, '_createBackgroundActor',
            original => function (...args) {
                return self._createActor(this) ?? original.apply(this, args);
            });

        this._injections.overrideMethod(managerProto, 'destroy',
            original => function (...args) {
                self._managers.delete(this);
                return original.apply(this, args);
            });

        this._injections.overrideMethod(controllerProto, '_finishWorkspaceSwitch',
            original => function (...args) {
                original.apply(this, args);
                // Unless a fade is already being waited for.
                if (!self._waitId)
                    self._wait(AFTER_SWITCH_MS);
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

    // Replaces the system wallpaper everywhere. Managers share one system
    // background: telling them that it changed makes them ask again.
    _activate() {
        this._active = true;
        const source = Main.layoutManager._bgManagers[0]?._backgroundSource;
        for (const background of Object.values(source?._backgrounds ?? {}))
            background.emit('bg-changed');
    }

    // Returns nothing if the system wallpaper has to be used.
    _createActor(manager) {
        // The lock screen keeps the system wallpaper.
        if (manager._settingsSchema !== DESKTOP_SCHEMA ||
            manager._container.style_class === 'screen-shield-background')
            return null;

        // Remembered even while not drawing: this is the only chance to know.
        const workspace = this._managers.get(manager) ?? this._context;
        this._managers.set(manager, workspace);
        const background = this._active && this._backgroundFor(manager, workspace);
        if (!background)
            return null;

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
        this._setBackground(actor, background);
        actor.connect('destroy', () => actor.content.background.release());

        // New actors go below the old one so the fade-out reveals them.
        manager._container.insert_child_at_index(actor, 0);
        if (manager._controlPosition) {
            const monitor = manager._layoutManager.monitors[monitorIndex];
            actor.set_position(monitor.x, monitor.y);
        }

        // The Shell waits for this signal during startup.
        GLib.idle_add_once(GLib.PRIORITY_DEFAULT, () => manager.emit('loaded'));
        return actor;
    }

    _setBackground(actor, background) {
        const old = actor.content.background;
        background.hold();
        actor.content.background = background;
        old?.release();
    }

    // A manager without a workspace shows the active one: that is the desktop
    // itself, and also wallpaper copies made by other extensions.
    _backgroundFor(manager, workspace) {
        const wm = global.workspace_manager;
        let index = wm.get_active_workspace_index();
        for (let i = 0; workspace && i < wm.n_workspaces; i++) {
            if (wm.get_workspace_by_index(i) === workspace)
                index = i;
        }
        const connector = this._connectors()[manager._monitorIndex];
        const own = this._shown.get(this._key(index, connector));
        if (own)
            return own;
        // New workspaces and monitors borrow an image until theirs is ready.
        const entries = [...this._shown];
        const [, borrowed] = entries.find(([key]) => key.endsWith(`/${connector}`)) ??
            entries[0] ?? [];
        return borrowed;
    }

    // When a monitor goes away, the Shell destroys its managers only after
    // 'monitors-changed'. Until then, redrawing them fails inside the Shell.
    _liveManagers() {
        const count = Main.layoutManager.monitors.length;
        return [...this._managers.keys()].filter(manager => manager._monitorIndex < count);
    }

    // Points every manager at the image of its slot.
    _sync(instant) {
        if (!this._active)
            return;
        for (const manager of this._liveManagers()) {
            const workspace = this._managers.get(manager);
            const background = this._backgroundFor(manager, workspace);
            if (!background || manager.backgroundActor.content.background === background)
                continue;
            if (instant && Main.layoutManager._bgManagers.includes(manager))
                this._swapNow(manager, background);
            else
                manager._updateBackgroundActor();
        }
    }

    // The switch animation covers the desktop, so it must already show the
    // right image, without the Shell's one second fade, when that ends.
    // Keeping the actor matters: a new one makes the Shell rebuild its context
    // menu, which takes about 5 ms per monitor.
    _swapNow(manager, background) {
        manager._newBackgroundActor?.destroy();
        manager._newBackgroundActor = null;

        // Drop actors still fading out from a previous change.
        const actor = manager.backgroundActor;
        for (const child of manager._container.get_children()) {
            if (child !== actor && child._mindoManager === manager)
                child.destroy();
        }
        this._setBackground(actor, background);
    }
}
