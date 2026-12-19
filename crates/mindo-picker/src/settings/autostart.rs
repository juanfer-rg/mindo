//! Whether systemd starts the service with the session.

use gtk::{gio, glib, prelude::*};
use mindo::UNIT;

pub async fn is_enabled() -> Result<bool, String> {
    let (state,): (String,) = call("GetUnitFileState", Some((UNIT,).to_variant()))
        .await?
        .get()
        .ok_or("unexpected answer from systemd")?;
    Ok(state.starts_with("enabled"))
}

pub async fn set_enabled(enable: bool) -> Result<(), String> {
    if enable {
        call("EnableUnitFiles", Some((vec![UNIT], false, true).to_variant())).await?;
    } else {
        call("DisableUnitFiles", Some((vec![UNIT], false).to_variant())).await?;
    }
    call("Reload", None).await.map(drop)
}

async fn call(method: &str, arguments: Option<glib::Variant>) -> Result<glib::Variant, String> {
    let answer = async {
        let bus = gio::bus_get_future(gio::BusType::Session).await?;
        bus.call_future(
            Some("org.freedesktop.systemd1"),
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
            method,
            arguments.as_ref(),
            None,
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await
    };
    answer.await.map_err(|error| format!("Cannot ask systemd: {}", crate::bus::explain(error)))
}
