use std::hash::{DefaultHasher, Hash, Hasher};
use walkdir::WalkDir;

/// What decides how a STEP file is read, besides the kernel's flags.
const READER: [&str; 4] = [
    "occt_commit_hash.lock",
    "cpp/step.cpp",
    "include/step.hpp",
    "src/step.rs",
];

fn main() -> miette::Result<()> {
    let build = opencascade_sys::OpenCascadeSource::new().build();

    // Find all cpp files in the cpp directory
    let cpp_files: Vec<_> = WalkDir::new("cpp")
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .filter(|e| {
            e.path()
                .extension()
                .map(|ext| ext == "cpp" || ext == "cc" || ext == "cxx")
                .unwrap_or(false)
        })
        .map(|e| e.into_path())
        .collect();
    let include_files: Vec<_> = WalkDir::new("include")
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .filter(|e| {
            e.path()
                .extension()
                .map(|ext| ext == "hpp" || ext == "h")
                .unwrap_or(false)
        })
        .map(|e| e.into_path())
        .collect();

    // Watch for changes in the cpp and include directories
    for file in &cpp_files {
        println!("cargo:rerun-if-changed={}", file.to_str().unwrap());
    }
    for file in &include_files {
        println!("cargo:rerun-if-changed={}", file.to_str().unwrap());
    }
    for entry in WalkDir::new("include")
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
    {
        println!("cargo:rerun-if-changed={}", entry.path().to_str().unwrap());
    }

    let mut reader = DefaultHasher::new();
    for file in READER {
        println!("cargo:rerun-if-changed={file}");
        std::fs::read(file).unwrap().hash(&mut reader);
    }
    println!("cargo:rustc-env=STEP_READER={:016x}", reader.finish());

    // Generate cxx bindings
    let mut bridge = cxx_build::bridges(["src/ffi.rs"]);
    bridge
        .files(cpp_files)
        .std("c++20")
        .include("include")
        // Without `No_Exception`, like the kernel, since the linker may keep the bridge's copy of an inline kernel function for the kernel's calls too.
        .include(build.include_dir());

    // For WASM, enable exceptions, since OpenCASCADE and the bridge throw and catch them.
    if std::env::var("TARGET").unwrap() == "wasm32-unknown-unknown" {
        bridge.flag_if_supported("-fexceptions");
    }

    // Without an /EH flag MSVC catches exceptions but skips destructors on the way, so a lock stays held.
    // The kernel is compiled with /EHa, which must not be mixed with /EHsc in one program.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        bridge.flag("/EHa");
    }

    bridge.compile("occara-cxx-bridge");

    println!("cargo:rerun-if-changed=src/ffi.rs");

    build.link();
    Ok(())
}
