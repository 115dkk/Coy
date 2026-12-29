//! What the engine may open on Windows beside what every user of the computer may: its folders, its program and the person's own fonts.
//!
//! Its token shuts the person's own name out, so a folder is opened by the name of the person's session at the computer. Who else has that name?
//! Every program of the person's in this session, which may open the folder anyway. And the processes that other browsers keep behind a fence of
//! their own: they are denied, by the mark that their tokens have and this one's has not. Another person who is signed in at the same time has
//! another session. After the next sign-in the name is a new one, and the folders are given it at the next start.
//!
//! The other engines have the session's name too. Each is denied by the name of its kind (`names.rs`), in each folder and in all that is in it.
use std::fs;
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ,
    FILE_GENERIC_WRITE, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

use super::entries::{self, HANDED_DOWN, TO_ALL_WITHIN, with_session};
use super::names::{List, Rights, denies_the_others};
use super::token::Person;
use crate::Grounds;

/// Without the right to run what lies there.
const READ: u32 = FILE_GENERIC_READ;
const WRITE: u32 = FILE_GENERIC_READ | FILE_GENERIC_WRITE;

/// Gives the engine's folders their rights, and what is in them. Neither goes through a link: an engine that was taken over could have put one there
/// that leads to the person's own files, and this runs with all that the person may.
pub fn open(own: &Grounds, person: &Person) -> io::Result<()> {
    // Two first starts must not overwrite each other's additions to an old list.
    let _lock = if let Some(root) = own.write.first().and_then(|profile| own.kind.root(profile)) {
        let file = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(root.join("engine-rights.lock"))?;
        file.lock()?;
        Some(file)
    } else {
        None
    };
    for folder in &own.others {
        deny(folder, own.kind)?;
    }
    // Gecko's desktop channel belongs to the host, not to its child. Never grant the child access to it.
    if matches!(own.kind, crate::Kind::Gecko | crate::Kind::AgentGecko)
        && let Some(profile) = own.write.first().filter(|profile| own.kind.root(profile).is_some())
    {
        let frames = profile.with_file_name("frames");
        if !own.share.contains(&frames) {
            for kind in crate::Kind::ALL {
                deny(&frames, kind)?;
            }
        }
    }
    // No one but the person, the system and the administrators, for a start.
    let other = denies_the_others(own.kind, "OICI;FA");
    let ours = format!("(D;OICI;FA;;;RC){other}(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{})", person.name);
    let session = &person.session;
    let reads = format!("D:P{ours}(A;OICI;{READ:#x};;;{session})");
    // The folder itself stays where it is. What is in it may be deleted, and is at the low level, where the engine may write.
    let writes = format!("D:P{ours}(A;;{WRITE:#x};;;{session})(A;OICIIO;{:#x};;;{session})S:(ML;OICI;NW;;;LW)", WRITE | DELETE);
    let within = format!("D:{ours}(A;OICI;{:#x};;;{session})S:(ML;OICI;NW;;;LW)", WRITE | DELETE);
    for (folders, top, within) in [(&own.read, &reads, &reads), (&own.write, &writes, &within), (&own.share, &writes, &within)] {
        let (top, within) = (Rights::parse(top)?, Rights::parse(within)?);
        for folder in folders {
            give(folder, &top, &within).map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", folder.display())))?;
        }
    }
    Ok(())
}

/// Old installations granted the whole session access. Add only the missing denial, never a grant.
fn deny(folder: &Path, kind: crate::Kind) -> io::Result<()> {
    let top = match opened(folder, CHANGE_LIST) {
        Ok(Some((thing, true))) => thing,
        // Its owner takes the link away when it starts next. Nothing of a sibling lies behind it, and other rights on what does
        // could touch the person's own files.
        Ok(None) => {
            eprintln!("WARN skipping linked engine folder: {}", folder.display());
            return Ok(());
        }
        Ok(Some((_, false))) => return Err(leads_elsewhere()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let rights = Rights::parse(&format!("D:(D;OICI;FA;;;{})", super::names::of_kind(kind)))?;
    let acl = rights.list()?;
    // SAFETY: the parsed ACL has one entry after its header and lives as long as rights.
    let entry = unsafe {
        let start = acl.add(1).cast::<u8>();
        let length = u16::from_le_bytes([*start.add(2), *start.add(3)]);
        std::slice::from_raw_parts(start, usize::from(length))
    };
    let amend = |file: &fs::File| -> io::Result<Option<List>> {
        let invalid = || io::Error::other("cannot deny access to another engine's folder");
        let mut list = List::of(file.as_raw_handle())?.ok_or_else(invalid)?;
        let bytes = entries::with_denial(&list.bytes, entry).ok_or_else(invalid)?;
        if bytes == list.bytes {
            return Ok(None);
        }
        list.bytes = bytes;
        Ok(Some(list))
    };
    // Write the top last so a failed start retries the entire tree.
    let Some(list) = amend(&top)? else { return Ok(()) };
    each_within(folder, |path| {
        let Some((thing, directory)) = opened(path, CHANGE_LIST)? else { return Ok(false) };
        if let Some(changed) = amend(&thing)? {
            changed.set(thing.as_raw_handle())?;
        }
        Ok(directory)
    })?;
    list.set(top.as_raw_handle())
}

/// Rights that only the person has, for the file that the engine must not be able to read and for its folder. Coy's own may be one that everybody
/// reads, as on a second disk.
pub fn close(file: &Path, person: &Person) -> io::Result<()> {
    let ours = Rights::parse(&format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{})", person.name))?;
    file.ancestors().take(2).try_for_each(|path| match opened(path, CHANGE)? {
        Some((thing, _)) => ours.set(thing.as_raw_handle()),
        None => Err(leads_elsewhere()),
    })
}

/// What it takes to change the list of a thing, and its level too.
const CHANGE_LIST: u32 = READ_CONTROL | WRITE_DAC;
const CHANGE: u32 = CHANGE_LIST | WRITE_OWNER;

/// The thing itself, and whether it is a folder. None for a link: what it leads to is not opened.
fn opened(path: &Path, rights: u32) -> io::Result<Option<(fs::File, bool)>> {
    let mut options = fs::OpenOptions::new();
    options.access_mode(rights).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    let thing = options.open(path)?;
    // Of what is open, and not of what has the name by now.
    let about = thing.metadata()?;
    let is_link = about.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    Ok((!is_link).then(|| (thing, about.is_dir())))
}

fn leads_elsewhere() -> io::Error {
    io::Error::other("it is no folder but leads to another one")
}

/// Calls `visit` for all that is in a folder, and goes into what it says yes to.
fn each_within(folder: &Path, mut visit: impl FnMut(&Path) -> io::Result<bool>) -> io::Result<()> {
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if visit(&path)? {
                folders.push(path);
            }
        }
    }
    Ok(())
}

fn give(folder: &Path, top: &Rights, within: &Rights) -> io::Result<()> {
    let Some((thing, true)) = opened(folder, CHANGE)? else { return Err(leads_elsewhere()) };
    // Set last, so that a start that was cut short is made up for by the next one.
    if top.are_those_of(thing.as_raw_handle())? {
        return Ok(());
    }
    each_within(folder, |path| {
        let Some((thing, is_folder)) = opened(path, CHANGE)? else { return Ok(false) };
        within.set(thing.as_raw_handle())?;
        Ok(is_folder)
    })?;
    top.set(thing.as_raw_handle())
}

/// The program itself, the libraries beside it, and the fonts that the person has installed for themselves alone, which many in Korea have. They may
/// lie in the person's own folder, which the engine's token shuts out. So they are opened to the person's session, for reading, as the engine's
/// folders are. No other person at this computer gains anything by it. What other browsers keep behind a fence of their own may read them too: they
/// are not denied here, for that would be an entry that Coy has no business making in a folder of the person's.
///
/// It says nothing when that does not work, as in a folder of the administrators', where they are readable already. Whether they are is seen by
/// whether the engine starts and finds its fonts.
pub fn open_what_it_loads(person: &Person) {
    let Some(session) = entries::session(&person.session) else { return };
    if let Ok(program) = std::env::current_exe() {
        let beside = program.parent().and_then(|folder| fs::read_dir(folder).ok()).into_iter().flatten().flatten().map(|entry| entry.path());
        let libraries = beside.filter(|path| path.extension().is_some_and(|end| end.eq_ignore_ascii_case("dll")));
        // Each by itself and not the folder, in which who knows what may lie.
        for file in libraries.chain([program.clone()]) {
            let _ = let_session_run(&file, &session);
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let _ = let_session_read_all(&PathBuf::from(local).join(r"Microsoft\Windows\Fonts"), &session);
    }
}

fn let_session_run(file: &Path, session: &[u8]) -> io::Result<()> {
    let Some((thing, false)) = opened(file, CHANGE_LIST)? else { return Ok(()) };
    match missing(&thing, READ | FILE_GENERIC_EXECUTE, |_| 0, session)? {
        Some(list) => list.set(thing.as_raw_handle()),
        None => Ok(()),
    }
}

/// A folder and all that is in it. What comes into it later is given the entry by the system, as with every other one that a folder hands down.
fn let_session_read_all(folder: &Path, session: &[u8]) -> io::Result<()> {
    let Some((thing, true)) = opened(folder, CHANGE_LIST)? else { return Ok(()) };
    // It is set last, so where it is there already all of them have it. There may be thousands.
    let Some(top) = missing(&thing, READ, |_| TO_ALL_WITHIN, session)? else { return Ok(()) };
    let one = |path: &Path| -> io::Result<bool> {
        let Some((thing, is_folder)) = opened(path, CHANGE_LIST)? else { return Ok(false) };
        let passed_on = if is_folder { TO_ALL_WITHIN } else { 0 };
        // As the system would have written it, so that it is known again after the next sign-in.
        let passed_on = |list: &List| if list.marks_what_is_handed_down() { passed_on | HANDED_DOWN } else { passed_on };
        if let Some(list) = missing(&thing, READ, passed_on, session)? {
            list.set(thing.as_raw_handle())?;
        }
        Ok(is_folder)
    };
    // A font that cannot be opened to the engine is one that it does not have. The others are not to suffer for it.
    each_within(folder, |path| Ok(one(path).unwrap_or(false)))?;
    top.set(thing.as_raw_handle())
}

/// The list that the thing should have. None if the one that it has will do.
fn missing(thing: &fs::File, rights: u32, passed_on: impl FnOnce(&List) -> u8, session: &[u8]) -> io::Result<Option<List>> {
    let Some(mut list) = List::of(thing.as_raw_handle())? else { return Ok(None) };
    let longer = with_session(&list.bytes, rights, passed_on(&list), session);
    Ok(longer.map(|bytes| {
        list.bytes = bytes;
        list
    }))
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::super::names::written_of;
    use super::*;

    #[test]
    fn an_old_folder_and_its_files_gain_the_missing_denial_without_losing_rights() {
        use crate::Kind;
        let fonts = Fonts::new("old", "D:P(A;OICI;FA;;;WD)");
        let folder = fonts.0.join("fonts");
        let own = Grounds { kind: Kind::Agent, others: vec![folder.clone()], ..Grounds::default() };
        for _ in 0..2 {
            open(&own, &Person::of_this_process().unwrap()).unwrap();
            for file in [&folder, &folder.join(r"more\b.ttf"), &folder.join("shut.ttf")] {
                let text = written_of(opened(file, CHANGE_LIST).unwrap().unwrap().0.as_raw_handle()).unwrap();
                assert_eq!(text.matches(super::super::names::of_kind(Kind::Agent)).count(), 1);
                assert!(text.contains(";;;WD)"));
            }
        }
    }

    const NOW: &str = "S-1-5-5-0-777001";

    struct Fonts(PathBuf);

    impl Fonts {
        /// A folder of a person's with these rights, handed down to a font, to one in a folder and to one that is shut to what is handed down.
        fn new(name: &str, rights: &str) -> Self {
            let place = std::env::temp_dir().join(format!("coy-fence-fonts-{}-{name}", std::process::id()));
            let fonts = Self(place);
            fs::create_dir_all(fonts.0.join("fonts")).unwrap();
            fonts.set("fonts", rights);
            fs::create_dir(fonts.0.join(r"fonts\more")).unwrap();
            for font in [r"fonts\a.ttf", r"fonts\more\b.ttf", r"fonts\shut.ttf", "secret"] {
                fs::write(fonts.0.join(font), "a font").unwrap();
            }
            fonts.set(r"fonts\shut.ttf", "D:P(A;;FA;;;SY)(A;;FA;;;WD)");
            fonts
        }

        fn set(&self, name: &str, rights: &str) {
            let (thing, _) = opened(&self.0.join(name), CHANGE).unwrap().unwrap();
            Rights::parse(rights).unwrap().set(thing.as_raw_handle()).unwrap();
        }

        fn has(&self, name: &str) -> String {
            let (thing, _) = opened(&self.0.join(name), CHANGE_LIST).unwrap().unwrap();
            written_of(thing.as_raw_handle()).unwrap()
        }

        fn open(&self) {
            let_session_read_all(&self.0.join("fonts"), &entries::session(NOW).unwrap()).unwrap();
        }
    }

    impl Drop for Fonts {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn count(rights: &str, what: &str) -> usize {
        rights.matches(what).count()
    }

    #[test]
    fn a_folder_and_its_fonts_are_opened_to_this_session_and_shut_to_the_one_before() {
        // Of an earlier session of ours, and one that somebody else has given another right.
        let fonts = Fonts::new("sessions", "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;OW)(A;OICI;FR;;;S-1-5-5-0-5)(A;OICI;FA;;;S-1-5-5-0-6)");
        let was_shut = fonts.has(r"fonts\shut.ttf");
        assert_eq!(count(&fonts.has(r"fonts\more\b.ttf"), "S-1-5-5-0-5)"), 1, "the system hands it down");
        fonts.open();
        for name in ["fonts", r"fonts\a.ttf", r"fonts\more", r"fonts\more\b.ttf"] {
            let has = fonts.has(name);
            assert_eq!((count(&has, "S-1-5-5-0-5)"), count(&has, "S-1-5-5-0-6)"), count(&has, NOW)), (0, 1, 1), "{name}: {has}");
        }
        // Everybody may read that one anyway.
        assert_eq!(fonts.has(r"fonts\shut.ttf"), was_shut);
        assert!(fonts.has("fonts").starts_with("D:P"), "{}", fonts.has("fonts"));
        assert!(!fonts.has(r"fonts\a.ttf").starts_with("D:P"), "{}", fonts.has(r"fonts\a.ttf"));
        // One that is installed later is given the same by the system, in the same words.
        fs::write(fonts.0.join(r"fonts\later.ttf"), "a font").unwrap();
        assert_eq!(fonts.has(r"fonts\later.ttf"), fonts.has(r"fonts\a.ttf"));
    }

    #[test]
    fn what_marks_a_list_as_one_that_takes_part_in_handing_down_stays() {
        let fonts = Fonts::new("marks", "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;OW)");
        // The system's own tool sets the mark.
        let folder = fonts.0.join("fonts");
        assert!(Command::new("icacls").arg(&folder).args(["/inheritance:e", "/Q"]).status().unwrap().success());
        let before = fonts.has("fonts");
        assert!(before.starts_with("D:AI"), "{before}");
        fonts.open();
        let after = fonts.has("fonts");
        assert!(after.starts_with("D:AI") && after.contains(NOW), "{after}");
        // From here on the system marks what it hands down, and what was put in for the session before is known by that.
        fs::write(fonts.0.join(r"fonts\later.ttf"), "a font").unwrap();
        let_session_read_all(&fonts.0.join("fonts"), &entries::session("S-1-5-5-0-777002").unwrap()).unwrap();
        let later = fonts.has(r"fonts\later.ttf");
        assert_eq!((count(&later, NOW), count(&later, "(A;ID;FR;;;S-1-5-5-0-777002)")), (0, 1), "{later}");
    }

    #[test]
    fn nothing_is_written_a_second_time() {
        let fonts = Fonts::new("twice", "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;OW)");
        fonts.open();
        // Had it looked at the fonts again, this one would have its entry back.
        fonts.set(r"fonts\a.ttf", "D:P(A;;FA;;;SY)(A;;FA;;;OW)");
        fonts.open();
        assert_eq!(count(&fonts.has(r"fonts\a.ttf"), NOW), 0);
    }

    #[test]
    fn a_link_is_not_followed() {
        let fonts = Fonts::new("links", "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;OW)");
        let theirs = fonts.0.join("theirs");
        fs::create_dir(&theirs).unwrap();
        fs::write(theirs.join("letter"), "").unwrap();
        let before = (fonts.has("theirs"), fonts.has(r"theirs\letter"));
        let link = |at: &str| {
            let made = Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(fonts.0.join(at)).arg(&theirs).status().unwrap();
            assert!(made.success());
        };
        link(r"fonts\link");
        link("whole");
        let sibling = fonts.0.join("whole");
        let person = Person::of_this_process().unwrap();
        let other = Grounds { others: vec![sibling.clone()], ..Grounds::default() };
        open(&other, &person).unwrap();
        let owner = Grounds { write: vec![sibling], ..Grounds::default() };
        assert!(open(&owner, &person).is_err());
        fonts.open();
        let_session_read_all(&fonts.0.join("whole"), &entries::session(NOW).unwrap()).unwrap();
        assert_eq!((fonts.has("theirs"), fonts.has(r"theirs\letter")), before);
        assert_eq!(count(&fonts.has(r"fonts\a.ttf"), NOW), 1);
    }

    #[test]
    fn a_program_is_opened_to_be_run_and_by_itself() {
        let place = Fonts::new("program", "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;OW)");
        place.set("secret", "D:P(A;;FA;;;SY)(A;;FA;;;OW)(A;;FRFX;;;S-1-5-5-0-5)");
        let_session_run(&place.0.join("secret"), &entries::session(NOW).unwrap()).unwrap();
        let has = place.has("secret");
        assert_eq!((count(&has, NOW), count(&has, "S-1-5-5-0-5)"), count(&place.has("fonts"), NOW)), (1, 0, 0), "{has}");
    }
}
