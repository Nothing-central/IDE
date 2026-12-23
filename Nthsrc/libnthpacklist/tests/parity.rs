//! Parity check against the real `npm-packlist` from the npm CLI tree.
//!
//! The test is skipped when Node or the npm CLI checkout is missing, and when
//! Node is older than the version `npm-packlist` declares, so the crate still
//! builds on a machine without npm.

use libnthpacklist::{pack_dir, WalkOptions};
use std::path::{Path, PathBuf};
use std::process::Command;

fn cli_root() -> PathBuf {
    if let Ok(dir) = std::env::var("NTH_NPM_CLI_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    // Nthsrc/libnthpacklist -> Nthsrc -> IDE
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../cli-latest/cli-latest")
        .to_path_buf()
}

fn npm_package_path() -> Option<PathBuf> {
    let package = cli_root().join("node_modules/npm-packlist");
    if package.exists() {
        return Some(package);
    }
    if std::env::var_os("NTH_NPM_CLI_DIR").is_some() {
        return None;
    }
    // Try the npm on PATH: `<npm root -g>/npm/node_modules/...`.
    let output = Command::new("npm").args(["root", "-g"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let candidate = Path::new(&root).join("npm/node_modules/npm-packlist");
    candidate.exists().then_some(candidate)
}

fn node_packlist(package: &Path, root: &Path) -> Option<Vec<String>> {
    let script = "const path=require('path');\
        const packlist=require(process.argv[1]);\
        const root=process.argv[2];\
        const tree={path:root,package:require(path.join(root,'package.json')),\
        edgesOut:new Map(),workspaces:null,isProjectRoot:true,isLink:false,target:null};\
        packlist(tree,{path:root})\
        .then(r=>console.log(JSON.stringify(r)))\
        .catch(e=>{console.error(e);process.exit(1)})";
    let output = Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(package)
        .arg(root)
        .output()
        .ok()?;
    if !output.status.success() {
        panic!(
            "npm-packlist failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

#[test]
fn matches_real_npm_packlist() {
    let node_ok = Command::new("node").arg("--version").output().is_ok();
    let Some(package) = npm_package_path() else {
        if node_ok {
            eprintln!(
                "skipping parity test: no npm-packlist package from NTH_NPM_CLI_DIR or npm on PATH"
            );
            return;
        }
        eprintln!("skipping parity test: node is missing (and no NTH_NPM_CLI_DIR/npm)");
        return;
    };
    if !node_ok {
        eprintln!("skipping parity test: node is missing");
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write(
        root,
        "package.json",
        r#"{"name":"fixture","version":"1.0.0","main":"index.js","bin":{"fixture":"cli.js"},"files":["lib","dist-*","./extra/"]}"#,
    );
    write(root, "index.js", "x");
    write(root, "cli.js", "x");
    write(root, "README.md", "# fixture\n");
    write(root, "LICENSE", "MIT\n");
    write(root, "lib/a.js", "x");
    write(root, "lib/nested/b.js", "x");
    write(root, "lib/ignored.js", "x");
    write(root, "dist-one/one.js", "x");
    write(root, "dist-two/two.js", "x");
    write(root, "extra/file.txt", "x");
    write(root, "other.js", "x");
    write(root, ".npmignore", "lib/ignored.js\nother.js\n");
    write(root, ".gitignore", "lib/a.js\n");
    write(root, ".npmrc", "//registry.npmjs.org/:_authToken=x\n");
    write(root, "package-lock.json", "{}");
    write(root, "node_modules/dep/index.js", "x");
    write(root, ".git/config", "x");
    write(root, ".DS_Store", "x");
    write(root, "debug.orig", "x");

    let mut real = node_packlist(&package, root).expect("node output");
    real.sort();
    let mut ours = pack_dir(root, &WalkOptions::default()).unwrap();
    ours.sort();

    assert_eq!(ours, real);
}
