use std::{env, fs, path::PathBuf, process::Command};

/// Newest `rc.exe` from the Windows SDK, or the one named in `RC`.
fn resource_compiler() -> PathBuf {
    if let Some(path) = env::var_os("RC") {
        return path.into();
    }
    let root = PathBuf::from(env::var_os("ProgramFiles(x86)").expect("ProgramFiles(x86)"))
        .join(r"Windows Kits\10\bin");
    let mut found: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap_or_else(|_| panic!("Windows SDK not found in {}", root.display()))
        .flatten()
        .map(|entry| entry.path().join(r"x64\rc.exe"))
        .filter(|path| path.is_file())
        .collect();
    found.sort();
    found.pop().expect("rc.exe not found in the Windows SDK")
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-env-changed=RC");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let status = Command::new(resource_compiler())
        .current_dir(manifest.join("res"))
        .args(["/nologo", "/fo"])
        .arg(&output)
        .arg("app.rc")
        .status()
        .expect("rc.exe did not start");
    assert!(status.success(), "rc.exe failed");
    println!("cargo:rustc-link-arg-bins={}", output.display());
    println!("cargo:rustc-link-search=native={}", manifest.join(r"vendor\webview2").display());
}
