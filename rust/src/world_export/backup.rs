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

fn move_directory(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{renameat_with, RenameFlags, CWD};
        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    {
        if to.symlink_metadata().is_ok() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)
    }
}

fn level_metadata(world: &Path) -> Result<fs::Metadata> {
    if !world.symlink_metadata()?.is_dir() {
        return Err("expected an existing world directory, not a link or file".into());
    }
    let level = world.join("level.dat").symlink_metadata()?;
    if !level.is_file() {
        return Err("expected a regular level.dat".into());
    }
    Ok(level)
}

impl crate::world_io::World2 {
    /// Generate a replacement beside the existing map before moving either directory.
    /// With a new output directory there is nothing to back up.
    pub fn export_with_backup(
        &self,
        path: &Path,
        name: &str,
        options: &crate::export_settings::WorldExportSettings,
        backup: &Backup,
    ) -> Result<(super::ExportReport, Option<PathBuf>)> {
        self.export_with_backup_progress(path, name, options, backup, &mut |_, _| Ok(()))
    }

    pub fn export_with_backup_progress(
        &self,
        path: &Path,
        name: &str,
        options: &crate::export_settings::WorldExportSettings,
        backup: &Backup,
        progress: &mut dyn FnMut(i32, f32) -> Result<()>,
    ) -> Result<(super::ExportReport, Option<PathBuf>)> {
        let Some(filename) = path.file_name() else {
            return Err("missing output directory name".into());
        };
        let parent = std::path::absolute(path)?
            .parent()
            .ok_or("missing output parent")?
            .canonicalize()?;
        let world = parent.join(filename);
        match world.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((
                    self.export_named_progress(&world, name, options, progress)?,
                    None,
                ))
            }
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        options.validate(self)?;
        let original = level_metadata(&world)?;
        let target = std::path::absolute(backup.destination(&world)?)?;
        let destination = target
            .parent()
            .ok_or("missing backup parent")?
            .canonicalize()?
            .join(target.file_name().ok_or("missing backup name")?);
        if destination.starts_with(&world) || destination.symlink_metadata().is_ok() {
            return Err(format!(
                "backup must be a new path outside the world: {}",
                destination.display()
            )
            .into());
        }
        let staging = tempfile::Builder::new()
            .prefix(".worldpainter-")
            .tempdir_in(parent)?;
        let replacement = staging.path().join("world");
        let report = self.export_named_progress(&replacement, name, options, progress)?;
        let current = level_metadata(&world)?;
        if current.modified()? != original.modified()? || current.len() != original.len() {
            return Err(
                "level.dat changed during export, leaving the existing world in place".into(),
            );
        }
        move_directory(&world, &destination).map_err(|e| {
            format!(
                "could not back up {} to {}: {e}",
                world.display(),
                destination.display()
            )
        })?;
        if let Err(error) = move_directory(&replacement, &world) {
            if let Err(restore) = move_directory(&destination, &world) {
                return Err(format!("could not install export ({error}) or restore original ({restore}). Original world remains at {}",destination.display()).into());
            }
            return Err(error.into());
        }
        Ok((report, Some(destination)))
    }
}
