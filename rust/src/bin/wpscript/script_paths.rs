// SPDX-License-Identifier: GPL-3.0-or-later
//! Path.toRealPath requires an existing file. File.getCanonicalPath also
//! resolves the existing prefix of paths that a script is about to create.
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

pub fn display(path: &Path) -> String {
    let text = path.to_string_lossy();
    // Rust returns verbatim Win32 paths from canonicalize. Java exposes
    // ordinary drive/UNC paths that accept relative components and slashes.
    #[cfg(windows)]
    {
        if let Some(tail) = text.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{tail}");
        }
        if let Some(tail) = text.strip_prefix(r"\\?\") {
            if tail.as_bytes().get(1) == Some(&b':') {
                return tail.to_owned();
            }
        }
    }
    text.into_owned()
}

pub fn canonical(name: &str, require_exists: bool) -> io::Result<String> {
    let path = Path::new(if name.is_empty() { "." } else { name });
    match path.canonicalize() {
        Ok(real) => return Ok(display(&real)),
        Err(e)
            if !require_exists
                && matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
        Err(e) => return Err(e),
    }
    // Keep '..' until its preceding symlink has been resolved. After a
    // missing component is cancelled the next one may be a symlink again.
    let mut result = PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        match part {
            Component::CurDir => continue,
            Component::ParentDir => {
                result.pop();
            }
            Component::Normal(name) => {
                result.push(name);
                match result.canonicalize() {
                    Ok(real) => result = real,
                    Err(e)
                        if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
                    Err(e) => return Err(e),
                }
            }
            _ => result.push(part),
        }
    }
    Ok(display(&result))
}
