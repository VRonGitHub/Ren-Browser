/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![windows_subsystem = "windows"]
use ren_setup::*;
use std::{env, fs, io, process::ExitCode};
fn main() -> ExitCode {
    start(run)
}

fn run(silent: bool) -> Result<()> {
    let mut delete = false;
    for arg in env::args_os().skip(1) {
        if arg == "--delete-data" {
            delete = true;
        } else if arg != "/S" {
            return Err("Unknown uninstall option".into());
        }
    }
    let (dir, _) = installed()?.ok_or("Ren is not registered for this user.")?;
    if dir.canonicalize()? != env::current_exe()?.parent().unwrap().canonicalize()? {
        return Err("Run the uninstaller in the registered Ren folder.".into());
    }
    if !silent {
        let (button, checked) = ask(
            "Uninstall Ren?",
            &format!(
                "Remove Ren from {} and delete its shortcuts.",
                dir.display()
            ),
            "Uninstall",
            Some((
                "Also delete my settings, extensions and browsing data",
                delete,
            )),
            false,
        )?;
        if button != 100 {
            return Ok(());
        }
        delete = checked;
    }
    if !closed(&dir, silent)? {
        return Ok(());
    }
    for name in FILES {
        if name != "ren-uninstall.exe" {
            remove(&dir.join(name))?;
        }
    }
    remove_shortcut(&dir, &menu()?)?;
    remove_shortcut(&dir, &desktop()?)?;
    if delete
        && let Err(e) = fs::remove_dir_all(roaming()?.join("Ren"))
        && e.kind() != io::ErrorKind::NotFound
    {
        return Err(e.into());
    }
    self_replace::self_delete_outside_path(&dir)?;
    hkcu().delete_subkey_all(KEY)?;
    // Preserve any files the user added.
    match fs::remove_dir(dir) {
        Err(e) if e.kind() != io::ErrorKind::DirectoryNotEmpty => Err(e.into()),
        _ => Ok(()),
    }
}
