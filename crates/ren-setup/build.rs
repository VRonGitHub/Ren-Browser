/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=../../assets/ren.ico");
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    println!("cargo:rerun-if-changed=app.manifest");
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let version = fs::read_to_string(root.join("../../Cargo.toml")).unwrap();
    let version = version
        .lines()
        .find_map(|l| l.strip_prefix("version = "))
        .unwrap()
        .trim_matches('"');
    println!("cargo:rustc-env=REN_VERSION={version}");
    let numbers = version.split(['-', '+']).next().unwrap().replace(".", ",");
    let icon = root
        .join("../../assets/ren.ico")
        .display()
        .to_string()
        .replace('\\', "/");
    let manifest = root
        .join("app.manifest")
        .display()
        .to_string()
        .replace('\\', "/");
    for (bin, description) in [
        ("ren-setup", "Ren Setup"),
        ("ren-uninstall", "Ren Uninstaller"),
    ] {
        let rc = format!(
            r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904b0"
  BEGIN
   VALUE "CompanyName", "VRonGitHub"
   VALUE "FileDescription", "{description}"
   VALUE "FileVersion", "{version}"
   VALUE "InternalName", "{bin}"
   VALUE "OriginalFilename", "{bin}.exe"
   VALUE "ProductName", "Ren"
   VALUE "ProductVersion", "{version}"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END"#
        );
        let file = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(format!("{bin}.rc"));
        fs::write(&file, rc).unwrap();
        println!("cargo:rustc-link-arg-bin={bin}=/MANIFEST:NO");
        embed_resource::compile_for(file, [bin], embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
