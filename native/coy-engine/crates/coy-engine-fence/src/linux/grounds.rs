//! What every engine reads on Linux beside its own folders. A running one was watched for it: Servo 0.9 with fontconfig and Mesa's software
//! renderer, from its start to its end.
//!
//! What is missing here on purpose:
//!
//! - `/etc` as a whole. A person's system has passwords in files there that everybody may read, as for a proxy or a package index.
//! - The graphics card (`/dev/dri`). The engine draws in software and opens none, and the drivers in the kernel are the largest thing that a page
//!   could attack from here.
//! - The caches of the person's (`~/.cache`). Other programs run what lies in Mesa's, so the engine has its own (`XDG_CACHE_HOME`).
//! - What other programs run and are connected to (`/proc`, `/sys/fs/cgroup`).
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const SYSTEM: &[&str] = &[
    "/usr",
    "/lib",
    "/lib32",
    "/lib64",
    // NixOS and Guix have all of their system in one folder, and the graphics library behind a link in another.
    "/nix/store",
    "/gnu/store",
    "/run/opengl-driver",
    "/run/current-system/sw/share",
    "/var/cache/fontconfig",
    // Which libraries and which graphics library there are.
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
    "/etc/glvnd",
    "/etc/egl",
    "/etc/drirc",
    "/etc/fonts",
    // Certificates, by the names that OpenSSL has for them on the systems there are. Not the folder of private keys beside them.
    "/etc/ssl/certs",
    "/etc/ssl/cert.pem",
    "/etc/ssl/ca-bundle.pem",
    "/etc/pki/tls/certs",
    "/etc/pki/tls/cert.pem",
    "/etc/pki/ca-trust",
    "/etc/ca-certificates",
    "/var/lib/ca-certificates",
    // Names and addresses.
    "/etc/hosts",
    "/etc/host.conf",
    "/etc/nsswitch.conf",
    "/etc/gai.conf",
    "/etc/services",
    "/etc/localtime",
    "/etc/timezone",
    "/dev/zero",
    "/dev/full",
    "/dev/random",
    "/dev/urandom",
    "/sys/devices/system/cpu",
    "/proc/cpuinfo",
    "/proc/meminfo",
    // Of itself: how much memory it has, and where its stack is.
    "/proc/self/maps",
    "/proc/self/stat",
    "/proc/self/statm",
    "/proc/self/status",
];

const NAME_SERVERS: &str = "/etc/resolv.conf";

/// Some of them are not there on most systems.
pub fn to_read() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = SYSTEM.iter().map(PathBuf::from).collect();
    paths.extend(libraries());
    paths.push(name_servers(Path::new(NAME_SERVERS)));
    // For the names in what it says when it panics.
    paths.extend(env::current_exe());
    let home = env::home_dir();
    let theirs = |variable: &str, otherwise: &str| set(variable).or_else(|| Some(home.as_ref()?.join(otherwise)));
    let fonts = [
        theirs("XDG_DATA_HOME", ".local/share").map(|folder| folder.join("fonts")),
        theirs("XDG_CONFIG_HOME", ".config").map(|folder| folder.join("fontconfig")),
        home.as_ref().map(|home| home.join(".fonts")),
        home.as_ref().map(|home| home.join(".fonts.conf")),
        home.as_ref().map(|home| home.join(".fonts.conf.d")),
    ];
    paths.extend(fonts.into_iter().flatten());
    paths.extend(env::var_os("XDG_DATA_DIRS").iter().flat_map(env::split_paths).map(|folder| folder.join("fonts")));
    // A variable may name anything, and none of these is a way to all that the person has.
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.into());
    let home = home.as_deref().map(real);
    paths.retain(|path| path.is_absolute() && !home.as_ref().is_some_and(|home| home.starts_with(real(path))));
    paths
}

fn set(variable: &str) -> Option<PathBuf> {
    env::var_os(variable).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Where the system's linker looks beside `/usr`: a maker of graphics drivers has a folder in `/opt`. Then where the person has told it to.
fn libraries() -> Vec<PathBuf> {
    let lists = fs::read_dir("/etc/ld.so.conf.d").into_iter().flatten().flatten().map(|entry| entry.path());
    let lines: Vec<String> = lists.filter_map(|list| fs::read_to_string(list).ok()).collect();
    let folders = lines.iter().flat_map(|list| list.lines()).map(str::trim).filter(|line| line.starts_with('/')).map(PathBuf::from);
    folders.chain(env::var_os("LD_LIBRARY_PATH").iter().flat_map(env::split_paths)).collect()
}

/// The file that says which computer knows the names. Whoever keeps it puts a new one into its place when the network changes, and a rule for the
/// old one is none for that. So it is the folder where that is one for such files alone, as `/run/systemd/resolve`.
///
/// Where the file itself lies in `/etc`, the engine does not see the new one, and finds no names after a change of the network until it is
/// started again.
fn name_servers(file: &Path) -> PathBuf {
    let real = fs::canonicalize(file).unwrap_or_else(|_| file.into());
    match real.parent() {
        Some(folder) if folder.starts_with("/run") && folder != "/run" => folder.into(),
        _ => real,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_name_servers_that_is_replaced_is_read_from_its_folder() {
        assert_eq!(name_servers(Path::new("/nowhere/resolv.conf")), Path::new("/nowhere/resolv.conf"));
        // Not every system lets a test write below /run, and a link does not have to lead anywhere for the rest.
        let folder = env::temp_dir().join(format!("coy-fence-names-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (file, link) = (folder.join("list"), folder.join("resolv.conf"));
        fs::write(&file, "").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let real = fs::canonicalize(&file).unwrap();
        assert_eq!(name_servers(&link), if real.starts_with("/run") { real.parent().unwrap().to_owned() } else { real });
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_that_is_read_holds_the_persons_folder() {
        let home = env::home_dir().unwrap();
        assert!(to_read().iter().all(|path| path.is_absolute() && !home.starts_with(path)));
    }
}
