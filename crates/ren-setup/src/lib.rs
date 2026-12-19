/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
};
use windows::{
    Win32::{
        System::Com::*,
        UI::{Controls::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, Interface, w},
};
use winreg::{RegKey, enums::*};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const VERSION: &str = env!("REN_VERSION");
pub const FILES: [&str; 5] = [
    "ren.exe",
    "ren-uninstall.exe",
    "msvcp140.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
];
pub const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Ren";

pub fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}
pub fn installed() -> Result<Option<(PathBuf, String)>> {
    match hkcu().open_subkey(KEY) {
        Ok(key) => Ok(Some((
            PathBuf::from(key.get_value::<std::ffi::OsString, _>("InstallLocation")?),
            key.get_value("DisplayVersion")?,
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
pub fn start(run: fn(bool) -> Result<()>) -> ExitCode {
    let silent = env::args_os().any(|a| a == "/S");
    let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .map_err(Into::into)
        .and_then(|_| {
            let result = run(silent);
            unsafe { CoUninitialize() };
            result
        });
    if let Err(e) = result {
        if !silent {
            unsafe {
                MessageBoxW(None, &HSTRING::from(e.to_string()), w!("Ren"), MB_ICONERROR);
            }
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

pub fn ask(
    title: &str,
    body: &str,
    action: &str,
    check: Option<(&str, bool)>,
    browse: bool,
) -> Result<(i32, bool)> {
    let close = if action == "Launch Ren" {
        TDCBF_CLOSE_BUTTON
    } else {
        TDCBF_CANCEL_BUTTON
    };
    let (title, body, action) = (
        HSTRING::from(title),
        HSTRING::from(body),
        HSTRING::from(action),
    );
    let label = HSTRING::from(check.map_or("", |c| c.0));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: 100,
            pszButtonText: windows::core::PCWSTR(action.as_ptr()),
        },
        TASKDIALOG_BUTTON {
            nButtonID: 101,
            pszButtonText: w!("Change folder..."),
        },
    ];
    let mut config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: module(),
        Anonymous1: REN_ICON,
        pszWindowTitle: w!("Ren"),
        pszMainInstruction: windows::core::PCWSTR(title.as_ptr()),
        pszContent: windows::core::PCWSTR(body.as_ptr()),
        dwCommonButtons: close,
        pButtons: buttons.as_ptr(),
        cButtons: if browse { 2 } else { 1 },
        ..Default::default()
    };
    if let Some((_, checked)) = check {
        config.pszVerificationText = windows::core::PCWSTR(label.as_ptr());
        if checked {
            config.dwFlags = TDF_VERIFICATION_FLAG_CHECKED;
        }
    }
    let mut button = 0;
    let mut checked = windows::core::BOOL::default();
    unsafe {
        TaskDialogIndirect(&config, Some(&mut button), None, Some(&mut checked))?;
    }
    Ok((button, checked.as_bool()))
}

/// Ren's icon (resource 1 in this executable), shown in the dialogs.
pub const REN_ICON: TASKDIALOGCONFIG_0 = TASKDIALOGCONFIG_0 { pszMainIcon: windows::core::PCWSTR(1 as _) };
pub fn module() -> windows::Win32::Foundation::HINSTANCE {
    unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }
        .unwrap_or_default()
        .into()
}

pub fn desktop() -> Result<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)?;
        use std::os::windows::ffi::OsStringExt;
        let path = std::ffi::OsString::from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        Ok(PathBuf::from(path).join("Ren.lnk"))
    }
}
pub fn roaming() -> Result<PathBuf> {
    Ok(env::var_os("APPDATA").ok_or("APPDATA is missing")?.into())
}
pub fn menu() -> Result<PathBuf> {
    Ok(roaming()?.join(r"Microsoft\Windows\Start Menu\Programs\Ren.lnk"))
}
pub fn shortcut(dir: &Path, path: &Path) -> Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(dir.join("ren.exe").as_path()))?;
        link.SetWorkingDirectory(&HSTRING::from(dir))?;
        let persist: IPersistFile = link.cast()?;
        persist.Save(&HSTRING::from(path), true)?;
    }
    Ok(())
}
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

// A shortcut may have been retargeted by the user since installation.
pub fn remove_shortcut(dir: &Path, path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStringExt;
    if !path.try_exists()? {
        return Ok(());
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let persist: IPersistFile = link.cast()?;
        persist.Load(&HSTRING::from(path), STGM_READ)?;
        let mut target = [0u16; 260];
        link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let end = target.iter().position(|c| *c == 0).unwrap_or(target.len());
        if dir.join("ren.exe") == std::ffi::OsString::from_wide(&target[..end]) {
            remove(path)?;
        }
    }
    Ok(())
}

// Windows denies write access to an executable mapped as a running image.
pub fn closed(dir: &Path, silent: bool) -> Result<bool> {
    // A Ren that has just exited can keep its executable locked for a moment.
    let mut retries = 20;
    loop {
        match fs::OpenOptions::new().write(true).open(dir.join("ren.exe")) {
            Ok(_) => return Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(e) if silent && retries > 0 && matches!(e.raw_os_error(), Some(32 | 5 | 1224)) => {
                retries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            Err(e) if !silent && matches!(e.raw_os_error(), Some(32 | 5 | 1224)) => {
                let body = format!(
                    "Close all Ren windows and try again. If Ren is already closed, check write access to {}.",
                    dir.display()
                );
                if ask("Close Ren to continue", &body, "Retry", None, false)?.0 != 100 {
                    return Ok(false);
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
}
