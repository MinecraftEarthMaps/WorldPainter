// SPDX-License-Identifier: GPL-3.0-or-later
//! Configuration.getConfigDir and the ScriptingTool startup search.
use std::{
    env,
    path::{Path, PathBuf},
};

fn directory(home: &Path, classifier: &str) -> PathBuf {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let name = if classifier.is_empty() {
        "WorldPainter".to_owned()
    } else {
        format!("WorldPainter [{}]", classifier.to_uppercase())
    };
    #[cfg(target_os = "windows")]
    let desktop = env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let desktop = Some(home.join("Library/Application Support"));
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    if let Some(dir) = desktop {
        return dir.join(name);
    }
    let suffix = if classifier.is_empty() {
        String::new()
    } else {
        format!("-{}", classifier.to_lowercase())
    };
    let legacy = home.join(format!(".worldpainter{suffix}"));
    if legacy.is_dir() {
        return legacy;
    }
    env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))
        .join(format!("worldpainter{suffix}"))
}

pub fn paths(snapshot: bool) -> Option<(PathBuf, Option<PathBuf>)> {
    let home = env::home_dir()?;
    let classifier = env::var("org.pepsoft.worldpainter.classifier").unwrap_or_default();
    let classifier = match classifier.trim() {
        "" if snapshot => "snapshot",
        s => s,
    };
    let dir = directory(&home, classifier);
    // A standalone replacement can read a legacy config directly without
    // migrating or deleting the user's installed WorldPainter settings.
    let file = [dir.join("config"), home.join(".worldpainter/config")]
        .into_iter()
        .find(|p| p.is_file());
    Some((dir, file))
}
