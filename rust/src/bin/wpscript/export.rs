// SPDX-License-Identifier: GPL-3.0-or-later
//! ExportWorldOp defaults, MinecraftUtil.findMinecraftDir and FileUtils.sanitiseName.
use std::{
    env,
    path::{Path, PathBuf},
};

pub(super) fn installation() -> Option<PathBuf> {
    if let Some(path) = env::var_os("org.pepsoft.worldpainter.minecraftDir") {
        return Some(PathBuf::from(path)).filter(|p| p.is_dir());
    }
    #[cfg(target_os = "windows")]
    if let Some(path) = env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join(".minecraft"))
        .filter(|p| p.is_dir())
    {
        return Some(path);
    }
    let home = env::home_dir()?;
    #[cfg(target_os = "macos")]
    {
        let path = home.join("Library/Application Support/minecraft");
        if path.is_dir() {
            return Some(path);
        }
    }
    Some(home.join(".minecraft")).filter(|p| p.is_dir())
}
pub(super) fn writable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        rustix::fs::access(path, rustix::fs::Access::WRITE_OK).is_ok()
    }
    #[cfg(not(unix))]
    {
        path.metadata().is_ok_and(|m| !m.permissions().readonly())
    }
}
pub fn default_directory() -> PathBuf {
    installation()
        .map(|p| p.join("saves"))
        .filter(|p| p.is_dir() && writable(p))
        .and_then(|p| std::path::absolute(p).ok())
        .unwrap_or_else(|| PathBuf::from("."))
}
pub fn directory_name(name: &str) -> String {
    let mut name = name.replace(|c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c), "_");
    if name.ends_with(['.', ' ']) {
        name.pop();
        name.push('_');
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if matches!(
        stem.as_bytes(),
        b"CON"
            | b"PRN"
            | b"AUX"
            | b"NUL"
            | [b'C', b'O', b'M', b'1'..=b'9']
            | [b'L', b'P', b'T', b'1'..=b'9']
    ) {
        name.replace_range(2..3, "_");
    }
    name
}
