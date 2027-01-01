//! # opencascade-sys
//!
//! This is a helper library to compile and link the ``OpenCASCADE`` libraries.
//! If you want use ``OpenCASCADE``, use the high level crate 'occara' instead.
//!
//! This crate is intended to be used as a build dependency for the 'occara' crate.

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::SystemTime;
use std::{env, fs, path::Path, process::Command};
use walkdir::WalkDir;

const REPOSITORY: &str = "https://github.com/maximmaxim345/cadara-occt.git";
const BRANCH: &str = "cadara/8.0.2";
const OPENCASCADE_DIR_NAME: &str = "opencascade-sys";
const LIB_DIR: &str = "occt_lib";
const INCLUDE_DIR: &str = "occt_include";
const OCCT_VERSION_LOCK_FILE: &str = "occt_commit_hash.lock";
const PREBUILT_ENV: &str = "CADARA_OCCT_PREBUILT";
const PREBUILT_FILE: &str = ".cargo/occt-prebuilt";
const PREBUILT_MANIFEST: &str = "cadara-occt.txt";
const STATIC_MSVC_RUNTIME: &str = "MultiThreaded";
/// The compiler of GitHub's Ubuntu 26.04 builds for processors with AVX2 and FMA unless told otherwise,
/// and a program built so ends with an illegal instruction on others. `.cargo/config.toml` says the same
/// for all other C and C++ code.
const PLAIN_X86_64: &str = "-march=x86-64";
/// The oldest macOS OpenCASCADE is built for, as Rust's own default and as `.cargo/config.toml` says for all
/// other C and C++ code. Without it that is the macOS of the computer which builds.
const OLDEST_MACOS: &str = "11.0";

#[cfg(feature = "debug")]
const DEBUG_BUILD: bool = true;
#[cfg(not(feature = "debug"))]
const DEBUG_BUILD: bool = false;

pub struct OpenCascadeSource {
    profile: Option<String>,
}

impl OpenCascadeSource {
    pub fn new() -> Self {
        // Currently a Debug build of OpenCASCADE on Windows is Broken.
        // Some of the Problems are:
        // - unresolved linking errors of some __impl__ symbols
        // - INSTALL_DIR_LIB is partly ignored, it installs to occt_libd for some reason
        // - cmake can't find pdb files
        // - with ninja, for some reason /FS option is ignored, failing to lock pdb files
        // I have no idea how to fix this, but as Release build seems to work.
        let is_windows = env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows";
        let profile = env::var("PROFILE").unwrap();
        let debug_build = DEBUG_BUILD && profile == "debug";

        if is_windows && debug_build {
            panic!("Debug builds of OpenCASCADE are not (yet) supported on Windows");
        }

        let profile = if debug_build {
            Some("Debug".to_string())
        } else {
            Some("Release".to_string())
        };

        Self { profile }
    }

    pub fn build(self) -> OpenCascadeBuild {
        if !is_git_available() {
            panic!("Git is not available, but is required to build OCCT.")
        }

        let current_dir = env::current_dir().expect("Failed to retrieve current directory");
        let cargo_target_dir =
            get_cargo_native_target_dir().expect("target dir could not be determined");

        let occt_version_lock_path = current_dir.join(OCCT_VERSION_LOCK_FILE);

        // STEP import and export need TKDESTEP and its dependency closure.
        let additional_toolkits = "TKDESTEP";
        // A Release build drops the checks of OpenCASCADE by default, so a bad index would crash instead of throw.
        let mut build_config = format!(
            "BUILD_ADDITIONAL_TOOLKITS={additional_toolkits}\nBUILD_RELEASE_DISABLE_EXCEPTIONS=OFF\n"
        );
        let msvc_runtime = msvc_runtime();
        if let Some(runtime) = msvc_runtime {
            build_config.push_str(&format!("MSVC_RUNTIME={runtime}\n"));
        }
        let plain_x86_64 = env::var("TARGET").unwrap() == "x86_64-unknown-linux-gnu";
        if plain_x86_64 {
            build_config.push_str(&format!("COMPILER_FLAGS={PLAIN_X86_64}\n"));
        }
        let macos = env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos";
        if macos {
            build_config.push_str(&format!("CMAKE_OSX_DEPLOYMENT_TARGET={OLDEST_MACOS}\n"));
        }

        if let Some(prebuilt) = self.prebuilt(&occt_version_lock_path, &build_config) {
            return prebuilt;
        }

        let occt_dir = &cargo_target_dir.join(OPENCASCADE_DIR_NAME);
        let source_path = &occt_dir.join("source");

        let mut config = cmake::Config::new(source_path);

        let build_dir = if env::var("TARGET").unwrap() == env::var("HOST").unwrap() {
            // Native build
            occt_dir.join(format!("build-{}", config.get_profile()))
        } else {
            // Cross compilation
            let target = env::var("TARGET").unwrap();
            occt_dir.join(format!("build-{}-{}", config.get_profile(), target))
        };
        let lib_dir = build_dir.join(LIB_DIR);
        let include_dir = build_dir.join(INCLUDE_DIR);
        let build_marker = build_dir.join(".built");
        // Both profiles of OCCT use this folder, so a switch of the debug feature has to build again.
        let built_config = format!(
            "profile={}\n{build_config}",
            self.profile.as_deref().unwrap_or_default()
        );

        // Watch for changes, this is very sensitive, but we will later test if a full rebuild is necessary
        println!("cargo:rerun-if-changed={}", source_path.to_str().unwrap());
        println!("cargo:rerun-if-changed={}", build_dir.to_str().unwrap());
        println!(
            "cargo:rerun-if-changed={}",
            occt_version_lock_path.to_str().unwrap()
        );

        download_source(source_path, occt_dir, &occt_version_lock_path);

        // To reduce build times, only build OCCT if necessary
        // the cmake crate still has some problems with this (https://github.com/rust-lang/cmake-rs/issues/65),
        // so we have to do it manually
        // TODO: we split opencascade-sys and their bindings into two crates
        // The complex logic here was necessary to avoid rebuilding the library on every build, when rebuilding
        // bindings. this is not necessary anymore, so simplify this build script
        if is_rebuild_required(source_path, &build_marker, &built_config) {
            // More or less minimal configuration for our use case
            config
                .define("BUILD_MODULE_Draw", "OFF")
                .define("BUILD_MODULE_DataExchange", "OFF")
                .define("BUILD_MODULE_ApplicationFramework", "OFF")
                .define("BUILD_MODULE_Visualization", "OFF")
                .define("BUILD_MODULE_DETools", "OFF")
                .define("USE_FREETYPE", "OFF")
                .define("USE_FREEIMAGE", "OFF")
                .define("USE_OPENVR", "OFF")
                .define("USE_OPENGL", "OFF")
                .define("USE_GLES2", "OFF")
                .define("USE_RAPIDJSON", "OFF")
                .define("USE_DRACO", "OFF")
                .define("USE_TK", "OFF")
                .define("USE_TBB", "OFF")
                .define("USE_VTK", "OFF");

            config
                .define("BUILD_ADDITIONAL_TOOLKITS", additional_toolkits)
                .define("BUILD_RELEASE_DISABLE_EXCEPTIONS", "OFF");

            // Set the installation directories
            config
                .define("INSTALL_DIR_LIB", LIB_DIR)
                .define("INSTALL_DIR_INCLUDE", INCLUDE_DIR);

            // We build in the target/opencascade-sys directory for following reasons:
            // - Changes to the library can easily be made for development purposes
            // - The build directory stays consistent.
            //   ("cargo build" would build the library, but running "cargo clippy" afterward would rebuild the library in a different directory again)
            // - The build path stays consistent across clean rebuilds
            //   (sccache would register each compilation as a cache miss if the build directory changes)
            config.out_dir(&build_dir);

            // We only support static linking for now
            config.define("BUILD_LIBRARY_TYPE", "Static");

            // Use Ninja if available
            if is_ninja_available() {
                config.generator("Ninja");
            }

            if let Some(p) = self.profile {
                config.profile(&p);
            }

            // Use sccache if available (for faster rebuilds)
            if is_sccache_available() {
                config.define("CMAKE_C_COMPILER_LAUNCHER", "sccache");
                config.define("CMAKE_CXX_COMPILER_LAUNCHER", "sccache");
            }

            if env::var("TARGET").unwrap() == "wasm32-unknown-unknown" {
                // These are some workarounds for compiling wasm with just clang
                // installed
                config
                    .define("CMAKE_C_COMPILER_WORKS", "TRUE")
                    .define("CMAKE_CXX_COMPILER_WORKS", "TRUE")
                    .define("CMAKE_SIZEOF_VOID_P", "4");
            }

            // OCCT turns Xlib on for Linux and wasm, which would need the X11 headers.
            config.define("USE_XLIB", "OFF");

            if let Some(runtime) = msvc_runtime {
                // OCCT asks for CMake 3.10, which predates the policy CMAKE_MSVC_RUNTIME_LIBRARY needs.
                config
                    .define("CMAKE_POLICY_DEFAULT_CMP0091", "NEW")
                    .define("CMAKE_MSVC_RUNTIME_LIBRARY", runtime)
                    .static_crt(runtime == STATIC_MSVC_RUNTIME);
            }

            if plain_x86_64 {
                config.cflag(PLAIN_X86_64).cxxflag(PLAIN_X86_64);
            }

            if macos {
                config.define("CMAKE_OSX_DEPLOYMENT_TARGET", OLDEST_MACOS);
            }

            config.build();

            // Update/Touch the build marker to indicate that the build was successful
            fs::write(&build_marker, &built_config).expect("Failed to update build marker");
        }

        // // Opencascade is now successfully built, export environment variables,
        // // so lib.rs can be used to link against the library
        OpenCascadeBuild {
            lib_dir,
            include_dir,
        }
    }

    /// Uses the prebuilt ``OpenCASCADE`` that `prebuilt_dir` names when its manifest matches this build.
    fn prebuilt(
        &self,
        occt_version_lock_path: &Path,
        build_config: &str,
    ) -> Option<OpenCascadeBuild> {
        let dir = prebuilt_dir()?;
        let Ok(commit) = fs::read_to_string(occt_version_lock_path) else {
            println!("cargo:warning={} is a prebuilt OCCT but no OCCT commit is locked, building OCCT from source", dir.display());
            return None;
        };
        let expected = format!(
            "commit={}\ntarget={}\nprofile={}\n{build_config}",
            commit.trim(),
            env::var("TARGET").unwrap(),
            self.profile.as_deref().unwrap_or_default(),
        );
        let manifest = dir.join(PREBUILT_MANIFEST);
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!(
            "cargo:rerun-if-changed={}",
            occt_version_lock_path.display()
        );
        match fs::read_to_string(&manifest) {
            Ok(found) if found == expected => Some(OpenCascadeBuild {
                lib_dir: dir.join(LIB_DIR),
                include_dir: dir.join(INCLUDE_DIR),
            }),
            Ok(found) => {
                println!(
                    "cargo:warning={} holds OCCT for {:?}, this build needs {:?}, building OCCT from source",
                    dir.display(),
                    found,
                    expected
                );
                None
            }
            Err(e) => {
                println!(
                    "cargo:warning={} has no readable {PREBUILT_MANIFEST} ({e}), building OCCT from source",
                    dir.display()
                );
                None
            }
        }
    }
}

impl Default for OpenCascadeSource {
    fn default() -> Self {
        Self::new()
    }
}

pub struct OpenCascadeBuild {
    include_dir: PathBuf,
    lib_dir: PathBuf,
}

impl OpenCascadeBuild {
    /// Link the ``OpenCASCADE`` libraries against the current build.
    ///
    /// This function should be called from the build.rs file of the crate that depends on this crate.
    /// It will link the ``OpenCASCADE`` libraries statically against the current build, using the
    /// cargo:rustc-link-search=native and cargo:rustc-link-lib=static directives.
    ///
    /// Due to the way the linker works, this function must be called after linking any other
    /// libraries that depend on ``OpenCASCADE``.
    pub fn link(&self) {
        println!("cargo:rustc-link-search=native={}", self.lib_dir.display());
        // I don't know why this order works, but it does, so I'm not going to mess with it for now
        let lib_linking_order = [
            // STEP toolkits, dependents before dependencies.
            "TKDESTEP",
            "TKXCAF",
            "TKVCAF",
            "TKV3d",
            "TKService",
            "TKCAF",
            "TKLCAF",
            "TKCDF",
            "TKXSBase",
            "TKDE",
            "TKBO",
            "TKBool",
            "TKBRep",
            "TKFeat",
            "TKFillet",
            "TKG2d",
            "TKG3d",
            "TKGeomAlgo",
            "TKGeomBase",
            "TKHLR",
            "TKMath",
            "TKMesh",
            "TKOffset",
            "TKPrim",
            "TKShHealing",
            "TKTopAlgo",
            "TKernel",
        ];

        let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();

        for lib in lib_linking_order {
            if target_os == "windows" {
                // I don't know why this is needed, but it is
                println!("cargo:rustc-link-lib=static:-whole-archive={lib}");
            } else {
                println!("cargo:rustc-link-lib=static={lib}");
            }
        }

        if target_os == "windows" {
            // Also link with the user32 library, which is for some reason needed
            println!("cargo:rustc-link-lib=user32");
            // Link with advapi32 for Windows security and registry APIs
            println!("cargo:rustc-link-lib=advapi32");
        }
    }

    /// Returns the path to the ``OpenCASCADE`` library directory.
    ///
    /// This function returns the system library directory for the ``OpenCASCADE`` libraries.
    /// This director contains the build static libraries for the ``OpenCASCADE`` libraries.
    /// For simple linking, use the `link_opencascade` function, which will automatically link the
    /// ``OpenCASCADE`` libraries in the correct order.
    pub fn lib_dir(&self) -> &PathBuf {
        &self.lib_dir
    }

    /// Returns the path to the ``OpenCASCADE`` include directory.
    ///
    /// This function returns the system include directory for the ``OpenCASCADE`` libraries. It should be
    /// used to include the ``OpenCASCADE`` headers in the build process, for example when generating
    /// bindings to the ``OpenCASCADE`` libraries.
    pub fn include_dir(&self) -> &PathBuf {
        &self.include_dir
    }
}

// based on https://github.com/rust-lang/cargo/issues/9661#issuecomment-1722358176
fn get_cargo_target_dir() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let out_dir = std::path::PathBuf::from(env::var("OUT_DIR")?);
    let profile = env::var("PROFILE")?;
    let mut target_dir = None;
    let mut sub_path = out_dir.as_path();
    while let Some(parent) = sub_path.parent() {
        if parent.ends_with(&profile) {
            target_dir = Some(parent.parent().ok_or("not found")?);
            break;
        }
        sub_path = parent;
    }
    let target_dir = target_dir.ok_or("not found")?;
    Ok(target_dir.to_path_buf())
}

fn get_cargo_native_target_dir() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = get_cargo_target_dir()?;
    let file_name = dir
        .file_name()
        .and_then(|f| f.to_str())
        .ok_or("Invalid file name")?;
    let target = env::var("TARGET")?;
    if file_name == target {
        Ok(dir
            .parent()
            .ok_or("No parent directory found")?
            .to_path_buf())
    } else {
        Ok(dir)
    }
}

fn delete_build_dirs(path: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|s| s.starts_with("build-"))
        {
            fs::remove_dir_all(path)?;
        }
    }
    Ok(())
}

fn download_source(source_path: &Path, build_subdirs: &Path, occt_version_lock_path: &PathBuf) {
    let (mut file, exists) = File::open(occt_version_lock_path)
        .map(|f| (f, true))
        .or_else(|_| File::create(occt_version_lock_path).map(|f| (f, false)))
        .unwrap();
    // Prepare the source directory
    if !source_path.exists() {
        // Clone the repository if it doesn't exist
        clone_repository(REPOSITORY, BRANCH, source_path).expect("Failed to clone repository");
        // If build directories already exists, we should remove them, as they might contain old files
        delete_build_dirs(build_subdirs).unwrap();
    } else if get_remote_url(source_path).map_or(true, |url| url != REPOSITORY)
        || get_current_commit(source_path).is_err()
    {
        // Either something failed, or the url has changed
        fs::remove_dir_all(source_path).expect("error deleting source code for redownload");
        download_source(source_path, build_subdirs, occt_version_lock_path);
        return; // retry
    }
    // If the last_commit file exists, we should use the commit ID from there
    // otherwise, we save the newest commit ID to the file and use that
    if !exists {
        fetch_origin(source_path, BRANCH).expect("Failed to fetch latest commit");
        let latest_commit =
            get_latest_commit(source_path, BRANCH).expect("Failed to get latest commit ID");
        file.write_all(latest_commit.as_bytes())
            .expect("Failed to write last commit ID");
    } else {
        let mut occt_version = String::new();
        file.read_to_string(&mut occt_version)
            .expect("Failed to read last commit ID");
        if !is_git_repo_at_commit(source_path, &occt_version).expect("Failed to check commit ID") {
            // If the commit is different, we should fetch and checkout the commit
            fetch_origin(source_path, &occt_version).expect("Failed to fetch locked commit");
            checkout_commit(source_path, &occt_version).expect("Failed to checkout latest commit");
        }
    }
}

fn execute_git_command(args: &[&str], source_dir: &Path) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(source_dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .map_err(|e| format!("Failed to execute git command: {e}"))?;

    if !output.status.success() {
        return Err(format!(
            "Git command failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn clone_repository(repository: &str, branch: &str, target_dir: &Path) -> Result<(), String> {
    execute_git_command(
        &[
            "clone",
            "-b",
            branch,
            repository,
            target_dir.to_str().ok_or("Invalid target dir")?,
        ],
        Path::new("."),
    )
    .map(|_| ())
}

fn fetch_origin(source_dir: &Path, refspec: &str) -> Result<(), String> {
    execute_git_command(&["fetch", "origin", refspec], source_dir).map(|_| ())
}

fn get_remote_url(source_dir: &Path) -> Result<String, String> {
    execute_git_command(&["remote", "get-url", "origin"], source_dir)
}

fn checkout_commit(source_dir: &Path, commit: &str) -> Result<(), String> {
    execute_git_command(&["checkout", commit], source_dir).map(|_| ())
}

fn get_latest_commit(source_dir: &Path, branch: &str) -> Result<String, String> {
    execute_git_command(&["rev-parse", &format!("origin/{branch}")], source_dir)
}

fn get_current_commit(source_dir: &Path) -> Result<String, String> {
    execute_git_command(&["rev-parse", "HEAD"], source_dir)
}

/// Checks if the provided source directory is at the expected commit hash.
fn is_git_repo_at_commit(source_path: &Path, commit: &str) -> Result<bool, String> {
    let current_commit = get_current_commit(source_path)?;
    Ok(current_commit == commit)
}

/// The prebuilt ``OpenCASCADE`` folder: `CADARA_OCCT_PREBUILT` when it is set, where empty means
/// none, else the path `cargo make setup` wrote into `.cargo/occt-prebuilt` of the workspace.
fn prebuilt_dir() -> Option<PathBuf> {
    println!("cargo:rerun-if-env-changed={PREBUILT_ENV}");
    if let Some(dir) = env::var_os(PREBUILT_ENV) {
        return (!dir.is_empty()).then(|| PathBuf::from(dir));
    }
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR")?);
    let workspace = manifest_dir
        .ancestors()
        .find(|dir| dir.join("Cargo.lock").is_file())?;
    let file = workspace.join(PREBUILT_FILE);
    let folder = file.parent().expect("joined above");
    if folder.is_dir() {
        // The folder, since cargo reruns a build script on every build while a file it names is missing.
        println!("cargo:rerun-if-changed={}", folder.display());
    }
    let dir = fs::read_to_string(&file).ok()?;
    let dir = dir.trim();
    (!dir.is_empty()).then(|| PathBuf::from(dir))
}

/// The MSVC runtime OCCT must use to link with the Rust code: the static one when `crt-static`
/// is on, `None` for targets other than MSVC.
fn msvc_runtime() -> Option<&'static str> {
    if env::var("CARGO_CFG_TARGET_ENV").ok()? != "msvc" {
        return None;
    }
    let features = env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default();
    if features.split(',').any(|feature| feature == "crt-static") {
        Some(STATIC_MSVC_RUNTIME)
    } else {
        Some("MultiThreadedDLL")
    }
}

fn is_git_available() -> bool {
    Command::new("git").arg("--version").status().is_ok()
}

fn is_ninja_available() -> bool {
    Command::new("ninja").arg("--version").status().is_ok()
}

fn is_sccache_available() -> bool {
    Command::new("sccache").arg("--version").status().is_ok()
}

fn find_latest_modification_time(dir_path: &Path) -> Option<SystemTime> {
    WalkDir::new(dir_path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        // This will put all files into the cargo watch list, from my testing on linux, this is not required
        // .map(|e| {
        //     // Add to cargo watch list
        //     println!("cargo:rerun-if-changed={}", e.path().to_str().unwrap());
        //     e
        // })
        .filter_map(|entry| fs::metadata(entry.path()).ok())
        .filter_map(|metadata| metadata.modified().ok())
        .max()
}

/// Check if a rebuild is required, that means if the source files or the build.rs file were modified after the last build,
/// or the last build used a different configuration than `build_config`
/// This does not check if the source is at the expected commit hash
fn is_rebuild_required(source_path: &Path, build_marker: &Path, build_config: &str) -> bool {
    if !source_path.exists() {
        // Always build if the source directory doesn't exist.
        return true;
    }
    if !build_marker.exists() {
        // We did not build yet, so we should build
        return true;
    }
    if fs::read_to_string(build_marker).ok().as_deref() != Some(build_config) {
        // The last build used another configuration, e.g. a different toolkit set
        return true;
    }
    // The commit is the same, but the user might have modified some source files
    let build_marker_modified = fs::metadata(build_marker)
        .ok()
        .and_then(|metadata| metadata.modified().ok());

    // Find the latest modification time of any file in the source directory, Metadata::modified() depends on the system
    // in the case a file was modified inside the directory, but the directory itself wasn't touched
    let source_modified = find_latest_modification_time(source_path);
    let buildrs_modified = fs::metadata("build.rs")
        .ok()
        .and_then(|metadata| metadata.modified().ok());

    // If the source or build.rs files were modified after the build marker, we should rebuild
    match (source_modified, buildrs_modified, build_marker_modified) {
        (Some(source_modified), Some(buildrs_modified), Some(build_marker_modified)) => {
            source_modified > build_marker_modified || buildrs_modified > build_marker_modified
        }
        _ => {
            // We couldn't get some of the modification times. if in doubt, we should build, cmake will handle the rest
            true
        }
    }
}
