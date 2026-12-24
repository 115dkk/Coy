use super::archives::gz;
use super::*;
use crate::Archive;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};

/// Has an archive that was proven, whatever is in it, and puts it in. It gets the version's desktop beside what it is about.
fn put_in(trial: &Trial, sigstore: &Sigstore, system: System, archive: &[u8]) -> Result<(), Error> {
    let work = |released: &Released| {
        let mut work = Work::begin(&trial.0).unwrap();
        (work.checker, work.room) = (Checker::with(&sigstore.roots()), ENOUGH);
        work.put_in(compared(trial, sigstore, released, system).0, &Stop::new(), &mut |_| ())
    };
    work(&Released::of(sigstore, "0.2.0", system, archive.to_vec()))
}

/// The archive after its comparison, and the path of its file.
fn compared(trial: &Trial, sigstore: &Sigstore, released: &Released, system: System) -> (Archive, std::path::PathBuf) {
    let path = trial.0.root().join("archive");
    std::fs::write(&path, &released.archive).unwrap();
    let proven = Checker::with(&sigstore.roots()).check_for(&released.proof, &released.release.version, system).unwrap();
    (Archive::compare(proven, File::open(&path).unwrap(), &Stop::new(), &mut |_| ()).unwrap(), path)
}

fn with(system: System, entries: &[Entry]) -> Vec<Entry> {
    let desktop = program(&format!("{}/{PROGRAM}", system.folder(&v("0.2.0"))), b"desktop");
    [&[desktop], entries].concat()
}

/// `name` below the folder that everything lies in.
fn below(system: System, name: &str) -> String {
    format!("{}/{name}", system.folder(&v("0.2.0")))
}

#[test]
fn both_kinds_of_archives_are_unpacked() {
    let sigstore = Sigstore::new();
    for system in [LINUX, WINDOWS] {
        for unix in [false, true] {
            let long = below(system, &format!("core/{}/{}.txt", "a".repeat(60), "b".repeat(40)));
            let korean = below(system, "core/한글 이름.txt");
            let entries = [folder(&below(system, "empty")), file(&long, b"long"), file(&korean, b"korean"), file(&below(system, "none"), b"")];
            let entries = [contents("0.2.0", system), entries.to_vec()].concat();
            let trial = Trial::new();
            put_in(&trial, &sigstore, system, &if system == WINDOWS { zip(&entries, unix) } else { tar_gz(&entries) }).unwrap();
            assert_eq!(trial.current(), Some(v("0.2.0")));
            let lies = trial.0.version(&v("0.2.0"));
            assert_eq!(std::fs::read(lies.join("core/coyd")).unwrap(), noise(700_000));
            assert_eq!(std::fs::read(trial.0.versions().join(long.replace(&system.folder(&v("0.2.0")), "0.2.0"))).unwrap(), b"long");
            assert_eq!(std::fs::read(lies.join("core/한글 이름.txt")).unwrap(), b"korean");
            assert_eq!(std::fs::read(lies.join("none")).unwrap(), b"");
            assert!(lies.join("empty").is_dir());
            #[cfg(unix)]
            if system == LINUX || unix {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = |name: &str| std::fs::metadata(lies.join(name)).unwrap().permissions().mode() & 0o7777;
                assert_eq!([mode("core/coyd") & 0o100, mode("none") & 0o111, mode("core/coyd") & 0o7000], [0o100, 0, 0]);
            }
        }
    }
}

/// PowerShell up to 5 writes names with the other slash.
#[test]
fn a_zip_may_have_the_slashes_of_windows() {
    let sigstore = Sigstore::new();
    let entries: Vec<_> =
        contents("0.2.0", WINDOWS).into_iter().map(|entry| Entry { name: String::from_utf8(entry.name).unwrap().replace('/', "\\").into(), ..entry }).collect();
    let trial = Trial::new();
    put_in(&trial, &sigstore, WINDOWS, &zip(&entries, false)).unwrap();
    assert_eq!(std::fs::read(trial.0.version(&v("0.2.0")).join("core").join("coyd")).unwrap(), noise(700_000));
}

/// The entries of a hostile archive are refused, and with them all of it. Nothing is outside of its folder, and nothing is left in it.
#[track_caller]
fn assert_refused(sigstore: &Sigstore, system: System, archive: &[u8], what: &str) {
    let trial = Trial::with(&["0.1.0"]);
    let before = names(trial.0.root());
    assert_eq!(put_in(&trial, sigstore, system, archive), Err(Error::Unfit), "{what} ({})", system.ending);
    std::fs::remove_file(trial.0.root().join("archive")).unwrap();
    let after: Vec<_> = names(trial.0.root()).into_iter().filter(|name| name != "work.lock").collect();
    assert_eq!((trial.versions(), trial.current(), after), (vec!["0.1.0".into()], Some(v("0.1.0")), before), "{what} ({})", system.ending);
}

#[test]
fn no_name_leads_out_of_the_folder_or_means_something_else() {
    let sigstore = Sigstore::new();
    for system in [LINUX, WINDOWS] {
        let pack = |entries: &[Entry]| pack(system, &with(system, entries));
        for inner in [
            "../evil",
            "../../evil",
            "core/../../../evil",
            "..",
            ".",
            "./x",
            "core/./x",
            "core//x",
            "/x",
            "",
            "..\\evil",
            "core\\..\\..\\evil",
            "C:evil",
            "C:\\evil",
            "x:stream",
            "coyd::$DATA",
            "nul",
            "NUL.txt",
            "core/con",
            "Aux ",
            "com1",
            "COM¹.log",
            "lpt9.tar.gz",
            "CONIN$",
            "prn .txt",
            "x.",
            "x ",
            "x./y",
            "core /y",
            "...",
            "a<b",
            "a>b",
            "a|b",
            "a?b",
            "a*b",
            "a\"b",
            "a\u{0}b",
            "a\nb",
            "a\u{7f}b",
            "a\u{85}b",
        ] {
            // A tar ends a name at a zero, so there it is another name, and a good one. In a zip nothing after the last slash is the folder itself.
            if system == LINUX && inner.contains('\0') || system == WINDOWS && inner.is_empty() {
                continue;
            }
            assert_refused(&sigstore, system, &pack(&[file(&below(system, inner), b"evil")]), &format!("{inner:?}"));
        }
        for whole in ["evil", "/etc/evil", "\\\\host\\share\\evil", "C:/evil", "coy-0.2.0", "coy-0.1.0-linux-x64/x", "../coy-0.2.0-linux-x64/x"] {
            assert_refused(&sigstore, system, &pack(&[file(whole, b"evil")]), whole);
            assert_refused(&sigstore, system, &pack(&[folder(whole)]), whole);
        }
        assert_refused(&sigstore, system, &pack(&[file(&format!("{}evil/x", system.folder(&v("0.2.0"))), b"evil")]), "a folder with a similar name");
        assert_refused(&sigstore, system, &pack(&[Entry { name: [below(system, "x").as_bytes(), &[0xff, 0xfe]].concat(), ..file("", b"") }]), "no UTF-8");
        assert_refused(&sigstore, system, &pack(&[file(&below(system, &"d/".repeat(17)), b"")]), "a file that is called like a folder");
        assert_refused(&sigstore, system, &pack(&[file(&below(system, &format!("{}x", "d/".repeat(17))), b"")]), "too deep");
        assert_refused(&sigstore, system, &pack(&[file(&below(system, &"n".repeat(200)), b"")]), "too long");
    }
}

#[test]
fn no_two_names_are_one_on_windows() {
    let sigstore = Sigstore::new();
    for system in [LINUX, WINDOWS] {
        for (one, other) in
            [("x", "x"), ("x", "X"), ("core/Äx", "core/äX"), ("core/x", "CORE/y"), ("x/y", "x"), ("x", "x/y"), ("STRASSE", "straße"), ("ΑΣ", "ας")]
        {
            let archive = pack(system, &with(system, &[file(&below(system, one), b"one"), file(&below(system, other), b"other")]));
            assert_refused(&sigstore, system, &archive, &format!("{one:?} and {other:?}"));
        }
        let archive = pack(system, &with(system, &[folder(&below(system, "Core")), file(&below(system, "core/x"), b"")]));
        assert_refused(&sigstore, system, &archive, "a folder with two spellings");
    }
}

#[test]
fn there_are_only_files_and_folders() {
    let sigstore = Sigstore::new();
    // Links of both kinds, devices, a pipe, a file with holes, one that goes on in another archive, and what pax and Solaris say about files.
    for kind in *b"1234678ADKLMNSVXgx\xff" {
        let entry = Entry { kind, ..file(&below(LINUX, "x"), b"/etc/passwd") };
        assert_refused(&sigstore, LINUX, &tar_gz(&with(LINUX, &[entry])), &format!("{:?}", char::from(kind)));
    }
    let long = |length: usize| Entry { kind: b'L', ..file("././@LongLink", &vec![b'n'; length]) };
    assert_refused(&sigstore, LINUX, &tar_gz(&with(LINUX, &[long(9000), file("x", b"")])), "a name that fills the memory");
    assert_refused(&sigstore, LINUX, &tar_gz(&with(LINUX, &[long(10), long(10), file("x", b"")])), "two names for one file");
    assert_refused(&sigstore, LINUX, &tar_gz(&with(LINUX, &[long(10)])), "a name without a file");
    for kind in *b"236" {
        let entry = Entry { kind, ..file(&below(WINDOWS, "x"), b"/etc/passwd") };
        assert_refused(&sigstore, WINDOWS, &zip(&with(WINDOWS, &[entry]), true), &format!("{:?}", char::from(kind)));
    }
    let folder_that_is_a_file = Entry { kind: b'0', ..folder(&below(WINDOWS, "x/")) };
    assert_refused(&sigstore, WINDOWS, &zip(&with(WINDOWS, &[folder_that_is_a_file]), true), "a file with the name of a folder");
}

#[test]
fn an_archive_that_lies_or_is_cut_is_refused() {
    let sigstore = Sigstore::new();
    for system in [LINUX, WINDOWS] {
        let claims = |claims| pack(system, &with(system, &[Entry { claims: Some(claims), ..file(&below(system, "x"), &noise(2000)) }]));
        // A tar has whole blocks of 512 bytes, so there a few bytes more or less are no lie.
        for size in [0, 1, 1000, 5000, 0xffff_fffe].into_iter().chain((system == WINDOWS).then_some([1999, 2001]).into_iter().flatten()) {
            assert_refused(&sigstore, system, &claims(size), &format!("2000 bytes that say they are {size}"));
        }
        let whole = pack(system, &with(system, &[file(&below(system, "x"), &noise(2000))]));
        for length in [0, 1, 3, 10, 200, whole.len() / 2, whole.len() - 9, whole.len() - 1] {
            assert_refused(&sigstore, system, &whole[..length], &format!("{length} bytes of it"));
        }
        assert_refused(&sigstore, system, &noise(5000), "noise");
        let many: Vec<_> = (0..10_050).map(|number| file(&below(system, &format!("{number}")), b"")).collect();
        assert_refused(&sigstore, system, &pack(system, &with(system, &many)), "too many files");
        let without = [file(&below(system, "x"), b"")];
        assert_refused(&sigstore, system, &pack(system, &without), "no desktop");
        assert_refused(&sigstore, system, &pack(system, &[]), "nothing");
    }
    let whole = with(LINUX, &[]);
    assert_refused(&sigstore, LINUX, &[tar_gz(&whole), tar_gz(&whole)].concat()[..], "one after the other");
    assert_refused(&sigstore, LINUX, &gz(&[&ungz(&tar_gz(&whole))[..], b"more"].concat()), "something after its end");
    assert_refused(&sigstore, LINUX, &gz(&[&ungz(&tar_gz(&whole))[..], &vec![0; 2 << 20]].concat()), "no end of zeros");
    // A few bytes that become many. A tar says so in its last four bytes, and may lie there.
    let mut bomb = tar_gz(&with(LINUX, &[Entry { claims: Some(9 << 30), ..file(&below(LINUX, "x"), b"") }]));
    assert_refused(&sigstore, LINUX, &bomb, "nine gigabytes");
    let end = bomb.len() - 4;
    bomb[end..].fill(0xff);
    assert_refused(&sigstore, LINUX, &bomb, "nine gigabytes, and a wrong end");
}

fn ungz(gz: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(gz).read_to_end(&mut bytes).unwrap();
    bytes
}

/// Somebody writes into the file after it was compared with its proof.
#[test]
fn what_is_unpacked_is_what_was_compared() {
    let sigstore = Sigstore::new();
    for system in [LINUX, WINDOWS] {
        let trial = Trial::with(&["0.1.0"]);
        let released = Released::of(&sigstore, "0.2.0", system, pack(system, &contents("0.2.0", system)));
        let (archive, path) = compared(&trial, &sigstore, &released, system);
        let mut other = File::options().read(true).write(true).open(&path).unwrap();
        let mut byte = [0];
        other.seek(SeekFrom::Start(400_000)).unwrap();
        other.read_exact(&mut byte).unwrap();
        other.seek(SeekFrom::Start(400_000)).unwrap();
        other.write_all(&[byte[0] ^ 1]).unwrap();
        let mut work = Work::begin(&trial.0).unwrap();
        work.room = ENOUGH;
        assert_eq!(work.put_in(archive, &Stop::new(), &mut |_| ()), Err(Error::Damaged), "{}", system.ending);
        assert_eq!((trial.current(), trial.versions()), (Some(v("0.1.0")), vec!["0.1.0".into()]));
    }
}

#[test]
fn an_archive_that_is_not_the_proven_one_is_not_even_opened() {
    let (trial, sigstore) = (Trial::new(), Sigstore::new());
    let released = Released::new(&sigstore, "0.2.0");
    let path = trial.0.root().join("archive");
    std::fs::write(&path, &released.archive[..released.archive.len() - 1]).unwrap();
    let proven = Checker::with(&sigstore.roots()).check_for(&released.proof, &v("0.2.0"), HERE).unwrap();
    let compared = Archive::compare(proven, File::open(&path).unwrap(), &Stop::new(), &mut |_| ());
    assert_eq!(compared.map(drop), Err(Error::Damaged));
}

/// Coy is installed again, as the starter recommends when it cannot start it. A virus scanner does not let go of the new folder.
#[test]
fn the_only_version_stays_when_the_new_one_gets_no_name() {
    let sigstore = Sigstore::new();
    let released = Released::new(&sigstore, "0.2.0");
    fn is_new(path: &std::path::Path) -> bool {
        path.file_name().unwrap().to_str().unwrap().starts_with(".new-")
    }
    fn refused() -> std::io::Result<()> {
        Err(std::io::ErrorKind::PermissionDenied.into())
    }
    let ways: [crate::work::Rename; 2] = [
        |from, to, wait| if is_new(from) { refused() } else { coy_home::rename(from, to, wait) },
        |from, to, wait| if is_new(from) && !is_new(to) { refused() } else { coy_home::rename(from, to, wait) },
    ];
    for way in ways {
        let trial = Trial::with(&["0.2.0"]);
        let mut work = Work::begin(&trial.0).unwrap();
        (work.checker, work.room, work.rename) = (Checker::with(&sigstore.roots()), ENOUGH, way);
        let put_in = |work: &Work| work.put_in(compared(&trial, &sigstore, &released, HERE).0, &Stop::new(), &mut |_| ());
        assert!(matches!(put_in(&work), Err(Error::NotWritable { .. })));
        assert!(trial.0.has(&v("0.2.0")), "{:?}", trial.versions());
        work.tidy().unwrap();
        assert_eq!((trial.versions(), trial.0.has(&v("0.2.0"))), (vec!["0.2.0".into()], true));
        work.rename = coy_home::rename;
        put_in(&work).unwrap();
        assert_eq!(trial.0.state().unwrap().failed(), [], "nothing was wrong with it");
        assert_eq!(std::fs::read(trial.0.version(&v("0.2.0")).join("core/coyd")).unwrap(), noise(700_000));
    }
}

#[test]
fn it_unpacks_only_with_room() {
    let (trial, sigstore) = (Trial::with(&["0.1.0"]), Sigstore::new());
    for system in [LINUX, WINDOWS] {
        let released = Released::of(&sigstore, "0.2.0", system, pack(system, &contents("0.2.0", system)));
        let mut work = Work::begin(&trial.0).unwrap();
        work.room = Room { kept: 1 << 60, ..Room::default() };
        let put_in = work.put_in(compared(&trial, &sigstore, &released, system).0, &Stop::new(), &mut |_| ());
        assert!(matches!(put_in, Err(Error::NoRoom { missing, .. }) if missing > 1 << 59), "{put_in:?}");
        assert_eq!(trial.versions(), ["0.1.0"]);
    }
}

/// The archives that people got, both of them on whatever system this runs: `COY_TEST_ARCHIVES` is a folder with them.
#[test]
#[ignore = "it takes the 415 MB of v0.1.0-pre.23"]
fn the_real_archives_are_unpacked() {
    let archives = std::path::PathBuf::from(std::env::var_os("COY_TEST_ARCHIVES").unwrap());
    let version = v("0.1.0-pre.23");
    for (system, program, entries) in [(LINUX, "coy-desktop", 39), (WINDOWS, "coy-desktop.exe", 34)] {
        let proof = include_bytes!("../../fixtures/coy-0.1.0-pre.23.sigstore.json");
        let proven = Checker::new().check_for(proof, &version, system).unwrap();
        let begun = std::time::Instant::now();
        let archive = Archive::compare(proven, File::open(archives.join(system.archive(&version))).unwrap(), &Stop::new(), &mut |_| ()).unwrap();
        let compared = begun.elapsed();
        let trial = Trial::new();
        let to = trial.0.root().join("unpacked");
        std::fs::create_dir(&to).unwrap();
        crate::unpack::unpack(archive, &to, ENOUGH, &Stop::new(), &mut |_, _| ()).unwrap();
        println!("{}: compared in {compared:?}, unpacked in {:?}", system.key, begun.elapsed() - compared);
        assert!(to.join(program).is_file() && to.join("core/assets/templates").is_dir());
        assert_eq!(count(&to), entries);
    }
}

/// The files and the folders.
fn count(folder: &std::path::Path) -> usize {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    entries.map(|path| if path.is_dir() { 1 + count(&path) } else { 1 }).sum()
}
