fn main() {
    println!("cargo::rustc-check-cfg=cfg(debug_driver)");
    println!("cargo::rerun-if-changed=build.rs");
    let native = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch != "wasm32");
    let wanted = std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some()
        || std::env::var_os("CARGO_FEATURE_DEBUG_DRIVER").is_some();
    if native && wanted {
        println!("cargo::rustc-cfg=debug_driver");
    }
}
