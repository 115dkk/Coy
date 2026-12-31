use super::AssetError;
use crate::tidy::process::{Processes, RunOptions};
use std::fs;
use std::io;
use std::path::{Component, Path};
use tokio_util::sync::CancellationToken;

fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

// Some tar implementations replace escaping links with plain files and report success.
pub(super) async fn inspect(processes: &Processes, archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<(), AssetError> {
    let env = std::collections::HashMap::from([("LC_ALL".into(), "C".into())]);
    let mut options = RunOptions::new(dest);
    options.cancel = Some(cancel);
    options.env = Some(&env);
    options.inherit_env = true;
    let listing = processes.run("tar", &["-tvzf".into(), archive.to_string_lossy().into_owned()], options).await;
    if cancel.is_cancelled() {
        return Err(AssetError::Aborted);
    }
    if listing.code != 0 || listing.truncated || listing.stdout.is_empty() {
        return Err(AssetError::Other("Could not list the runtime archive".into()));
    }
    for line in listing.stdout.lines() {
        match line.chars().next() {
            Some('-' | 'd') => (),
            Some('l') if line.split_once(" -> ").is_some_and(|(_, target)| relative(Path::new(target))) => (),
            _ => return Err(AssetError::Other("Unsafe runtime library link or archive entry".into())),
        }
    }
    Ok(())
}

// System tar preserves library links and executable modes. Check links before
// smoke testing: an absolute link would also break when staging is renamed.
#[allow(clippy::disallowed_methods, reason = "runs on the durability lane")]
pub(super) fn validate(root: &Path) -> io::Result<()> {
    for entry in walkdir::WalkDir::new(root) {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type().is_symlink() {
            let target = fs::read_link(path)?;
            if !relative(&target) || !path.is_file() {
                return Err(io::Error::other(format!("Unsafe runtime library link: {}", path.display())));
            }
        } else if !entry.file_type().is_file() && !entry.file_type().is_dir() {
            return Err(io::Error::other("Unexpected runtime archive entry"));
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::local_provider::assets::extract_archive;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[tokio::test]
    async fn tar_keeps_executable_and_library_links_but_refuses_escape() {
        let processes = Processes::for_tests();
        for escape in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let source = tmp.path().join("source");
            let dest = tmp.path().join("dest");
            let archive = tmp.path().join("llama-b1-bin-ubuntu-vulkan-x64.tar.gz");
            fs::create_dir(&source).unwrap();
            fs::create_dir(&dest).unwrap();
            let dir = source.join("llama-b1");
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("llama-server"), b"server").unwrap();
            fs::set_permissions(dir.join("llama-server"), fs::Permissions::from_mode(0o755)).unwrap();
            fs::write(dir.join("libggml.so.1.2.0"), b"library").unwrap();
            symlink("libggml.so.1", dir.join("libggml.so")).unwrap();
            symlink(if escape { "../../outside" } else { "libggml.so.1.2.0" }, dir.join("libggml.so.1")).unwrap();
            fs::write(tmp.path().join("outside"), b"outside").unwrap();
            let options = RunOptions::new(&source);
            let output = processes.run("tar", &["-czf".into(), archive.to_string_lossy().into_owned(), "llama-b1".into()], options).await;
            assert_eq!(output.code, 0, "{output:?}");
            let result = extract_archive(&processes, &archive, &dest, &CancellationToken::new()).await;
            if escape {
                assert!(result.unwrap_err().to_string().contains("Unsafe runtime library link"));
            } else {
                result.unwrap();
                let unpacked = dest.join("llama-b1");
                assert_ne!(fs::metadata(unpacked.join("llama-server")).unwrap().permissions().mode() & 0o111, 0);
                assert!(unpacked.join("libggml.so").is_symlink() && unpacked.join("libggml.so.1").is_symlink());
                assert_eq!(fs::read(unpacked.join("libggml.so")).unwrap(), b"library");
            }
        }
    }
}
