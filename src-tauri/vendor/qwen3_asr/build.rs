// Build script for qwen3_asr.
//
// When the `mlx` feature is enabled (macOS only), this script:
// 1. Builds the mlx-c library from the git submodule via CMake
// 2. Emits linker directives for mlx-c, MLX, Metal, and system frameworks

fn main() {
    #[cfg(feature = "mlx")]
    build_mlx();
}

#[cfg(feature = "mlx")]
fn build_mlx() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    if target_os != "macos" {
        panic!("The `mlx` feature is only supported on macOS. Current target OS: {target_os}");
    }
    if target_arch != "aarch64" {
        eprintln!(
            "Warning: MLX is optimized for Apple Silicon (aarch64). \
             Current target arch: {target_arch}. Metal GPU acceleration may not be available."
        );
    }

    let mlx_c_dir = std::path::PathBuf::from("mlx-c");
    if !mlx_c_dir.join("CMakeLists.txt").exists() {
        panic!(
            "mlx-c submodule not found. Please run:\n\
             \n\
             git submodule update --init --recursive\n\
             \n\
             to clone the mlx-c dependency."
        );
    }

    let persistent_dir = persistent_mlx_build_dir();
    let dst = match &persistent_dir {
        Some(dir) => {
            let stamp = dir.join("lib").join("mlx-inputs.hash");
            let inputs = mlx_inputs_hash(&mlx_c_dir);
            // Even with nothing to compile, CMake takes seconds to find out.
            if std::fs::read_to_string(&stamp).ok().as_ref() != Some(&inputs) {
                let _ = std::fs::remove_file(&stamp);
                // Stamp only a usable build, so a newer SDK gets another try.
                require_nax_kernels(&cmake_build(&mlx_c_dir, Some(dir)));
                std::fs::write(&stamp, inputs).expect("write the MLX build stamp");
            }
            dir.clone()
        }
        None => cmake_build(&mlx_c_dir, None),
    };
    require_nax_kernels(&dst);
    if persistent_dir.is_some() {
        expose_metallib_in_out_dir(&dst);
    }

    // Link paths
    let lib_dir = dst.join("lib");
    println!("cargo:rustc-link-search=native={}", lib_dir.display());

    // Also check lib64 (some CMake configs use this)
    let lib64_dir = dst.join("lib64");
    if lib64_dir.exists() {
        println!("cargo:rustc-link-search=native={}", lib64_dir.display());
    }

    // Link mlx-c and mlx static libraries
    println!("cargo:rustc-link-lib=static=mlxc");
    println!("cargo:rustc-link-lib=static=mlx");

    // Link macOS system frameworks required by MLX
    println!("cargo:rustc-link-lib=framework=Metal");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=Accelerate");
    println!("cargo:rustc-link-lib=framework=MetalPerformanceShaders");

    // Link C++ standard library
    println!("cargo:rustc-link-lib=c++");

    // Rerun if mlx-c sources change
    println!("cargo:rerun-if-changed=mlx-c/CMakeLists.txt");
    println!("cargo:rerun-if-changed=mlx-c/mlx/c/");
}

/// Builds mlx-c via CMake and returns the install directory.
#[cfg(feature = "mlx")]
fn cmake_build(
    mlx_c_dir: &std::path::Path,
    out_dir: Option<&std::path::PathBuf>,
) -> std::path::PathBuf {
    let mut config = cmake::Config::new(mlx_c_dir);
    config
        .define("MLX_BUILD_TESTS", "OFF")
        .define("MLX_BUILD_EXAMPLES", "OFF")
        .define("MLX_BUILD_BENCHMARKS", "OFF")
        .define("MLX_C_BUILD_EXAMPLES", "OFF")
        .define("BUILD_SHARED_LIBS", "OFF");
    if let Some(dir) = out_dir {
        config.out_dir(dir);
    }
    config.build()
}

/// Hashes what decides the MLX build within one build directory: the mlx-c
/// sources, which pin the MLX version, and this script, which sets the options.
#[cfg(feature = "mlx")]
fn mlx_inputs_hash(mlx_c_dir: &std::path::Path) -> String {
    use std::hash::{Hash, Hasher};

    let mut files = Vec::new();
    let mut dirs = vec![mlx_c_dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("list the mlx-c sources") {
            let path = entry.expect("list the mlx-c sources").path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    include_str!("build.rs").hash(&mut hasher);
    for path in files {
        path.hash(&mut hasher);
        std::fs::read(&path)
            .expect("read the mlx-c sources")
            .hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

/// MLX compiles its M5 neural-accelerator (NAX) kernels only when the SDK and
/// deployment target allow Metal 4, and otherwise builds without them and
/// without telling anyone. A macOS 26.2+ target must get them.
#[cfg(feature = "mlx")]
fn require_nax_kernels(dst: &std::path::Path) {
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let target = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_default();
    let mut parts = target.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
    let version = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    if version < (26, 2) {
        return;
    }
    let metallib = dst.join("lib").join("mlx.metallib");
    let bytes = std::fs::read(&metallib)
        .unwrap_or_else(|error| panic!("read {}: {error}", metallib.display()));
    let needle = b"steel_gemm_fused_nax";
    if !bytes.windows(needle.len()).any(|window| window == needle) {
        panic!(
            "{} has no NAX kernels although MACOSX_DEPLOYMENT_TARGET is {target}. \
             MLX needs the macOS 26.2 SDK or newer to build them.",
            metallib.display()
        );
    }
}

/// The app's bundling script looks for `mlx.metallib` under `OUT_DIR/lib`.
#[cfg(feature = "mlx")]
fn expose_metallib_in_out_dir(dst: &std::path::Path) {
    let source = dst.join("lib").join("mlx.metallib");
    if !source.exists() {
        return;
    }
    let out_lib = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("lib");
    std::fs::create_dir_all(&out_lib).expect("create OUT_DIR/lib");
    let target = out_lib.join("mlx.metallib");
    let _ = std::fs::remove_file(&target);
    if std::fs::hard_link(&source, &target).is_err() {
        std::fs::copy(&source, &target).expect("copy mlx.metallib into OUT_DIR");
    }
}

/// A CMake build directory outside Cargo's `OUT_DIR`, so `cargo clean`, a new
/// toolchain, or a profile tweak reuses the MLX build incrementally instead of
/// cloning and compiling MLX again. One directory per setting that changes the
/// compiled objects.
#[cfg(feature = "mlx")]
fn persistent_mlx_build_dir() -> Option<std::path::PathBuf> {
    println!("cargo:rerun-if-env-changed=QWEN3_ASR_MLX_BUILD_DIR");
    let root = std::env::var_os("QWEN3_ASR_MLX_BUILD_DIR")?;
    let env = |key: &str| std::env::var(key).unwrap_or_default();
    let key = format!(
        "{}-opt{}-debug{}-macos{}",
        env("TARGET"),
        env("OPT_LEVEL"),
        env("DEBUG"),
        env("MACOSX_DEPLOYMENT_TARGET"),
    );
    Some(std::path::PathBuf::from(root).join(key))
}
