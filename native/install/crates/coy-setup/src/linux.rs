//! Linux: where a person's files are, the entry in the list of programs, and the programs that run. All of it is files.
use crate::plan::{Entry, IDENTITY, Places, Shortcut};
use crate::system::{Program, System};
use crate::words;
use coy_home::Home;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What Computer Use installs for the shell of GNOME when a person turns it on there (`mixdog-brand`, `GNOME_UUID`).
const EXTENSION: &str = "gnome-shell/extensions/coy-windows@115dkk.github.io";

/// The first of these that is set decides, as for every program on such a system. `LANGUAGE` is a list, and comes before them.
pub fn languages() -> Vec<String> {
    let set = |name: &&str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let first = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(set);
    // Somebody whose system speaks nothing in particular has no language, whatever the list says.
    let speaks = first.as_deref().is_some_and(|first| first != "C" && first != "POSIX");
    let list = set(&"LANGUAGE").filter(|_| speaks).unwrap_or_default();
    list.split(':').filter(|one| !one.is_empty()).map(str::to_owned).chain(first).collect()
}

impl Places {
    pub fn usual() -> Option<Self> {
        let person = std::env::home_dir().filter(|person| person.is_absolute())?;
        let home = Home::usual()?;
        // The home lies in the folder that all of the person's programs share.
        let share = home.root().parent()?.to_owned();
        Some(Self {
            menu: share.join("applications"),
            desktop: None,
            entry: None,
            notifications: None,
            leftovers: vec![share.join(EXTENSION)],
            data: Self::data_of(&person),
            person,
            home,
        })
    }
}

pub struct ThisSystem;

impl System for ThisSystem {
    fn make_shortcut(&self, shortcut: &Shortcut) -> io::Result<()> {
        let folder = shortcut.path.parent().ok_or(ErrorKind::InvalidInput)?;
        fs::create_dir_all(folder)?;
        coy_home::write_whole(&shortcut.path, desktop_entry(shortcut)?.as_bytes())
    }

    fn remove_shortcut(&self, shortcut: &Shortcut) -> io::Result<()> {
        let ours = desktop_entry(shortcut)?;
        let starts = |text: &str| text.lines().find(|line| line.starts_with("Exec=")).map(str::to_owned);
        match fs::read_to_string(&shortcut.path) {
            Ok(there) if starts(&there) == starts(&ours) => fs::remove_file(&shortcut.path),
            Ok(_) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn write_entry(&self, _: &Entry) -> io::Result<()> {
        Ok(())
    }

    fn has_key(&self, _: &str) -> bool {
        false
    }

    fn remove_key(&self, _: &str) -> io::Result<()> {
        Ok(())
    }

    fn today(&self) -> Option<String> {
        None
    }

    fn running(&self, folder: &Path) -> Vec<Program> {
        let Ok(folder) = folder.canonicalize() else { return Vec::new() };
        let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
        processes
            .filter_map(|process| {
                let id = process.file_name().to_str()?.parse().ok()?;
                Some(Program { id, path: coy_home::program_of(id).filter(|path| path.starts_with(&folder))? })
            })
            .collect()
    }

    fn close(&self, program: &Program) {
        let Ok(id) = i32::try_from(program.id) else { return };
        // SAFETY: the call takes no pointer.
        unsafe { libc::kill(id, libc::SIGTERM) };
    }

    fn ask_core(&self, coyd: &Path, arguments: &[&str]) -> io::Result<String> {
        crate::system::answer(Command::new(coyd).args(arguments))
    }

    fn start(&self, shortcut: &Shortcut) -> io::Result<()> {
        Command::new(&shortcut.leads_to).current_dir(&shortcut.starts_in).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
    }

    fn leave(&self, copy: &Path) -> io::Result<()> {
        // A program that runs keeps its file until it ends, and nobody else sees it any more.
        match fs::remove_file(copy) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// The entry in the list of programs (the Desktop Entry Specification of freedesktop.org).
fn desktop_entry(shortcut: &Shortcut) -> io::Result<String> {
    // The file is UTF-8, and a line of it ends where a name has a new line. No home is called like that.
    let text = |path: &Path| match path.to_str() {
        Some(text) if !text.contains(['\n', '\r']) => Ok(text.to_owned()),
        _ => Err(io::Error::new(ErrorKind::InvalidInput, "the folder has a name that cannot be written down")),
    };
    let mut kinds = String::new();
    for words in words::ALL.into_iter().skip(1) {
        kinds += &format!("Comment[{}]={}\n", words.tag.replace('-', "_"), words.kind);
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Coy\nComment={}\n{kinds}Exec={}\nIcon={}\nTerminal=false\nCategories=Development;\n\
         StartupNotify=true\nStartupWMClass={IDENTITY}\n",
        words::ALL[0].kind,
        quoted(&text(&shortcut.leads_to)?),
        text(&shortcut.icon)?.replace('\\', r"\\"),
    ))
}

/// A path as `Exec` has it: in quotation marks, with a backslash before what means something there. All of that is a string once more, in which a
/// backslash is written twice. And a percent sign, which begins a place for a file, is doubled.
fn quoted(path: &str) -> String {
    let mut quoted = String::from("\"");
    for letter in path.chars() {
        match letter {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend(['\\', '\\', letter]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(letter),
        }
    }
    quoted.push('"');
    quoted
}

impl Places {
    /// `~/.coy`, or what `COY_HOME` names, as the core has it (`mixdog-core-config`). `None` if nothing there looks like Coy's.
    pub(crate) fn data_of(person: &Path) -> Option<PathBuf> {
        let set = std::env::var_os("COY_HOME").filter(|set| !set.is_empty()).map(PathBuf::from);
        crate::plan::is_data(set.unwrap_or_else(|| person.join(".coy")), person)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_means_nothing_else_in_the_entry() {
        assert_eq!(quoted("/home/한 글/coy/Coy"), "\"/home/한 글/coy/Coy\"");
        assert_eq!(quoted(r#"/a%f"b"/$c`d`\e"#), r#""/a%%f\\"b\\"/\\$c\\`d\\`\\\\e""#);
        let shortcut = |name: &str| Shortcut {
            path: "/x.desktop".into(),
            leads_to: Path::new(name).join("Coy"),
            icon: Path::new(name).join("coy.svg"),
            starts_in: "/".into(),
        };
        assert!(desktop_entry(&shortcut("/a\nExec=evil")).is_err());
        let entry = desktop_entry(&shortcut("/home/a b")).unwrap();
        assert!(entry.contains("\nExec=\"/home/a b/Coy\"\nIcon=/home/a b/coy.svg\n") && entry.contains("\nComment[ko]=AI 코딩 에이전트\n"), "{entry}");
        assert!(entry.contains("\nComment[pt_BR]=") && entry.contains("\nComment[zh_TW]="), "{entry}");
    }
}
