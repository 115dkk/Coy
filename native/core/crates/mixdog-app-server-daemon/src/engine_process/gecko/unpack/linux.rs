//! Only the files themselves and their ordinary permissions come from the tarball. Never extract through one of its links.

use mixdog_fsio as fs;
use std::collections::BTreeMap;
use std::io::{self, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

use lzma_rust2::XzReader;
use tar::{Archive, EntryType};

const ROOT: &str = "firefox";
const MAX_BYTES: u64 = 400 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;
// Enough for xz's largest preset (64 MiB dictionary) and decoder overhead.
const DECODER_KIB: u32 = 96 * 1024;

pub(super) fn unpack(lane: &impl fs::WriteProof, archive: &Path, stage: &Path) -> io::Result<PathBuf> {
    let file = BufReader::new(fs::File::open(lane, archive)?);
    unpack_tar(lane, XzReader::new_mem_limit(file, true, DECODER_KIB), stage)
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn member(path: &Path) -> io::Result<()> {
    if path.as_os_str().len() > 4096 || path.components().count() > 32 {
        return Err(invalid("an engine path is too long"));
    }
    if !path.starts_with(ROOT) || !path.components().all(|part| matches!(part, Component::Normal(_))) {
        return Err(invalid("a path leaves the engine folder"));
    }
    Ok(())
}

// A symbolic link starts in its own parent. It may go up from there, but not after descending into what could itself be a link.
fn check_symlink(mut parent: &Path, target: &Path) -> io::Result<()> {
    let mut down = false;
    for part in target.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(_) => down = true,
            Component::ParentDir if !down && parent != Path::new(ROOT) => {
                parent = parent.parent().ok_or_else(|| invalid("a link leaves the engine folder"))?;
            }
            _ => return Err(invalid("a link leaves the engine folder")),
        }
    }
    Ok(())
}

fn unpack_tar(lane: &impl fs::WriteProof, input: impl Read, stage: &Path) -> io::Result<PathBuf> {
    // Count headers, padding and any extensions as well as file contents. The extra byte distinguishes the limit from EOF.
    let mut archive = Archive::new(input.take(MAX_BYTES + 1));
    let mut mkdir = fs::DirBuilder::new();
    mkdir.recursive(true).mode(0o755);
    let mut folders = BTreeMap::new();
    let mut hard_links = Vec::new();
    let mut symlinks = Vec::new();
    for (index, entry) in archive.entries()?.enumerate() {
        if index >= MAX_ENTRIES {
            return Err(invalid("too many entries in the engine archive"));
        }
        let mut entry = entry?;
        let name = entry.path()?.into_owned();
        member(&name)?;
        let kind = entry.header().entry_type();
        if name == Path::new(ROOT) && !kind.is_dir() {
            return Err(invalid("the engine root is not a folder"));
        }
        if entry.size() > MAX_BYTES || (!kind.is_file() && entry.size() != 0) {
            return Err(invalid("invalid engine archive entry size"));
        }
        let path = stage.join(&name);
        let parent = name.parent().ok_or_else(|| invalid("missing parent folder"))?;
        // Create even the links' parents now. A later link at any such path will fail rather than replace the directory.
        mkdir.create(lane, stage.join(parent))?;
        match kind {
            EntryType::Directory => {
                mkdir.create(lane, &path)?;
                folders.insert(path, entry.header().mode()? & 0o755);
            }
            EntryType::Regular => {
                let mut out = fs::File::create_new(lane, path)?;
                if io::copy(&mut entry, &mut out)? != entry.size() {
                    return Err(invalid("incomplete engine file"));
                }
                out.set_permissions(lane, std::fs::Permissions::from_mode(entry.header().mode()? & 0o755))?;
            }
            EntryType::Link | EntryType::Symlink => {
                let target = entry.link_name()?.ok_or_else(|| invalid("missing link target"))?.into_owned();
                if kind.is_hard_link() {
                    member(&target)?;
                    hard_links.push((stage.join(target), path));
                } else {
                    check_symlink(parent, &target)?;
                    symlinks.push((target, path));
                }
            }
            _ => return Err(invalid("unexpected file type in the engine archive")),
        }
    }
    // Tar stops at the first zero block. Read to the XZ checksum and footer, still under the same limit.
    let mut rest = archive.into_inner();
    io::copy(&mut rest, &mut io::sink())?;
    if rest.limit() == 0 {
        return Err(invalid("the engine archive expands too far"));
    }
    for (target, path) in hard_links {
        fs::hard_link(lane, target, path)?;
    }
    for (target, path) in symlinks {
        fs::symlink_file(lane, target, path)?;
    }
    // A read-only parent must not get in the way of filling it or setting its children's modes.
    for (path, mode) in folders.into_iter().rev() {
        fs::set_permissions(lane, path, std::fs::Permissions::from_mode(mode))?;
    }
    let root = stage.join(ROOT);
    if !fs::is_file(lane, root.join("firefox")) {
        return Err(invalid("the archive has no engine program"));
    }
    Ok(root)
}

#[cfg(test)]
mod tests;
