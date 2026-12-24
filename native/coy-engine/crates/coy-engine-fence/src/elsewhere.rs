//! A system for which nobody has built a fence.
use std::path::{Path, PathBuf};

use crate::{Bait, Grounds, Try, Unfenced};

pub fn prepare() -> Result<(), Unfenced> {
    Err(Unfenced(format!("there is no fence for {}", std::env::consts::OS)))
}

pub fn enter(_: &Grounds, _: &Bait, _: &[u8]) -> Result<String, Unfenced> {
    prepare().map(|()| String::new())
}

pub fn is_within() -> bool {
    false
}

pub fn temp() -> PathBuf {
    std::env::temp_dir()
}

#[derive(Debug)]
pub struct Lure;

impl Lure {
    pub fn laid(_: &Path) -> std::io::Result<Self> {
        Ok(Self)
    }

    pub fn tries(&self, _: &Path) -> Vec<Try> {
        Vec::new()
    }
}
