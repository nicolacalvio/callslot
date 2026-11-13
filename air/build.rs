use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.parent().unwrap().to_path_buf();
    let glue = manifest.join("vocoder.c");
    let dstar_glue = manifest.join("dstar_codec.c");
    let include = root.join("third_party").join("mbelib-neo").join("include");
    let archive = root
        .join("third_party")
        .join("mbelib-neo")
        .join("build")
        .join("libmbe-neo-static.a");
    let archive = ["libmbe-neo-static.a", "libmbe-neo.a"]
        .into_iter()
        .map(|name| {
            root.join("third_party")
                .join("mbelib-neo")
                .join("build")
                .join(name)
        })
        .find(|path| path.exists())
        .unwrap_or(archive);
    let unix = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows";
    let library_name = if unix {
        "libcallslot-vocoder.so"
    } else {
        "callslot-vocoder.dll"
    };
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let dll = out_dir.join(library_name);

    println!("cargo:rerun-if-changed={}", glue.display());
    println!("cargo:rerun-if-changed={}", dstar_glue.display());
    println!("cargo:rerun-if-changed={}", archive.display());
    println!("cargo:rerun-if-env-changed=CC");

    if !archive.exists() {
        panic!(
            "mbelib-neo static library is missing at {}.\nBuild it with cmake first.",
            archive.display()
        );
    }

    let compiler = std::env::var("CC")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let strawberry = PathBuf::from(r"C:\Strawberry\c\bin\gcc.exe");
            if strawberry.exists() {
                strawberry
            } else {
                PathBuf::from("gcc")
            }
        });

    let mut command = Command::new(&compiler);
    command.arg("-shared").arg("-O2");
    if unix {
        command.arg("-fPIC");
    } else {
        command.arg("-static-libgcc");
    }
    let output = command
        .arg("-DMBE_STATIC")
        .arg("-o")
        .arg(&dll)
        .arg(&glue)
        .arg(&dstar_glue)
        .arg("-I")
        .arg(&include)
        .arg(&archive)
        .arg("-lm")
        .output()
        .unwrap_or_else(|err| panic!("could not run {}: {err}", compiler.display()));

    if !output.status.success() {
        panic!(
            "{library_name} failed to link\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let export = manifest.join("target").join("vocoder");
    std::fs::create_dir_all(&export)
        .unwrap_or_else(|err| panic!("could not create {}: {err}", export.display()));
    std::fs::copy(&dll, export.join(library_name)).unwrap_or_else(|err| {
        panic!("could not copy the vocoder library: {err}");
    });

    let shown = dll.display().to_string().replace('\\', "/");
    println!("cargo:rustc-env=CS_VOCODER_DLL={shown}");
}
