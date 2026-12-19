/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Gives ren.exe its icon and the version details Windows shows (Properties, Task Manager).

fn main() {
    println!("cargo:rerun-if-changed=assets/ren.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let part = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
    let numbers = format!(
        "{},{},{},0",
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH")
    );
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    // Forward slashes: a backslash starts an escape in a .rc string.
    let icon = format!("{manifest_dir}/assets/ren.ico").replace('\\', "/");
    let rc = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Ren"
      VALUE "FileDescription", "Ren Browser"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "ren"
      VALUE "OriginalFilename", "ren.exe"
      VALUE "ProductName", "Ren"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let file = out.join("ren.rc");
    std::fs::write(&file, rc).expect("write ren.rc");
    embed_resource::compile(&file, embed_resource::NONE).manifest_required().expect("compile ren.rc");
}
