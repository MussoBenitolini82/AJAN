use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=ajan.rc");
    println!("cargo:rerun-if-changed=ajan.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let obj = out_dir.join("ajan_res.o");
    let mingw = r"C:\Program Files\CodeBlocks\MinGW\bin";
    let windres = [
        "windres.exe",
        r"C:\Program Files\CodeBlocks\MinGW\bin\windres.exe",
    ]
    .into_iter()
    .find(|p| {
        if *p == "windres.exe" {
            Command::new(p).arg("--version").output().is_ok()
        } else {
            std::path::Path::new(p).is_file()
        }
    });
    let Some(windres) = windres else {
        println!("cargo:warning=windres.exe bulunamadi, exe ikonu atlandi");
        return;
    };
    let mut cmd = Command::new(windres);
    if std::path::Path::new(mingw).is_dir() {
        let cur = std::env::var("PATH").unwrap_or_default();
        cmd.env("PATH", format!("{mingw};{cur}"));
    }
    let st = cmd
        .args([
            "--preprocessor=gcc.exe",
            "--preprocessor-arg=-E",
            "--preprocessor-arg=-xc-header",
            "--preprocessor-arg=-DRC_INVOKED",
            "-F",
            "pe-x86-64",
            "ajan.rc",
            "-O",
            "coff",
            "-o",
        ])
        .arg(&obj)
        .status();
    match st {
        Ok(s) if s.success() && obj.is_file() => {
            println!("cargo:rustc-link-arg={}", obj.display());
        }
        _ => {
            println!("cargo:warning=windres ikon derleyemedi, ikon atlandi");
        }
    }
}
