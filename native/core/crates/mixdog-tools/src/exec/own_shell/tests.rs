use super::*;

const MANIFEST: &str = r#"{"id":"a-1","links":{"bash":["sh"],"winuxcmd":["[","cat","grep","sha256sum"]}}"#;

fn package() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let shipped = dir.path().join("native-tools/shell");
    let data = dir.path().join("my data");
    for folder in ["usr/bin", "usr/lib/File", "etc", "licenses/perl"] {
        fs::create_dir_all(&Unlaned, shipped.join(folder)).unwrap();
    }
    for name in PROGRAMS {
        fs::write(&Unlaned, shipped.join(format!("usr/bin/{name}.exe")), name).unwrap();
    }
    for (file, text) in [
        ("shell.json", MANIFEST),
        ("etc/fstab", "tmp"),
        ("licenses/awk.txt", "terms"),
        ("licenses/perl/Artistic", "terms"),
        ("usr/lib/strict.pm", "1;"),
        ("usr/lib/File/Find.pm", "1;"),
    ] {
        fs::write(&Unlaned, shipped.join(file), text).unwrap();
    }
    (dir, shipped, data)
}

fn identity(file: &Path) -> fs::Identity {
    fs::File::open(&Unlaned, file).unwrap().identity(&Unlaned).unwrap()
}

#[test]
fn links_belong_to_the_copy_and_a_second_core_reuses_it() {
    let (_dir, shipped, data) = package();
    let shell = own_shell(&shipped, &data).unwrap().unwrap();
    let target = data.join("shell/a-1");
    assert_eq!(shell.bin, target.join("usr/bin"));
    assert_eq!(shell.bash, shell.bin.join("bash.exe"));
    assert_ne!(identity(&shell.bash), identity(&shipped.join("usr/bin/bash.exe")));
    assert_eq!(identity(&shell.bash), identity(&shell.bin.join("sh.exe")));
    assert_eq!(identity(&shell.bin.join("winuxcmd.exe")), identity(&shell.bin.join("cat.exe")));
    assert_eq!(identity(&shell.bin.join("winuxcmd.exe")), identity(&shell.bin.join("[.exe")));
    assert_eq!(fs::read(&Unlaned, target.join("licenses/awk.txt")).unwrap(), b"terms");
    assert_eq!(fs::read(&Unlaned, target.join("etc/fstab")).unwrap(), b"tmp");
    for file in ["licenses/perl/Artistic", "usr/lib/strict.pm", "usr/lib/File/Find.pm"] {
        assert!(fs::is_file(&Unlaned, target.join(file)), "{file}");
    }
    assert!(!fs::exists(&Unlaned, shipped.join("usr/bin/sh.exe")).unwrap());
    assert_eq!(install(&shipped, &data, |_, _| panic!("already linked")).unwrap(), Some(shell));
}

#[test]
fn two_cores_publish_one_complete_shell() {
    let (_dir, shipped, data) = package();
    let start = std::sync::Barrier::new(2);
    let links = std::sync::atomic::AtomicUsize::new(0);
    let make = || {
        start.wait();
        install(&shipped, &data, |from, to| {
            links.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            fs::hard_link(&Unlaned, from, to)
        })
        .unwrap()
        .unwrap()
    };
    std::thread::scope(|scope| {
        let first = scope.spawn(make);
        let second = make();
        assert_eq!(first.join().unwrap(), second);
        assert_eq!(identity(&second.bash), identity(&second.bin.join("sh.exe")));
    });
    assert_eq!(links.into_inner(), 5);
}

#[test]
fn damage_to_the_manifest_or_any_program_is_repaired() {
    let (_dir, shipped, data) = package();
    let shell = own_shell(&shipped, &data).unwrap().unwrap();
    for name in PROGRAMS {
        let file = shell.bin.join(format!("{name}.exe"));
        fs::write(&Unlaned, &file, "").unwrap();
        assert_eq!(own_shell(&shipped, &data).unwrap().unwrap(), shell);
        assert_eq!(fs::read_to_string(&Unlaned, file).unwrap(), name);
    }
    let manifest = data.join("shell/a-1/shell.json");
    fs::write(&Unlaned, &manifest, "{}").unwrap();
    own_shell(&shipped, &data).unwrap().unwrap();
    assert_eq!(fs::read_to_string(&Unlaned, manifest).unwrap(), MANIFEST);
}

#[test]
fn another_id_and_a_crash_leftover_get_a_day() {
    let (_dir, shipped, data) = package();
    let root = data.join("shell");
    own_shell(&shipped, &data).unwrap().unwrap();
    let crash = root.join(".making-abandoned");
    fs::create_dir(&Unlaned, &crash).unwrap();
    fs::write(&Unlaned, shipped.join("shell.json"), MANIFEST.replace("a-1", "a_2")).unwrap();
    let new = own_shell(&shipped, &data).unwrap().unwrap();
    assert!(directory(&crash) && directory(&root.join("a-1")));
    prune(&root, &root.join("a_2"), SystemTime::now() + DAY * 2);
    assert!(!directory(&crash) && !directory(&root.join("a-1")));
    assert!(fs::is_file(&Unlaned, new.bash));
}

#[test]
fn no_name_in_the_manifest_can_leave_the_folder() {
    let (_dir, shipped, data) = package();
    for name in ["a-1", "bash", "cat"] {
        for bad in ["", "..", "../../../outside", "C:/outside", r"..\\outside", "CAPS", "a.b"] {
            fs::write(&Unlaned, shipped.join("shell.json"), MANIFEST.replace(name, bad)).unwrap();
            assert_eq!(own_shell(&shipped, &data).unwrap_err().kind(), io::ErrorKind::InvalidData);
            assert!(!directory(&data));
        }
    }
}

#[test]
fn no_hard_links_means_no_partial_shell() {
    let (_dir, shipped, data) = package();
    let error = install(&shipped, &data, |_, _| Err(io::ErrorKind::Unsupported.into())).unwrap_err();
    assert!(error.to_string().contains("hard links"));
    assert!(!fs::read_dir(&Unlaned, data.join("shell")).unwrap().any(|e| directory(&e.unwrap().path())));
    assert!(own_shell(&shipped, &data).unwrap().is_some());
}

#[test]
fn a_cached_answer_survives_a_missing_package_but_not_a_removed_copy() {
    let (_dir, shipped, data) = package();
    let layout = ShellLayout::new(shipped.clone(), data.clone());
    let shell = layout.get().unwrap().unwrap();
    fs::remove_file(&Unlaned, shipped.join("shell.json")).unwrap();
    assert_eq!(layout.get().unwrap().unwrap(), shell);
    fs::remove_dir_all(&Unlaned, data.join("shell")).unwrap();
    assert_eq!(layout.get().unwrap(), None);
    fs::write(&Unlaned, shipped.join("shell.json"), MANIFEST).unwrap();
    assert_eq!(layout.get().unwrap().unwrap(), shell);
    assert!(fs::is_file(&Unlaned, shell.bash));
}

#[cfg(unix)]
#[test]
fn a_read_only_package_needs_no_changes() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, shipped, data) = package();
    let bin = shipped.join("usr/bin");
    let bash = bin.join("bash.exe");
    for path in [&shipped, &bin, &bash] {
        fs::set_permissions(&Unlaned, path, std::fs::Permissions::from_mode(0o555)).unwrap();
    }
    let shell = own_shell(&shipped, &data).unwrap().unwrap();
    assert_ne!(identity(&bash), identity(&shell.bin.join("sh.exe")));
    assert_eq!(fs::read_dir(&Unlaned, &bin).unwrap().count(), PROGRAMS.len());
    for path in [&shipped, &bin] {
        fs::set_permissions(&Unlaned, path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_link_cannot_redirect_cleanup() {
    let (_dir, shipped, data) = package();
    fs::create_dir_all(&Unlaned, &data).unwrap();
    let root = data.join("shell");
    fs::symlink_dir(&Unlaned, &shipped, &root).unwrap();
    assert!(own_shell(&shipped, &data).is_err());
    fs::remove_file(&Unlaned, &root).unwrap();
    fs::create_dir(&Unlaned, &root).unwrap();
    fs::symlink_dir(&Unlaned, &shipped, root.join("a-1")).unwrap();
    assert!(own_shell(&shipped, &data).is_err());
    prune(&root, &root.join("other"), SystemTime::now() + DAY * 2);
    assert_eq!(fs::read_to_string(&Unlaned, shipped.join("shell.json")).unwrap(), MANIFEST);
}

#[test]
fn the_next_core_repairs_a_missing_grep() {
    let (_dir, shipped, data) = package();
    let start = || ShellLayout::new(shipped.clone(), data.clone()).get().unwrap().unwrap();
    let shell = start();
    let grep = shell.bin.join("grep.exe");
    fs::remove_file(&Unlaned, &grep).unwrap();
    assert_eq!(start(), shell);
    assert_eq!(fs::read(&Unlaned, &grep).unwrap(), b"winuxcmd");
    fs::remove_file(&Unlaned, &grep).unwrap();
    fs::write(&Unlaned, &grep, "short").unwrap();
    assert_eq!(start(), shell);
    assert_eq!(fs::read(&Unlaned, grep).unwrap(), b"winuxcmd");
}

#[test]
fn a_failed_layout_retries_after_five_minutes() {
    let (_dir, shipped, data) = package();
    let layout = ShellLayout::new(shipped.clone(), data.clone());
    let program = shipped.join("usr/bin/awk.exe");
    fs::remove_file(&Unlaned, &program).unwrap();
    let start = Instant::now();
    let at = |seconds| layout.get_with_clock(|| start + Duration::from_secs(seconds));
    let first = at(0).unwrap_err();
    fs::write(&Unlaned, program, "awk").unwrap();
    let cached = at(299).unwrap_err();
    assert_eq!(cached.kind(), first.kind());
    assert_eq!(cached.to_string(), first.to_string());
    assert!(at(300).unwrap().is_some());
}
