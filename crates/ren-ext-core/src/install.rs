/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use crate::{
    i18n::Messages,
    manifest::{Manifest, ManifestError, parse_manifest},
};
use base64::Engine;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
/// Stable, 32-character extension origin.
pub fn extension_host(id: &str) -> String {
    let hash = |prefix: &[u8]| {
        prefix
            .iter()
            .chain(id.as_bytes())
            .fold(0xcbf29ce484222325u64, |n, b| {
                (n ^ *b as u64).wrapping_mul(0x100000001b3)
            })
    };
    format!("{:016x}{:016x}", hash(b"ren-ext-1:"), hash(b"ren-ext-2:"))
}
/// Local extension installation.
#[derive(Debug, Clone)]
pub struct Installed {
    /// Extension identifier.
    pub id: String,
    /// Origin hostname.
    pub host: String,
    /// Package directory.
    pub dir: PathBuf,
    /// Localized metadata.
    pub manifest: Manifest,
}
/// Package installation failure.
#[derive(Debug)]
pub enum InstallError {
    Io(io::Error),
    Archive(String),
    Manifest(ManifestError),
    Invalid(String),
}
impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Install error: {self:?}")
    }
}
impl std::error::Error for InstallError {}
impl From<io::Error> for InstallError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<zip::result::ZipError> for InstallError {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Archive(e.to_string())
    }
}
type Result<T> = std::result::Result<T, InstallError>;
fn invalid(s: &str) -> InstallError {
    InstallError::Invalid(s.into())
}
fn safe(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('/')
        && !s.contains(['\\', ':', '\0'])
        && s.split('/').all(|p| {
            let base = p.split('.').next().unwrap().trim_end().to_ascii_uppercase();
            !p.is_empty()
                && !p.ends_with(['.', ' '])
                && !matches!(&*base, "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$")
                && !(base.len() == 4
                    && (base.starts_with("COM") || base.starts_with("LPT"))
                    && base.as_bytes()[3].is_ascii_digit())
        })
}
/// Decode and confine a resource lookup to regular files in the extension.
pub fn resolve_extension_file(dir: &Path, url_path: &str) -> Option<PathBuf> {
    let mut bytes = url_path.strip_prefix('/').unwrap_or(url_path).bytes();
    let mut decoded = vec![];
    while let Some(b) = bytes.next() {
        decoded.push(if b == b'%' {
            let mut digit = || (bytes.next()? as char).to_digit(16);
            (digit()? * 16 + digit()?) as u8
        } else {
            b
        })
    }
    let name = String::from_utf8(decoded).ok()?;
    if !safe(&name) {
        return None;
    }
    let path = dir.join(name).canonicalize().ok()?;
    (path.starts_with(dir.canonicalize().ok()?) && path.is_file()).then_some(path)
}
#[derive(Default)]
struct Limits {
    entries: usize,
    total: u64,
}
impl Limits {
    fn entry(&mut self) -> Result<()> {
        self.entries += 1;
        if self.entries > 20000 {
            return Err(invalid("too many entries"));
        }
        Ok(())
    }
    fn copy(&mut self, src: impl Read, p: &Path) -> Result<()> {
        fs::create_dir_all(p.parent().unwrap())?;
        let mut file = fs::File::create_new(p)?;
        let cap = (64 << 20).min((512 << 20) - self.total);
        let n = io::copy(&mut src.take(cap + 1), &mut file)?;
        if n > cap {
            return Err(invalid("package size limit exceeded"));
        }
        self.total += n;
        Ok(())
    }
}
fn copy_dir(src: &Path, dst: &Path, limits: &mut Limits, depth: usize) -> Result<()> {
    if depth > 128 {
        return Err(invalid("directory depth exceeded"));
    }
    for e in fs::read_dir(src)? {
        let e = e?;
        limits.entry()?;
        let ty = e.file_type()?;
        let name = e.file_name();
        if !safe(name.to_str().unwrap_or("")) {
            return Err(invalid("unsafe path"));
        }
        let p = dst.join(name);
        if ty.is_dir() {
            fs::create_dir(&p)?;
            copy_dir(&e.path(), &p, limits, depth + 1)?
        } else if ty.is_file() {
            limits.copy(fs::File::open(e.path())?, &p)?
        }
    }
    Ok(())
}
fn extract(bytes: &[u8], dir: &Path) -> Result<()> {
    let word = |i: usize| {
        bytes
            .get(i..i + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
            .ok_or_else(|| invalid("truncated CRX"))
    };
    let offset = if bytes.starts_with(b"Cr24") {
        match word(4)? {
            2 => 16 + word(8)? + word(12)?,
            3 => 12 + word(8)?,
            _ => return Err(invalid("unsupported CRX")),
        }
    } else {
        0
    };
    let mut zip = zip::ZipArchive::new(Cursor::new(
        bytes.get(offset..).ok_or_else(|| invalid("CRX header"))?,
    ))?;
    if zip.len() > 20000 {
        return Err(invalid("too many entries"));
    }
    let mut limits = Limits::default();
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        if file.is_symlink() {
            continue;
        }
        let name = file.name().strip_suffix('/').unwrap_or(file.name());
        if !safe(name) || name.split('/').count() > 128 {
            return Err(invalid("unsafe archive path"));
        }
        let p = dir.join(name);
        if file.is_dir() {
            fs::create_dir_all(p)?
        } else {
            if file.size() > 64 << 20 {
                return Err(invalid("file size limit exceeded"));
            }
            limits.copy(file, &p)?
        }
    }
    Ok(())
}
fn manifest(dir: &Path) -> Result<Manifest> {
    let mut m = parse_manifest(&fs::read_to_string(dir.join("manifest.json"))?)
        .map_err(InstallError::Manifest)?;
    let locale = std::env::var("LANG").unwrap_or_else(|_| "en_US".into());
    m.localize(&Messages::load(
        dir,
        m.default_locale.as_deref(),
        locale.split('.').next().unwrap(),
    ));
    Ok(m)
}
fn identity(m: &Manifest) -> String {
    if let Some(id) = &m.gecko_id {
        return id.clone();
    }
    if let Some(key) = m.raw["key"].as_str()
        && let Ok(der) = base64::engine::general_purpose::STANDARD.decode(key)
        && !der.is_empty()
    {
        return Sha256::digest(der)[..16]
            .iter()
            .flat_map(|b| [b >> 4, b & 15])
            .map(|n| (b'a' + n) as char)
            .collect();
    }
    let slug = m
        .name
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    format!(
        "{}@ren.local",
        if slug.is_empty() { "extension" } else { &slug }
    )
}
const META: &str = ".ren-install.json";
fn stage(root: &Path, hint: &str, fill: impl FnOnce(&Path) -> Result<()>) -> Result<Installed> {
    fs::create_dir_all(root)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = root.join(format!(
        ".stage-{}-{}-{}",
        std::process::id(),
        now.as_nanos(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir(&temp)?;
    let result = (|| {
        let mut pkg = temp.join("new");
        fs::create_dir(&pkg)?;
        fill(&pkg)?;
        if !pkg.join("manifest.json").is_file() {
            let mut dirs = fs::read_dir(&pkg)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_dir() && p.join("manifest.json").is_file());
            pkg = dirs.next().ok_or_else(|| invalid("manifest missing"))?;
            if dirs.next().is_some() {
                return Err(invalid("ambiguous manifest"));
            }
        }
        let manifest = manifest(&pkg)?;
        let id = identity(&manifest);
        let host = extension_host(&id);
        let dir = root.join(&host);
        let source = hint.rsplit(['/', '\\']).next().unwrap_or("");
        fs::write(
            pkg.join(META),
            json!({"id":id,"source":source,"installedAt":now.as_millis()}).to_string(),
        )?;
        let old = temp.join("old");
        let replacing = dir.try_exists()?;
        if replacing {
            fs::rename(&dir, &old)?
        }
        if let Err(e) = fs::rename(&pkg, &dir) {
            if replacing {
                fs::rename(old, &dir)?
            }
            return Err(e.into());
        }
        Ok(Installed {
            id,
            host,
            dir,
            manifest,
        })
    })();
    if result.is_ok() || !temp.join("old").exists() {
        let _ = fs::remove_dir_all(temp);
    }
    result
}
/// Stage an unpacked directory or archive before replacement.
pub fn install_from_path(src: &Path, root: &Path) -> Result<Installed> {
    let hint = src.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if src.is_dir() {
        stage(root, hint, |dir| {
            if dir.canonicalize()?.starts_with(src.canonicalize()?) {
                return Err(invalid("destination within source"));
            }
            copy_dir(src, dir, &mut Limits::default(), 0)
        })
    } else {
        install_from_bytes(&fs::read(src)?, hint, root)
    }
}
/// Install ZIP, XPI or CRX bytes.
pub fn install_from_bytes(bytes: &[u8], hint: &str, root: &Path) -> Result<Installed> {
    stage(root, hint, |p| extract(bytes, p))
}
fn is_host(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
/// Load each installed package independently.
pub fn load_installed(root: &Path) -> Vec<std::result::Result<Installed, (PathBuf, InstallError)>> {
    let entries = match fs::read_dir(root) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return vec![],
        Err(e) => return vec![Err((root.into(), e.into()))],
    };
    entries
        .filter_map(|entry| {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => return Some(Err((root.into(), e.into()))),
            };
            let dir = entry.path();
            let host = entry.file_name().into_string().ok()?;
            if !is_host(&host) || !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let load = || -> Result<Installed> {
                let meta: Value = serde_json::from_slice(&fs::read(dir.join(META))?)
                    .map_err(|_| invalid("invalid metadata"))?;
                let id = meta["id"]
                    .as_str()
                    .ok_or_else(|| invalid("missing id"))?
                    .to_owned();
                if extension_host(&id) != host {
                    return Err(invalid("origin mismatch"));
                }
                Ok(Installed {
                    id,
                    host,
                    manifest: manifest(&dir)?,
                    dir: dir.clone(),
                })
            };
            Some(load().map_err(|e| (dir, e)))
        })
        .collect()
}
/// Remove one extension by its origin host.
pub fn uninstall(root: &Path, host: &str) -> io::Result<()> {
    if !is_host(host) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    fs::remove_dir_all(root.join(host))
}
