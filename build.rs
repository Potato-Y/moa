//! Links libghostty-vt, copies the runtime files next to the built program, and embeds the icon.

use std::{env, fs, path::Path, path::PathBuf};

const RUNTIME_FILES: [&str; 3] = [
    "ghostty-vt/bin/ghostty-vt.dll",
    "conpty/conpty.dll",
    "conpty/OpenConsole.exe",
];

fn main() {
    let vendor = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("vendor");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    // moa.exe lands in the profile folder, which holds the "build" folder that OUT_DIR is in.
    let profile_dir = out_dir
        .ancestors()
        .find(|dir| dir.ends_with("build"))
        .and_then(Path::parent)
        .expect("OUT_DIR is inside a build folder");

    for file in RUNTIME_FILES {
        let source = vendor.join(file);
        println!("cargo::rerun-if-changed={}", source.display());
        if !source.exists() {
            println!("cargo::error=missing {file}. Run scripts/setup.ps1 first.");
            return;
        }
        for dir in [profile_dir, &out_dir] {
            let target = dir.join(source.file_name().unwrap());
            // A running moa locks its copy, which is then already the right one.
            if let Err(error) = fs::copy(&source, &target)
                && !target.exists()
            {
                panic!("copy {} to {}: {error}", source.display(), target.display());
            }
        }
    }

    // Cargo puts search paths inside the target folder on PATH, so tests find the DLL there.
    println!("cargo::rustc-link-search=native={}", out_dir.display());
    println!(
        "cargo::rustc-link-arg={}",
        vendor.join("ghostty-vt/lib/ghostty-vt.lib").display()
    );
    println!("cargo::rerun-if-changed=assets");
    // Some MinGW builds link a manifest of their own, which would sit next to moa's in the
    // program. GCC looks for it in the -B folder first, and the linker accepts an empty script.
    fs::write(out_dir.join("default-manifest.o"), "/* empty */").unwrap();
    println!("cargo::rustc-link-arg-bins=-B{}", out_dir.display());
    embed_resource::compile_for("assets/moa.rc", ["moa"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
    // The samples show the icon too.
    println!("cargo::rustc-link-arg-examples=-B{}", out_dir.display());
    embed_resource::compile_for_examples("assets/moa.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
