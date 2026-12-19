/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![windows_subsystem = "windows"]
use ren_setup::*;
use semver::Version;
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};
use windows::{
    Win32::{
        Foundation::*,
        System::Com::*,
        UI::{Controls::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HRESULT, w},
};
fn main() -> ExitCode {
    start(run)
}

fn folder() -> Result<Option<PathBuf>> {
    unsafe {
        let picker: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        picker.SetOptions(picker.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        if let Err(e) = picker.Show(None) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(e.into());
        }
        let p = picker.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = OsString::from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        Ok(Some(path.into()))
    }
}

fn run(silent: bool) -> Result<()> {
    let existing = installed()?;
    let mut dir = match &existing {
        Some((dir, _)) => dir.clone(),
        None => PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is missing")?)
            .join(r"Programs\Ren"),
    };
    let mut create_desktop = true;
    let mut launch = !silent;
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--dir" {
            dir = std::path::absolute(args.next().ok_or("Missing installation folder")?)?;
        } else if arg == "--no-desktop" {
            create_desktop = false;
        } else if arg == "--no-launch" {
            launch = false;
        } else if arg != "/S" {
            return Err("Unknown setup option".into());
        }
    }
    if !silent {
        loop {
            let (button, checked) = ask(
                &format!("Install Ren {VERSION}"),
                &format!("Install for this user in:\n{}", dir.display()),
                "Install",
                Some(("Create a desktop shortcut", create_desktop)),
                existing.is_none(),
            )?;
            create_desktop = checked;
            match button {
                100 => break,
                101 => {
                    if let Some(path) = folder()? {
                        dir = path;
                    }
                }
                _ => return Ok(()),
            }
        }
    }
    if let Some((old, version)) = &existing {
        // `--dir` may name a folder that does not exist yet, which cannot be canonicalized.
        let same = old == &dir
            || matches!((old.canonicalize(), dir.canonicalize()), (Ok(a), Ok(b)) if a == b);
        if !same {
            return Err("Uninstall the current copy of Ren before changing its location.".into());
        }
        if Version::parse(version)?
            .cmp_precedence(&Version::parse(VERSION)?)
            .is_gt()
        {
            if silent {
                return Err("Silent downgrade refused".into());
            }
            if ask(
                "A newer Ren is installed",
                &format!("Replace Ren {version} with Ren {VERSION}?"),
                "Replace",
                None,
                false,
            )?
            .0 != 100
            {
                return Ok(());
            }
        }
    } else if FILES.iter().any(|f| dir.join(f).exists()) {
        return Err(
            "This folder already contains conflicting files. Choose another folder.".into(),
        );
    }
    if !closed(&dir, silent)? {
        return Ok(());
    }
    fs::create_dir_all(&dir)?;
    let stage = tempfile::tempdir_in(&dir)?;
    let size = if silent {
        extract(stage.path(), &AtomicUsize::new(0))?
    } else {
        progress(stage.path())?
    };
    replace(stage.path(), &dir)?;
    shortcut(&dir, &menu()?)?;
    if create_desktop {
        shortcut(&dir, &desktop()?)?;
    } else if existing.is_some() {
        remove_shortcut(&dir, &desktop()?)?;
    }
    register(&dir, size)?;
    if launch
        && ask(
            "Ren is installed",
            "Your browser is ready.",
            "Launch Ren",
            None,
            false,
        )?
        .0 == 100
    {
        Command::new(dir.join("ren.exe"))
            .current_dir(&dir)
            .spawn()?;
    }
    Ok(())
}

fn register(dir: &Path, size: u64) -> Result<()> {
    let (key, _) = hkcu().create_subkey(KEY)?;
    let uninstall = format!("\"{}\"", dir.join("ren-uninstall.exe").display());
    for (name, value) in [
        ("DisplayName", "Ren"),
        ("DisplayVersion", VERSION),
        ("Publisher", "VRonGitHub"),
        (
            "DisplayIcon",
            &format!("{},0", dir.join("ren.exe").display()),
        ),
        ("UninstallString", &uninstall),
        ("QuietUninstallString", &format!("{uninstall} /S")),
        ("URLInfoAbout", "https://github.com/VRonGitHub/Ren-Browser"),
    ] {
        key.set_value(name, &value)?;
    }
    key.set_value("InstallLocation", &dir.as_os_str())?;
    key.set_value("EstimatedSize", &(size.div_ceil(1024) as u32))?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)?;
    Ok(())
}

fn extract(stage: &Path, percent: &AtomicUsize) -> Result<u64> {
    let mut zip = zip::ZipArchive::new(BufReader::new(File::open(env::current_exe()?)?))?;
    let mut total = 0;
    for name in FILES {
        total += zip.by_name(name)?.size();
    }
    let mut written = 0;
    let mut buf = [0; 65536];
    for name in FILES {
        let mut src = zip.by_name(name)?;
        let mut dest = File::create(stage.join(name))?;
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            dest.write_all(&buf[..n])?;
            written += n as u64;
            percent.store((written * 100 / total.max(1)) as usize, Ordering::Relaxed);
        }
    }
    if written != total {
        return Err("Incomplete Ren payload".into());
    }
    Ok(total)
}

fn replace(stage: &Path, dir: &Path) -> io::Result<()> {
    let backup = stage.join("previous");
    fs::create_dir(&backup)?;
    let mut moved = Vec::new();
    let mut added = Vec::new();
    let result = (|| {
        for name in FILES {
            let path = dir.join(name);
            if path.try_exists()? {
                fs::rename(&path, backup.join(name))?;
                moved.push(name);
            }
            fs::rename(stage.join(name), path)?;
            added.push(name);
        }
        Ok(())
    })();
    if result.is_err() {
        for name in added {
            let _ = remove(&dir.join(name));
        }
        for name in moved {
            fs::rename(backup.join(name), dir.join(name))?;
        }
    }
    result
}

fn progress(stage: &Path) -> Result<u64> {
    let percent = AtomicUsize::new(0);
    thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let result = std::panic::catch_unwind(|| extract(stage, &percent));
            percent.store(101, Ordering::Release);
            result
        });
        let config = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            hInstance: module(),
            Anonymous1: REN_ICON,
            pszWindowTitle: w!("Ren Setup"),
            pszMainInstruction: w!("Installing Ren..."),
            dwFlags: TDF_SHOW_PROGRESS_BAR | TDF_CALLBACK_TIMER,
            pfCallback: Some(update),
            lpCallbackData: (&percent as *const AtomicUsize) as isize,
            ..Default::default()
        };
        unsafe {
            TaskDialogIndirect(&config, None, None, None)?;
        }
        worker.join().unwrap().map_err(|_| "Extraction failed")?
    })
}

unsafe extern "system" fn update(
    hwnd: HWND,
    msg: TASKDIALOG_NOTIFICATIONS,
    _: WPARAM,
    _: LPARAM,
    data: isize,
) -> HRESULT {
    // The scoped worker and synchronous TaskDialog both finish before percent is dropped.
    unsafe {
        let value = (*(data as *const AtomicUsize)).load(Ordering::Acquire);
        match msg {
            TDN_CREATED => {
                SendMessageW(
                    hwnd,
                    TDM_ENABLE_BUTTON.0 as u32,
                    Some(WPARAM(IDOK.0 as usize)),
                    Some(LPARAM(0)),
                );
            }
            TDN_TIMER => {
                SendMessageW(
                    hwnd,
                    TDM_SET_PROGRESS_BAR_POS.0 as u32,
                    Some(WPARAM(value.min(100))),
                    None,
                );
                if value > 100 {
                    SendMessageW(
                        hwnd,
                        TDM_ENABLE_BUTTON.0 as u32,
                        Some(WPARAM(1)),
                        Some(LPARAM(1)),
                    );
                    SendMessageW(hwnd, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(1)), None);
                }
            }
            _ => (),
        }
    }
    S_OK
}
