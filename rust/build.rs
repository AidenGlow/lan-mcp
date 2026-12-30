use std::{env, path::PathBuf, process::Command};

fn main() {
    for input in ["assets/app.rc", "assets/remote.ico", "assets/app.manifest"] {
        println!("cargo:rerun-if-changed={input}");
    }
    let dst = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let status = Command::new("rc.exe")
        .args(["/nologo", "/c65001", "/fo"])
        .arg(&dst)
        .arg("assets/app.rc")
        .status()
        .expect("需要 Windows SDK 的 rc.exe");
    assert!(status.success(), "Windows 资源编译失败");
    println!("cargo:rustc-link-arg-bin=lan-mcp={}", dst.display());
    println!("cargo:rustc-link-arg-bin=lan-mcp=/MANIFEST:NO");
}
