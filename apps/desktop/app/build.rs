//! What the program is marked with when it is built.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=KIBIINA_BUILD_NUMBER");
    let number = std::env::var("KIBIINA_BUILD_NUMBER").unwrap_or_default();
    // Read back by `scripts/app-release.sh`, which cannot run a Windows or Mac
    // program to ask which build it is.
    println!("cargo:rustc-env=KIBIINA_BUILD_MARK=kibiina-build={number};");
    // Windows looks only in System32 for the libraries the program starts
    // with: a file planted beside a download is not loaded.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}
