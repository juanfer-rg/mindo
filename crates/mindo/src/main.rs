//! The `mindo` command: a client of the service.

use std::{collections::HashMap, env, path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand, ValueEnum};
use mindo::{
    BUS_NAME, CONTROL_INTERFACE, Display, OBJECT_PATH, PICKER_ID, PICKER_PATH, SETTINGS_ID,
    SETTINGS_PATH, Status, UNIT,
};
use mindo_core::Source;
use zbus::{Connection, DynamicType, Message, proxy};

/// Change the wallpaper per workspace, per monitor, or per both.
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Arguments {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Show the next wallpapers
    Next,
    /// Go back to the previous wallpapers
    Previous,
    /// Stop the automatic changes
    Pause,
    /// Continue the automatic changes
    Resume,
    /// Pause or resume
    Toggle,
    /// Set the time between changes
    Interval {
        /// A number and a unit, such as 30s, 15m or 2h. At least 5s
        time: String,
    },
    /// Choose what gets a wallpaper of its own
    Mode { mode: ModeName },
    /// Choose the order of the images
    Order { order: OrderName },
    /// Show an image until the next change
    ///
    /// Without --workspace or --monitor, it goes to all of them.
    Set {
        image: PathBuf,
        /// The position of the workspace, from 1
        #[arg(long, value_name = "NUMBER", value_parser = clap::value_parser!(u32).range(1..))]
        workspace: Option<u32>,
        /// The connector of the monitor, such as eDP-1
        #[arg(long, value_name = "CONNECTOR")]
        monitor: Option<String>,
    },
    /// Choose where a workspace or a monitor takes its wallpapers from
    ///
    /// Without --workspace or --monitor, it is for all of them.
    Place {
        #[command(subcommand)]
        source: PlaceSource,
        /// The position of the workspace, from 1
        #[arg(long, global = true, value_name = "NUMBER", value_parser = clap::value_parser!(u32).range(1..))]
        workspace: Option<u32>,
        /// The connector of the monitor, such as eDP-1
        #[arg(long, global = true, value_name = "CONNECTOR")]
        monitor: Option<String>,
    },
    /// Manage the favorite images. The files stay where they are
    #[command(subcommand)]
    Favorite(FavoriteAction),
    /// Manage the folders with images
    #[command(subcommand)]
    Folder(FolderAction),
    /// Open the wallpaper picker
    Picker,
    /// Open the settings window
    Settings,
    /// Start Mindo with the session, or stop doing it
    Autostart { state: Switch },
    /// Show the current state
    Status {
        /// For scripts
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PlaceSource {
    /// The general folders, as the rest
    General,
    /// Always the same image
    Image { path: PathBuf },
    /// The images in a folder and everything below it
    Folder { path: PathBuf },
    /// The favorite images
    Favorites,
}

#[derive(Subcommand)]
enum FavoriteAction {
    Add { image: PathBuf },
    Remove { image: PathBuf },
    List,
}

#[derive(Subcommand)]
enum FolderAction {
    /// Use the images in a folder and everything below it
    Add { path: PathBuf },
    /// Stop using a folder. Its images are not touched
    Remove { path: PathBuf },
    /// List the folders
    List,
}

#[derive(Clone, Copy, ValueEnum)]
enum ModeName {
    /// One wallpaper per workspace
    Workspace,
    /// One wallpaper per monitor
    Monitor,
    /// One per combination of workspace and monitor
    Combined,
}

#[derive(Clone, Copy, ValueEnum)]
enum OrderName {
    /// All the images, shuffled, before repeating any
    Random,
    /// By name
    Sequential,
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    match zbus::block_on(run(arguments.action)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mindo: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(action: Action) -> Result<()> {
    let bus = Connection::session().await.map_err(|e| format!("cannot reach D-Bus: {e}"))?;
    let client = Client { bus };
    match action {
        Action::Status { json } => {
            client.require_running().await?;
            let text = client.status_text().await?;
            if json {
                println!("{text}");
            } else {
                print_status(&serde_json::from_str(&text)?);
            }
            return Ok(());
        }
        Action::Folder(FolderAction::List) => {
            for folder in client.status().await?.folders {
                println!("{folder}");
            }
            return Ok(());
        }
        Action::Autostart { state } => return client.set_autostart(state).await,
        Action::Favorite(FavoriteAction::List) => {
            for image in client.status().await?.favorites {
                println!("{image}");
            }
            return Ok(());
        }
        Action::Picker => return client.open(PICKER_ID, PICKER_PATH).await,
        Action::Settings => return client.open(SETTINGS_ID, SETTINGS_PATH).await,

        Action::Next => client.call("Next", &()).await?,
        Action::Previous => client.call("Previous", &()).await?,
        Action::Pause => client.call("Pause", &()).await?,
        Action::Resume => client.call("Resume", &()).await?,
        Action::Toggle => client.call("Toggle", &()).await?,
        Action::Interval { time } => client.call("SetInterval", &(time,)).await?,
        Action::Mode { mode } => client.call("SetMode", &(name_of(mode),)).await?,
        Action::Order { order } => client.call("SetOrder", &(name_of(order),)).await?,
        Action::Set { image, workspace, monitor } => {
            let body = (absolute(image)?, workspace.unwrap_or(0), monitor.unwrap_or_default());
            client.call("SetWallpaper", &body).await?
        }
        Action::Place { source, workspace, monitor } => {
            let (kind, path) = match source {
                PlaceSource::General => ("general", String::new()),
                PlaceSource::Image { path } => ("image", absolute(path)?),
                PlaceSource::Folder { path } => ("folder", absolute(path)?),
                PlaceSource::Favorites => ("favorites", String::new()),
            };
            let body = (kind, path, workspace.unwrap_or(0), monitor.unwrap_or_default());
            client.call("SetPlace", &body).await?
        }
        Action::Favorite(FavoriteAction::Add { image }) => {
            client.call("SetFavorite", &(absolute(image)?, true)).await?
        }
        Action::Favorite(FavoriteAction::Remove { image }) => {
            client.call("SetFavorite", &(absolute(image)?, false)).await?
        }
        Action::Folder(FolderAction::Add { path }) => {
            client.call("AddFolder", &(absolute(path)?,)).await?
        }
        Action::Folder(FolderAction::Remove { path }) => {
            client.call("RemoveFolder", &(absolute(path)?,)).await?
        }
    };
    // The change has been made, but it may not be visible.
    for warning in client.status().await?.warnings {
        eprintln!("warning: {warning}");
    }
    Ok(())
}

struct Client {
    bus: Connection,
}

impl Client {
    /// D-Bus starts the service if it is not running.
    async fn call<B: serde::Serialize + DynamicType>(
        &self,
        method: &str,
        body: &B,
    ) -> Result<Message> {
        self.bus
            .call_method(Some(BUS_NAME), OBJECT_PATH, Some(CONTROL_INTERFACE), method, body)
            .await
            .map_err(|error| match error {
                // The message of the service, without the name of the error.
                zbus::Error::MethodError(name, Some(message), _)
                    if name.as_str() == "org.freedesktop.DBus.Error.Failed" =>
                {
                    message.into()
                }
                error => format!("cannot talk to the service: {error}").into(),
            })
    }

    async fn status_text(&self) -> Result<String> {
        Ok(self.call("GetStatus", &()).await?.body().deserialize()?)
    }

    async fn status(&self) -> Result<Status> {
        Ok(serde_json::from_str(&self.status_text().await?)?)
    }

    /// Asking for the state must not start the service.
    async fn require_running(&self) -> Result<()> {
        let bus = zbus::fdo::DBusProxy::new(&self.bus).await?;
        if bus.name_has_owner(BUS_NAME.try_into()?).await? {
            return Ok(());
        }
        Err(format!("the service is not running. Start it with: systemctl --user start {UNIT}")
            .into())
    }

    /// D-Bus starts it, or tells the one that is open to come to the front.
    async fn open(&self, id: &str, path: &str) -> Result<()> {
        // What the desktop gave to this command to let a window have the focus.
        let token = env::var("XDG_ACTIVATION_TOKEN").ok();
        let data: HashMap<_, _> = token
            .iter()
            .map(|token| ("activation-token", zbus::Variant::from(token.as_str())))
            .collect();
        let interface = Some("org.freedesktop.Application");
        self.bus
            .call_method(Some(id), path, interface, "Activate", &(data,))
            .await
            .map_err(|error| format!("cannot open the window: {error}"))?;
        Ok(())
    }

    async fn set_autostart(&self, state: Switch) -> Result<()> {
        let systemd = SystemdProxy::new(&self.bus).await?;
        let result = match state {
            Switch::On => systemd.enable_unit_files(&[UNIT], false, true).await.map(drop),
            Switch::Off => systemd.disable_unit_files(&[UNIT], false).await.map(drop),
        };
        result.map_err(|error| format!("cannot change the automatic start: {error}"))?;
        Ok(systemd.reload().await?)
    }
}

/// The user's instance of systemd.
#[proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Systemd {
    fn enable_unit_files(
        &self,
        files: &[&str],
        runtime: bool,
        force: bool,
    ) -> zbus::Result<(bool, Vec<(String, String, String)>)>;
    fn disable_unit_files(
        &self,
        files: &[&str],
        runtime: bool,
    ) -> zbus::Result<Vec<(String, String, String)>>;
    fn reload(&self) -> zbus::Result<()>;
}

fn name_of(value: impl ValueEnum) -> String {
    value.to_possible_value().map(|value| value.get_name().to_owned()).unwrap_or_default()
}

/// The service does not know the folder where the command runs.
fn absolute(path: PathBuf) -> Result<String> {
    // Also removes a final slash and any `..`, if the path exists.
    let path = path.canonicalize().or_else(|_| std::path::absolute(path))?;
    path.into_os_string().into_string().map_err(|_| "the path is not valid UTF-8".into())
}

fn print_status(status: &Status) {
    let changes = match (status.paused, status.next_change_seconds) {
        (true, _) => "paused".into(),
        (false, Some(seconds)) => format!("next one in {}", duration(seconds)),
        (false, None) => "waiting".into(),
    };
    println!("Mode:      {}", status.mode);
    println!("Changes:   every {}, {changes}", status.interval);
    println!("Images:    {} in {} order", status.images, order_name(status));
    for folder in &status.folders {
        println!("Folder:    {folder}");
    }
    let display = match status.display {
        Display::Extension => "GNOME Shell extension",
        Display::Spanned => "one image across all monitors, without the extension",
        Display::None => "nothing yet",
    };
    println!("Shown by:  {display}");
    for wallpaper in &status.wallpapers {
        let place = match (wallpaper.workspace, &wallpaper.monitor) {
            (Some(workspace), Some(monitor)) => format!("workspace {workspace}, {monitor}"),
            (Some(workspace), None) => format!("workspace {workspace}"),
            (None, Some(monitor)) => monitor.clone(),
            (None, None) => "everywhere".into(),
        };
        let source = match &wallpaper.source {
            None => String::new(),
            Some(Source::Image(_)) => " (fixed)".into(),
            Some(Source::Folder(folder)) => format!(" (from {})", folder.display()),
            Some(Source::Favorites) => " (from the favorites)".into(),
        };
        println!("  {place}: {}{source}", wallpaper.image);
    }
    for warning in &status.warnings {
        println!("Warning: {warning}");
    }
}

fn order_name(status: &Status) -> &'static str {
    match status.order {
        mindo_core::Order::Random => "random",
        mindo_core::Order::Sequential => "sequential",
    }
}

fn duration(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}
