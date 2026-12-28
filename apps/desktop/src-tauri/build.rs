fn main() {
    // The local model's engine asks which macOS it runs on through clang's own runtime library, which
    // Rust does not link.
    if std::env::var_os("CARGO_FEATURE_LLAMA").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
    {
        let found = std::process::Command::new("xcrun")
            .args(["clang", "-print-resource-dir"])
            .output()
            .expect("xcrun clang, from Xcode's command line tools");
        let dir = String::from_utf8_lossy(&found.stdout);
        println!(
            "cargo:rustc-link-arg={}/lib/darwin/libclang_rt.osx.a",
            dir.trim()
        );
    }
    tauri_build::build()
}
