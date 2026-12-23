use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use coy_phone_core::reach::{Hosts, Pairing, PhoneDescription, SoftwareKey};
use coy_phone_core::{Connection, Updates};
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn open(folder: &Path) -> Result<Hosts> {
    let (hosts, problems) = Hosts::open(folder)?;
    for problem in problems {
        eprintln!("{}; kept as {}", problem.why, problem.saved_as.display());
    }
    Ok(hosts)
}

fn key(folder: &Path, create: bool) -> Result<Arc<SoftwareKey>> {
    let path = folder.join("phone.pk8");
    match fs::read(&path) {
        Ok(bytes) => return Ok(Arc::new(SoftwareKey::from_pkcs8(&bytes)?)),
        Err(error) if create && error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let new = SoftwareKey::generate()?;
    let mut file = NamedTempFile::new_in(folder)?;
    file.write_all(new.to_pkcs8())?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(path) {
        Ok(_) => Ok(Arc::new(new)),
        // Two commands may be the first to use this store. Both must present the same key.
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => key(folder, false),
        Err(error) => Err(error.error.into()),
    }
}

pub fn list(folder: &Path) -> Result<()> {
    for host in open(folder)?.list()? {
        println!("{}\t{}", host.id, host.display_name());
    }
    Ok(())
}

pub async fn pair(folder: &Path, invitation: &str, name: &str) -> Result<()> {
    let hosts = open(folder)?;
    let description = PhoneDescription::new(name, "Soft phone").ok_or("empty name")?;
    let pairing = Pairing::begin(invitation, key(folder, hosts.list()?.is_empty())?, description)?;
    println!("{}", pairing.compare().await?.as_str());
    io::stdout().flush()?;
    let host = pairing.finish().await?;
    let name = host.display_name().to_owned();
    hosts.add(host)?;
    println!("{name}");
    Ok(())
}

pub fn connect(folder: &Path, id: &str, device: String) -> Result<(Connection, Updates)> {
    Ok(Connection::to_host(id, open(folder)?, key(folder, false)?, device, String::new())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coy_phone_core::reach::Signer;

    #[test]
    fn a_second_command_presents_the_same_key_and_never_replaces_a_damaged_one() {
        let folder = tempfile::tempdir().unwrap();
        let first = key(folder.path(), true).unwrap();
        assert_eq!(first.public_key(), key(folder.path(), false).unwrap().public_key());
        fs::write(folder.path().join("phone.pk8"), b"torn").unwrap();
        assert!(key(folder.path(), true).is_err());
    }
}
