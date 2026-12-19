//! The desktop-independent core of Mindo: which image goes where, the
//! configuration, and the cache of images already fitted to each monitor.

pub mod cache;
pub mod config;
pub mod engine;
pub mod files;
pub mod interval;
pub mod library;
pub mod monitor;
pub mod slot;
pub mod source;
pub mod state;
pub mod variety;

pub use cache::{Cache, CacheError, Target};
pub use config::{Config, MAX_FOLDERS, Order};
pub use engine::Engine;
pub use interval::Interval;
pub use library::Library;
pub use monitor::{MonitorId, MonitorInfo};
pub use slot::{Mode, Slot};
pub use source::{Place, Source};
pub use state::State;
