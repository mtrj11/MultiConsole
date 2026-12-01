fn main() {
    println!("cargo:rerun-if-changed=../../resources/multiconsole.res");
    if std::env::var("TARGET").is_ok_and(|target| target.ends_with("windows-msvc")) {
        let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
        let resource = root.join("../../resources/multiconsole.res").canonicalize().unwrap();
        println!("cargo:rustc-link-arg-bins={}", resource.display());
    }
}
