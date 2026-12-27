use std::{env, process::Command};

fn main() {
    println!(
        "cargo:rustc-env=OVERVIEW_TARGET={}",
        env::var("TARGET").unwrap()
    );
    println!("cargo:rerun-if-env-changed=PR_OVERVIEW_LANGUAGES");
    for path in [
        "scripts/grammars.mjs",
        "src/parsing/grammar-catalog.mjs",
        "src/report/file-types.mjs",
        "src/report/preview.html",
        "package.json",
        "package-lock.json",
        "LICENSE",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!(
        "cargo:rerun-if-changed={}",
        env::var("PR_OVERVIEW_LANGUAGES").unwrap_or_else(|_| "languages.txt".into())
    );
    assert!(
        Command::new("node")
            .args(["scripts/grammars.mjs", "build"])
            .arg(env::var_os("OUT_DIR").unwrap())
            .status()
            .expect("Install Node.js for the asset build")
            .success(),
        "Grammar build failed. Run npm ci --ignore-scripts first."
    );
}
