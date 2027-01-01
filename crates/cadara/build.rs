#[path = "build/commit.rs"]
mod commit;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(debug_driver)");
    println!("cargo::rerun-if-changed=build.rs");
    let native = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch != "wasm32");
    let wanted = std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some()
        || std::env::var_os("CARGO_FEATURE_DEBUG_DRIVER").is_some();
    if native && wanted {
        println!("cargo::rustc-cfg=debug_driver");
    }
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets the package version");
    let build_id = commit::commit().map_or_else(
        || version.clone(),
        |(hash, date)| format!("{version} ({hash}, {date})"),
    );
    println!("cargo::rustc-env=CADARA_BUILD_ID={build_id}");
    #[cfg(windows)]
    describe_program();
}

/// Gives the Windows program its icon, and the name and version its properties show.
#[cfg(windows)]
fn describe_program() {
    const ICON: &str = "../../packaging/icon/hinagata.ico";
    println!("cargo::rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set("ProductName", "Hinagata")
            .set("FileDescription", "Hinagata")
            .compile_for("hinagata")
            .expect("the resource compiler of the Windows SDK runs");
    }
}
