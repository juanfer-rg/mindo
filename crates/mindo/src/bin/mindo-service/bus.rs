//! The D-Bus side: receives calls, turns them into events and waits for the
//! answer. It keeps no state.

use std::{
    collections::HashMap,
    future::poll_fn,
    pin::Pin,
    sync::mpsc::Sender,
    task::{Context, Poll},
    thread,
};

use mindo::{BUS_NAME, CONTROL_INTERFACE, ICON, OBJECT_PATH, SHELL_INTERFACE};
use mindo_core::MonitorInfo;
use zbus::{Connection, MessageStream, connection, fdo, interface};

use crate::service::Event;

pub const VARIETY_NAME: &str = "com.peterlevi.Variety";

/// What a client asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Next,
    Previous,
    Pause,
    Resume,
    Toggle,
    SetInterval(String),
    SetMode(String),
    SetOrder(String),
    SetWallpaper {
        image: String,
        /// All of them, if it is missing.
        workspace: Option<u32>,
        monitor: Option<String>,
    },
    SetPlace {
        source: SourceRequest,
        workspace: Option<u32>,
        monitor: Option<String>,
    },
    SetFavorite {
        image: String,
        favorite: bool,
    },
    SetPickerBlur(bool),
    AddFolder(String),
    RemoveFolder(String),
    GetStatus,
}

/// Where a place takes its wallpapers from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceRequest {
    /// The general folders.
    General,
    Image(String),
    Folder(String),
    Favorites,
}

/// The text is empty unless the command asks for something.
pub type Answer = Result<String, String>;
pub type Reply = async_channel::Sender<Answer>;

/// One image: workspace from 1, connector and file.
pub type Row = (u32, String, String);

struct Control {
    events: Sender<Event>,
}

struct Shell {
    events: Sender<Event>,
}

impl Control {
    async fn ask(&self, command: Command) -> fdo::Result<String> {
        let (reply, answer) = async_channel::bounded(1);
        let stopping = || fdo::Error::Failed("the service is stopping".into());
        self.events.send(Event::Command(command, reply)).map_err(|_| stopping())?;
        answer.recv().await.map_err(|_| stopping())?.map_err(fdo::Error::Failed)
    }

    async fn order(&self, command: Command) -> fdo::Result<()> {
        self.ask(command).await.map(drop)
    }
}

#[interface(name = "io.github.juanfer_rg.Mindo")]
impl Control {
    async fn next(&self) -> fdo::Result<()> {
        self.order(Command::Next).await
    }

    async fn previous(&self) -> fdo::Result<()> {
        self.order(Command::Previous).await
    }

    async fn pause(&self) -> fdo::Result<()> {
        self.order(Command::Pause).await
    }

    async fn resume(&self) -> fdo::Result<()> {
        self.order(Command::Resume).await
    }

    async fn toggle(&self) -> fdo::Result<()> {
        self.order(Command::Toggle).await
    }

    async fn set_interval(&self, interval: String) -> fdo::Result<()> {
        self.order(Command::SetInterval(interval)).await
    }

    async fn set_mode(&self, mode: String) -> fdo::Result<()> {
        self.order(Command::SetMode(mode)).await
    }

    async fn set_order(&self, order: String) -> fdo::Result<()> {
        self.order(Command::SetOrder(order)).await
    }

    /// Workspace 0 means all of them, and so does an empty monitor.
    async fn set_wallpaper(
        &self,
        image: String,
        workspace: u32,
        monitor: String,
    ) -> fdo::Result<()> {
        self.order(Command::SetWallpaper {
            image,
            workspace: given_workspace(workspace),
            monitor: given_monitor(monitor),
        })
        .await
    }

    /// Where those places take their wallpapers from, until it is changed. The
    /// kind is `general`, `image`, `folder` or `favorites`, and the path is for
    /// the image or the folder.
    async fn set_place(
        &self,
        kind: String,
        path: String,
        workspace: u32,
        monitor: String,
    ) -> fdo::Result<()> {
        let source = match kind.as_str() {
            "general" => SourceRequest::General,
            "image" => SourceRequest::Image(path),
            "folder" => SourceRequest::Folder(path),
            "favorites" => SourceRequest::Favorites,
            _ => return Err(fdo::Error::Failed(format!("unknown kind of source \"{kind}\""))),
        };
        let (workspace, monitor) = (given_workspace(workspace), given_monitor(monitor));
        self.order(Command::SetPlace { source, workspace, monitor }).await
    }

    /// The image stays where it is.
    async fn set_favorite(&self, image: String, favorite: bool) -> fdo::Result<()> {
        self.order(Command::SetFavorite { image, favorite }).await
    }

    async fn set_picker_blur(&self, blur: bool) -> fdo::Result<()> {
        self.order(Command::SetPickerBlur(blur)).await
    }

    async fn add_folder(&self, folder: String) -> fdo::Result<()> {
        self.order(Command::AddFolder(folder)).await
    }

    async fn remove_folder(&self, folder: String) -> fdo::Result<()> {
        self.order(Command::RemoveFolder(folder)).await
    }

    /// A JSON document: see `mindo::Status`.
    async fn get_status(&self) -> fdo::Result<String> {
        self.ask(Command::GetStatus).await
    }

    /// The status may have changed. It has no details: whoever is interested
    /// asks for it.
    #[zbus(signal)]
    async fn changed(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
}

fn given_workspace(workspace: u32) -> Option<u32> {
    Some(workspace).filter(|&workspace| workspace != 0)
}

fn given_monitor(monitor: String) -> Option<String> {
    Some(monitor).filter(|monitor| !monitor.is_empty())
}

#[interface(name = "io.github.juanfer_rg.Mindo.Shell")]
impl Shell {
    /// The extension calls it when it starts and after every change. The
    /// answer is always a `Wallpapers` signal, once the images are ready.
    ///
    /// Each monitor is connector, vendor, product, serial and size, in
    /// physical pixels and already rotated.
    fn set_layout(
        &self,
        workspaces: u32,
        monitors: Vec<(String, String, String, String, u32, u32)>,
    ) {
        let monitors = monitors
            .into_iter()
            .map(|(connector, vendor, product, serial, width, height)| MonitorInfo {
                connector,
                vendor,
                product,
                serial,
                width,
                height,
            })
            .collect();
        let _ = self.events.send(Event::Layout { workspaces, monitors });
    }

    /// Nothing changes by itself while the screen is locked.
    fn set_locked(&self, locked: bool) {
        let _ = self.events.send(Event::Locked(locked));
    }

    /// The extension has been disabled.
    fn release(&self) {
        let _ = self.events.send(Event::Released);
    }

    /// Every combination of workspace and monitor: workspace from 1, connector
    /// and file. A missing one keeps the image it has.
    #[zbus(signal)]
    async fn wallpapers(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        rows: Vec<Row>,
    ) -> zbus::Result<()>;
}

pub fn connect(events: &Sender<Event>) -> zbus::Result<Connection> {
    let connection = zbus::block_on(async {
        connection::Builder::session()
            .serve_at(OBJECT_PATH, Control { events: events.clone() })
            .serve_at(OBJECT_PATH, Shell { events: events.clone() })
            .name(BUS_NAME)
            .build()
            .await
    })
    .map_err(|error| match error {
        zbus::Error::NameTaken => zbus::Error::Failure("it is already running".into()),
        error => error,
    })?;

    let watched = connection.clone();
    let events = events.clone();
    thread::Builder::new()
        .name("mindo-bus".into())
        .spawn(move || zbus::block_on(watch(&watched, &events)))
        .map_err(zbus::Error::from)?;
    Ok(connection)
}

pub fn send_wallpapers(connection: &Connection, rows: &[Row]) -> zbus::Result<()> {
    zbus::block_on(connection.emit_signal(
        None::<&str>,
        OBJECT_PATH,
        SHELL_INTERFACE,
        "Wallpapers",
        &(rows,),
    ))
}

/// Nothing is lost if nobody hears it.
pub fn send_changed(connection: &Connection) {
    let path = OBJECT_PATH;
    let signal = connection.emit_signal(None::<&str>, path, CONTROL_INTERFACE, "Changed", &());
    let _ = zbus::block_on(signal);
}

/// A desktop notification. It does not matter if it cannot be shown.
pub fn notify(connection: &Connection, title: &str, text: &str) {
    let (actions, hints) = (Vec::<&str>::new(), HashMap::<&str, zbus::Variant>::new());
    let body = ("Mindo", 0u32, ICON, title, text, actions, hints, -1i32);
    let _ = zbus::block_on(connection.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &body,
    ));
}

/// Forwards what happens on the bus. Ends with the connection.
async fn watch(connection: &Connection, events: &Sender<Event>) {
    if let Err(error) = try_watch(connection, events).await {
        eprintln!("cannot watch the session bus: {error}");
    }
    let _ = events.send(Event::Stop);
}

async fn try_watch(connection: &Connection, events: &Sender<Event>) -> zbus::Result<()> {
    let owner_changed = format!(
        "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',\
         member='NameOwnerChanged',arg0='{VARIETY_NAME}'"
    );
    let mut variety =
        MessageStream::for_match_rule(owner_changed.as_str(), connection, None).await?;
    let mut monitors = MessageStream::for_match_rule(
        "type='signal',interface='org.gnome.Mutter.DisplayConfig',member='MonitorsChanged'",
        connection,
        None,
    )
    .await?;

    let running = fdo::DBusProxy::new(connection)
        .await?
        .name_has_owner(VARIETY_NAME.try_into()?)
        .await
        .unwrap_or(false);
    if running {
        let _ = events.send(Event::Variety(true));
    }
    loop {
        let event = poll_fn(|context| {
            if let Poll::Ready(message) = poll_next(&mut variety, context) {
                let owner = message.map(|message| {
                    let body = message.body().deserialize::<(String, String, String)>();
                    body.is_ok_and(|(_, _, owner)| !owner.is_empty())
                });
                return Poll::Ready(owner.map(Event::Variety));
            }
            poll_next(&mut monitors, context).map(|message| message.map(|_| Event::MonitorsChanged))
        })
        .await;
        let Some(event) = event else { return Ok(()) };
        if events.send(event).is_err() {
            return Ok(());
        }
    }
}

/// The next message; `None` when the connection is over.
fn poll_next(stream: &mut MessageStream, context: &mut Context) -> Poll<Option<zbus::Message>> {
    use zbus::export::futures_core::Stream;
    Pin::new(stream).poll_next(context).map(|message| message?.ok())
}
