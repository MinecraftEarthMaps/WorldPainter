// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractWorldExporter.selectBackupDir and JavaWorldExporter directory handling.
use crate::anvil::Result;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Where to move an existing world when the caller opts into replacement.
pub enum Backup {
    Automatic,
    /// Exact destination for the previous world. Its parent must exist.
    To(PathBuf),
}

impl Backup {
    pub fn destination(&self, world: &Path) -> Result<PathBuf> {
        match self {
            Self::To(path) => Ok(path.clone()),
            Self::Automatic => select_backup_dir(world),
        }
    }
}

/// Java uses the Minecraft directory's backups folder, then a home directory fallback.
pub fn select_backup_dir(world: &Path) -> Result<PathBuf> {
    let world = std::path::absolute(world)?;
    let mut name = world
        .file_name()
        .ok_or("missing world folder name")?
        .to_owned();
    let parent = world.parent().ok_or("missing saves folder")?;
    let primary = parent.parent().unwrap_or(parent).join("backups");
    let backups = if fs::create_dir_all(&primary).is_ok() {
        primary
    } else {
        let fallback = std::env::home_dir()
            .ok_or("could not locate home for WorldPainter Backups")?
            .join("WorldPainter Backups");
        fs::create_dir_all(&fallback)?;
        fallback
    };
    name.push(chrono::Local::now().format(".%Y%m%d%H%M%S").to_string());
    Ok(backups.join(name))
}
