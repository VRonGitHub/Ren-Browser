/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Where Ren keeps its data on disk.

use std::path::PathBuf;

/// The per-user data directory, for example `%APPDATA%\Ren` on Windows. Created on first use.
pub fn data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    };
    let dir = base.unwrap_or_else(|| PathBuf::from(".")).join("Ren");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Installed extensions, one directory per extension.
pub fn extensions_dir() -> PathBuf {
    let dir = data_dir().join("extensions");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Extension `storage.local` / `storage.sync` data.
pub fn extension_storage_dir() -> PathBuf {
    let dir = data_dir().join("extension-storage");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Write `contents` to `path` atomically (write a temporary file, then rename it into place).
pub fn write_atomic(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)
}
