use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/refs/heads");

    let count = Command::new("git")
        .args(["rev-list", "--count", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or_else(|| "1".to_string());

    println!("cargo:rustc-env=SHOWSCREEN_BUILD_VERSION={count}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/app.rc");
        println!("cargo:rerun-if-changed=assets/icon.ico");
        let out_dir = std::env::var("OUT_DIR").unwrap_or_default();
        let obj = Path::new(&out_dir).join("showscreen_res.o");
        let obj_str = obj.to_string_lossy().to_string();
        let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "x86_64".into());
        let target_fmt = if arch == "aarch64" {
            "pe-aarch64"
        } else {
            "pe-x86-64"
        };

        let compiled = [
            (
                "llvm-windres",
                vec![
                    "-I",
                    "assets",
                    "-i",
                    "assets/app.rc",
                    "-O",
                    "coff",
                    "-F",
                    target_fmt,
                    "-o",
                    &obj_str,
                ],
            ),
            (
                "x86_64-w64-mingw32-windres",
                vec![
                    "-I",
                    "assets",
                    "-i",
                    "assets/app.rc",
                    "-O",
                    "coff",
                    "-o",
                    &obj_str,
                ],
            ),
            (
                "windres",
                vec![
                    "-I",
                    "assets",
                    "-i",
                    "assets/app.rc",
                    "-O",
                    "coff",
                    "-o",
                    &obj_str,
                ],
            ),
        ]
        .into_iter()
        .any(|(tool, args)| {
            Command::new(tool)
                .args(&args)
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        });

        if compiled && obj.exists() {
            println!("cargo:rustc-link-arg-bin=showscreen={obj_str}");
        }
    }
}
