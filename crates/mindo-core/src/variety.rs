//! Reads the local folders configured in Variety. Nothing here writes.

use std::path::{Path, PathBuf};

use crate::library::expand_home;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarietyFolder {
    pub path: PathBuf,
    /// Whether Variety was using it.
    pub enabled: bool,
}

/// `~/.config/variety/variety.conf`
pub fn config_file() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    base.unwrap_or_else(|| expand_home(Path::new("~/.config"))).join("variety/variety.conf")
}

/// The folders that still exist, the ones in use first. Sources from the
/// internet are left out.
pub fn folders() -> Vec<VarietyFolder> {
    let Ok(text) = std::fs::read(config_file()) else { return Vec::new() };
    let mut folders = parse(&String::from_utf8_lossy(&text));
    folders.retain(|folder| folder.path.is_dir());
    folders.sort_by_key(|folder| !folder.enabled);
    folders
}

/// Lines such as `src3 = True|folder|/usr/share/backgrounds`.
fn parse(text: &str) -> Vec<VarietyFolder> {
    let options = || {
        text.lines().filter(|line| !line.trim_start().starts_with('#')).filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            Some((key.trim(), unquote(value.trim())))
        })
    };
    let option = |name: &str, fallback: &str| {
        let found = options().find(|(key, _)| *key == name).map(|(_, value)| value);
        expand_home(Path::new(found.filter(|value| !value.is_empty()).unwrap_or(fallback)))
    };
    let mut folders: Vec<VarietyFolder> = Vec::new();
    for (key, value) in options() {
        let is_source = key
            .strip_prefix("src")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let mut parts = value.splitn(3, '|');
        let (Some(enabled), Some(kind), Some(location)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = match kind {
            _ if !is_source => continue,
            "folder" => expand_home(Path::new(location)),
            "favorites" => option("favorites_folder", "~/.config/variety/Favorites"),
            "fetched" => option("fetched_folder", "~/.config/variety/Fetched"),
            _ => continue,
        };
        let enabled = enabled.eq_ignore_ascii_case("true");
        match folders.iter_mut().find(|known| known.path == path) {
            Some(known) => known.enabled |= enabled,
            None if path.is_absolute() => folders.push(VarietyFolder { path, enabled }),
            None => {}
        }
    }
    folders
}

fn unquote(value: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|&quote| value.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_folders_are_read() {
        let found = parse(
            "# src0 = True|folder|/commented\n\
             favorites_folder = /fav\n\
             [sources]\n\
             src1 = False|favorites|The Favorites folder\n\
             src2 = True|folder|/pictures/a b\n\
             src3 = \"True|folder|/with, comma\"\n\
             src4 = True|unsplash|High-resolution photos\n\
             src5 = False|folder|/off\n\
             src6 = False|folder|/pictures/a b\n\
             src7 = True|folder|relative\n\
             src = True|folder|/no-number\n\
             src8 = damaged\n",
        );
        let found: Vec<_> = found.iter().map(|f| (f.path.to_str().unwrap(), f.enabled)).collect();
        assert_eq!(
            found,
            [("/fav", false), ("/pictures/a b", true), ("/with, comma", true), ("/off", false)]
        );
    }
}
