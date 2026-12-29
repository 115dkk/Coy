//! Fontconfig in the engine. Keep the system's choices and add fonts without asking for any family by name.
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use crate::Kind;

fn set(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// A variable or a link may name anything. Neither is a way to all that the person has.
pub(crate) fn outside_home() -> impl Fn(&PathBuf) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let home = env::home_dir().as_deref().map(real);
    move |path| path.is_absolute() && !home.as_ref().is_some_and(|home| home.starts_with(real(path)))
}

struct Personal {
    dirs: Vec<PathBuf>,
    config: Option<PathBuf>,
    legacy: Vec<PathBuf>,
}

fn personal() -> Personal {
    let home = env::home_dir();
    let theirs = |name, default: &str| set(name).or_else(|| Some(home.as_ref()?.join(default)));
    let allowed = outside_home();
    let mut dirs = Vec::new();
    dirs.extend(theirs("XDG_DATA_HOME", ".local/share").map(|path| path.join("fonts")));
    dirs.extend(home.iter().map(|path| path.join(".fonts")));
    dirs.extend(env::var_os("XDG_DATA_DIRS").iter().flat_map(env::split_paths).map(|path| path.join("fonts")));
    dirs.retain(&allowed);
    let config = theirs("XDG_CONFIG_HOME", ".config").map(|path| path.join("fontconfig")).filter(&allowed);
    let legacy = [".fonts.conf", ".fonts.conf.d"].into_iter().filter_map(|name| Some(home.as_ref()?.join(name))).filter(allowed).collect();
    Personal { dirs, config, legacy }
}

impl Personal {
    fn paths(self) -> impl Iterator<Item = PathBuf> {
        self.dirs.into_iter().chain(self.config).chain(self.legacy)
    }
}

// A relative FONTCONFIG_FILE is looked up on FONTCONFIG_PATH, not in the current directory.
fn original() -> PathBuf {
    let Some(file) = set("FONTCONFIG_FILE") else { return "/etc/fonts/fonts.conf".into() };
    if file.is_absolute() {
        return file;
    }
    let search = env::var_os("FONTCONFIG_PATH").unwrap_or_else(|| "/etc/fonts".into());
    env::split_paths(&search).map(|path| path.join(&file)).find(|path| path.is_file()).unwrap_or(file)
}

fn installed() -> Option<PathBuf> {
    env::current_exe().ok().map(|program| program.with_file_name("fonts")).filter(outside_home()).filter(|path| path.is_dir())
}

/// Only the fonts themselves, for Gecko's page processes. They have a second fence inside ours.
pub fn directories() -> Vec<PathBuf> {
    personal().dirs.into_iter().chain(installed()).filter(|path| path.to_str().is_some() && path.is_dir()).collect()
}

/// The reads to take along before changing HOME and FONTCONFIG_FILE. Grant the original file, not its parent folder.
pub fn to_read() -> Vec<PathBuf> {
    let base = original();
    let file = base.is_file().then_some(base).filter(outside_home());
    personal().paths().chain(installed()).chain(file).filter(|path| path.to_str().is_some() && path.exists()).collect()
}

fn element(xml: &mut String, tag: &str, path: &Path) {
    let Some(text) = path.to_str() else { return };
    let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;");
    let attributes = if tag == "include" { r#" ignore_missing="yes""# } else { "" };
    xml.push_str(&format!("  <{tag}{attributes}>{escaped}</{tag}>\n"));
}

/// Write the engine's FONTCONFIG_FILE before changing HOME. Only Gecko needs the person's paths spelled out.
pub fn write(cache: &Path, kind: Kind) -> io::Result<PathBuf> {
    let mut xml = String::from("<fontconfig>\n");
    element(&mut xml, "include", &original());
    if matches!(kind, Kind::Gecko | Kind::AgentGecko) {
        let person = personal();
        if let Some(folder) = &person.config {
            element(&mut xml, "include", &folder.join("fonts.conf"));
        }
        for dir in &person.dirs {
            element(&mut xml, "dir", dir);
        }
    }
    if let Some(folder) = installed() {
        element(&mut xml, "dir", &folder);
    }
    // When fontconfig makes the folder itself it also tries chmod, which neither fence permits.
    let directory = cache.join("fontconfig");
    if let Err(error) = fs::create_dir(&directory)
        && (error.kind() != io::ErrorKind::AlreadyExists || !directory.symlink_metadata()?.is_dir())
    {
        return Err(error);
    }
    element(&mut xml, "cachedir", &directory);
    xml.push_str("</fontconfig>\n");
    let file = cache.join("fonts.conf");
    // The previous engine could have left links under either name. Only open a file we made ourselves.
    let stage = cache.join(format!(".fonts-{}.tmp", std::process::id()));
    let mut output = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&stage)?;
    if let Err(error) = output.write_all(xml.as_bytes()).and_then(|()| fs::rename(&stage, &file)) {
        let _ = fs::remove_file(stage);
        return Err(error);
    }
    Ok(file)
}
