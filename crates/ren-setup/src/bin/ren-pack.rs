/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use ren_setup::{FILES, Result, VERSION};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, BufWriter},
    path::PathBuf,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn main() -> Result<()> {
    let [browser, crt, dist]: [PathBuf; 3] = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "usage: ren-pack <ren.exe> <CRT folder> <output folder>")?;
    let bin = env::current_exe()?.parent().unwrap().to_owned();
    fs::create_dir_all(&dist)?;
    let name = format!("RenSetup-{VERSION}.exe");
    let output = dist.join(&name);
    let mut file = BufWriter::new(File::create(&output)?);
    io::copy(&mut File::open(bin.join("ren-setup.exe"))?, &mut file)?;
    let mut zip = ZipWriter::new(file);
    for item in FILES {
        let path = match item {
            "ren.exe" => browser.clone(),
            "ren-uninstall.exe" => bin.join(item),
            _ => crt.join(item),
        };
        zip.start_file(
            item,
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )?;
        io::copy(&mut File::open(path)?, &mut zip)?;
    }
    zip.finish()?.into_inner()?.sync_all()?;
    let mut hash = Sha256::new();
    io::copy(&mut File::open(&output)?, &mut hash)?;
    fs::write(
        dist.join(format!("{name}.sha256")),
        format!("{:x}  {name}\n", hash.finalize()),
    )?;
    println!("Created {}", output.display());
    Ok(())
}
