// SPDX-License-Identifier: GPL-3.0-or-later
//! SaveWorldOp and BackupUtils.getBackupFile. Complete the stream before
//! changing any backup names, then publish on the destination filesystem.
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
};
use tempfile::NamedTempFile;
use worldpainter::{
    anvil::Result,
    world_io::{SaveCleanup, World2},
};

pub fn save(
    world: &World2,
    file: &str,
    backups: usize,
    history: Option<&[serde_json::Value]>,
    mut material: impl FnMut(usize) -> Result<Option<Vec<u8>>>,
) -> Result<SaveCleanup> {
    let absolute = std::path::absolute(file)?;
    let path = absolute.as_path();
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !dir.is_dir() {
        return Err(format!(
            "Destination directory {} does not exist or is not a directory",
            dir.display()
        )
        .into());
    }
    if !super::export::writable(dir) {
        return Err(format!("Access denied to destination directory {}", dir.display()).into());
    }
    let name = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("missing project filename")?;
    let existing = match fs::metadata(path) {
        Ok(m) if m.is_file() => Some(m),
        Ok(_) => return Err(format!("Not a regular project file: {file}").into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let mut tmp = NamedTempFile::new_in(dir)?;
    let cleanup;
    {
        let mut out = BufWriter::new(tmp.as_file_mut());
        cleanup = world.save_with_cleanup(&mut out, history, Some(&mut material))?;
        out.flush()?;
    }
    if let Some(m) = &existing {
        tmp.as_file().set_permissions(m.permissions())?;
    }
    tmp.as_file().sync_all()?;
    if backups > 0 && existing.is_some() {
        let (stem, ext) = name.split_at(name.rfind('.').unwrap_or(name.len()));
        let backup = |i: usize| dir.join(format!("{stem}.{i}{ext}"));
        // Keep the previous project in place until the final atomic replace.
        let previous = NamedTempFile::new_in(dir)?;
        fs::copy(path, previous.path())?;
        previous.as_file().sync_all()?;
        for i in (2..=backups).rev() {
            let old = backup(i - 1);
            if old.is_file() {
                fs::rename(old, backup(i))?;
            }
        }
        previous.persist(backup(1))?;
    }
    tmp.persist(path)?;
    Ok(cleanup)
}
