use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

// Fingerprint executable sources and fixture inputs independently of the
// handoff and evidence documents written after verification.
fn collect(root: &Path, path: &Path, paths: &mut Vec<String>) {
    let file = root.join(path);
    assert!(!file.is_symlink(), "unexpected symlink in build inputs");
    if file.is_dir() {
        for entry in fs::read_dir(file).expect("source directory") {
            let name = entry.expect("source entry").file_name();
            if name == "target" || name == "__pycache__" || name == ".git" {
                continue;
            }
            collect(root, &path.join(name), paths)
        }
    } else if matches!(
        path.extension().and_then(|e| e.to_str()),
        Some(
            "rs" | "sql"
                | "toml"
                | "lock"
                | "json"
                | "tsv"
                | "sse"
                | "py"
                | "sh"
                | "txt"
                | "md"
                | "yaml"
                | "yml"
                | "rhai"
        )
    ) || path == Path::new("LICENSE")
    {
        paths.push(path.to_str().expect("UTF-8 source path").replace('\\', "/"))
    }
}
fn main() {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("..");
    let mut paths = vec![];
    for name in [
        ".cargo/config.toml",
        "Cargo.toml",
        "Cargo.lock",
        "LICENSE",
        "research/models-dev-LICENSE.txt",
        "research/providers.md",
        "acp",
        "agent-mcp",
        "agents",
        "cli",
        "contract",
        "embedded",
        "engine",
        "flow",
        "mcp",
        "media",
        "native",
        "packages",
        "providers",
        "store",
        "sim",
        "examples",
    ] {
        // Include additions during development, including newly added cases.
        println!("cargo:rerun-if-changed=../{name}");
        collect(&root, Path::new(name), &mut paths);
    }
    paths.sort();
    let mut source = Sha256::new();
    for p in paths {
        let content = fs::read(root.join(&p)).expect("source input");
        source.update(p.as_bytes());
        source.update([0]);
        source.update(Sha256::digest(content));
    }
    println!("cargo:rustc-env=SOURCE_SHA256={:x}", source.finalize());
    println!(
        "cargo:rustc-env=BUILD_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
    println!(
        "cargo:rustc-env=BUILD_PROFILE={}",
        std::env::var("PROFILE").unwrap()
    );
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/refs/heads");
    println!("cargo:rerun-if-changed=../.git/index");
    let revision = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|r| r.status.success())
        .and_then(|r| String::from_utf8(r.stdout).ok())
        .unwrap_or_else(|| "unversioned".into());
    println!("cargo:rustc-env=BASE_REVISION={}", revision.trim());
}
