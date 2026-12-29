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

pub fn properties() -> serde_json::Value {
    use serde_json::json;
    let mut props = json!({
        "os.name": match env::consts::OS { "linux"=>"Linux","macos"=>"Mac OS X","windows"=>"Windows",other=>other },
        "os.arch": match env::consts::ARCH {"x86_64"=>"amd64",other=>other},
        "user.home":env::home_dir(),
        "user.dir":env::current_dir().ok(),
        "user.name":env::var("USER").or_else(|_|env::var("USERNAME")).ok(),
        "java.io.tmpdir":env::temp_dir(),
        "file.separator":std::path::MAIN_SEPARATOR_STR,
        "path.separator":if cfg!(windows) {";"} else {":"},
        "line.separator":if cfg!(windows) {"\r\n"} else {"\n"},
        "file.encoding":"UTF-8",
        "java.awt.headless":"true"
    });
    props.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    for (key, value) in env::vars_os() {
        if let (Some(key), Some(value)) = (key.to_str(), value.to_str()) {
            if key.starts_with("org.pepsoft.worldpainter.") {
                props[key] = json!(value);
            }
        }
    }
    if let Some(overrides) = super::launcher::properties() {
        for (key, value) in overrides {
            props[key] = json!(value);
        }
    }
    if let Some(cp) = super::launcher::classpath() {
        props["java.class.path"] = json!(cp);
    }
    if let Some(threads) = super::launcher::threads() {
        props["org.pepsoft.worldpainter.threads"] = json!(threads);
    }
    props
}

pub fn paths(
    snapshot: bool,
    classifier: Option<&str>,
    home: Option<&str>,
) -> Option<(PathBuf, Option<PathBuf>)> {
    let home = home.map(PathBuf::from).or_else(env::home_dir)?;
    let classifier = match classifier.unwrap_or_default().trim() {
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
