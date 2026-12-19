//! The service and the extension, over D-Bus.

use gtk::{gio, glib, prelude::*};
use mindo::{BUS_NAME, CONTROL_INTERFACE, EXTENSION, OBJECT_PATH, PICKER_ID, PICKER_PATH, Status};

/// Preparing a large image for several monitors takes time.
const TIMEOUT_MS: i32 = 15_000;
/// Nobody waits longer than this for a window.
const STARTUP_TIMEOUT_MS: i32 = 3_000;

/// What the extension tells.
const PLACE_PATH: &str = "/io/github/juanfer_rg/Mindo/Place";
const PLACE_INTERFACE: &str = "io.github.juanfer_rg.Mindo.Place";

/// Workspace, from 1, and connector of the monitor.
pub type Place = (u32, String);

/// D-Bus starts the service if it is not running. Blocks.
pub fn status_now(bus: &gio::DBusConnection) -> Result<Status, String> {
    let answer = bus.call_sync(
        Some(BUS_NAME),
        OBJECT_PATH,
        CONTROL_INTERFACE,
        "GetStatus",
        None,
        None,
        gio::DBusCallFlags::NONE,
        STARTUP_TIMEOUT_MS,
        gio::Cancellable::NONE,
    );
    read_status(answer)
}

/// Where the user is, if the extension is there to tell it. Blocks.
pub fn place_now(bus: &gio::DBusConnection) -> Option<Place> {
    let answer = bus.call_sync(
        Some("org.gnome.Shell"),
        PLACE_PATH,
        PLACE_INTERFACE,
        "Get",
        None,
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        STARTUP_TIMEOUT_MS,
        gio::Cancellable::NONE,
    );
    answer.ok()?.get()
}

pub async fn status() -> Result<Status, String> {
    read_status(request("GetStatus", None).await)
}

pub async fn call(method: &str, arguments: Option<glib::Variant>) -> Result<(), String> {
    request(method, arguments).await.map(drop).map_err(explain)
}

/// Whether GNOME found the extension, and has just enabled it.
pub async fn enable_extension() -> Result<bool, String> {
    let (path, interface) = ("/org/gnome/Shell", "org.gnome.Shell.Extensions");
    let arguments = (EXTENSION,).to_variant();
    let answer = send("org.gnome.Shell", path, interface, "EnableExtension", Some(arguments));
    let (found,): (bool,) =
        answer.await.map_err(explain)?.get().ok_or("unexpected answer from GNOME Shell")?;
    Ok(found)
}

/// Whether nothing in the desktop uses the shortcut. Only the extension knows.
pub async fn is_shortcut_free(accelerator: &str) -> Option<bool> {
    let arguments = Some((accelerator,).to_variant());
    let answer = send("org.gnome.Shell", PLACE_PATH, PLACE_INTERFACE, "IsShortcutFree", arguments);
    answer.await.ok()?.get::<(bool,)>().map(|(free,)| free)
}

pub async fn open_picker() -> Result<(), String> {
    let data = glib::VariantDict::new(None).end();
    let arguments = glib::Variant::tuple_from_iter([data]);
    let interface = "org.freedesktop.Application";
    let answer = send(PICKER_ID, PICKER_PATH, interface, "Activate", Some(arguments)).await;
    answer.map(drop).map_err(explain)
}

async fn request(
    method: &str,
    arguments: Option<glib::Variant>,
) -> Result<glib::Variant, glib::Error> {
    send(BUS_NAME, OBJECT_PATH, CONTROL_INTERFACE, method, arguments).await
}

async fn send(
    name: &str,
    path: &str,
    interface: &str,
    method: &str,
    arguments: Option<glib::Variant>,
) -> Result<glib::Variant, glib::Error> {
    let bus = gio::bus_get_future(gio::BusType::Session).await?;
    bus.call_future(
        Some(name),
        path,
        interface,
        method,
        arguments.as_ref(),
        None,
        gio::DBusCallFlags::NONE,
        TIMEOUT_MS,
    )
    .await
}

fn read_status(answer: Result<glib::Variant, glib::Error>) -> Result<Status, String> {
    let (text,): (String,) = answer.map_err(explain)?.get().ok_or("unexpected answer")?;
    serde_json::from_str(&text).map_err(|error| format!("unexpected answer: {error}"))
}

/// The message of the service, without the name of the error.
pub fn explain(mut error: glib::Error) -> String {
    gio::DBusError::strip_remote_error(&mut error);
    error.message().to_owned()
}
