//! Parity check against the real `ignore-walk` package from the npm CLI tree.
//!
//! The test is skipped when Node or the npm CLI checkout is not present, so the
//! crate still builds on a machine without npm.

use libnthignorewalk::{walk, WalkOpts};
use std::path::{Path, PathBuf};
use std::process::Command;

fn cli_root() -> PathBuf {
    if let Ok(dir) = std::env::var("NTH_NPM_CLI_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    // Nthsrc/libnthignorewalk -> Nthsrc -> IDE
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../cli-latest/cli-latest")
        .to_path_buf()
}

fn npm_package_path() -> Option<PathBuf> {
    let package = cli_root().join("node_modules/npm-packlist/node_modules/ignore-walk");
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
    let candidate = Path::new(&root).join("npm/node_modules/npm-packlist/node_modules/ignore-walk");
    candidate.exists().then_some(candidate)
}

fn node_walk(package: &Path, root: &Path) -> Option<Vec<String>> {
    let script = "const w=require(process.argv[1]);\
        w({path:process.argv[2],ignoreFiles:['.ignore']})\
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
            "ignore-walk failed: {}",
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
fn matches_real_ignore_walk() {
    let node_ok = Command::new("node").arg("--version").output().is_ok();
    let Some(package) = npm_package_path() else {
        if node_ok {
            eprintln!(
                "skipping parity test: no ignore-walk package from NTH_NPM_CLI_DIR or npm on PATH"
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
        ".ignore",
        "*.log\n!keep.log\n**/.git\nsub/secret.js\n",
    );
    write(root, "a.log", "x");
    write(root, "keep.log", "x");
    write(root, "sub/secret.js", "x");
    write(root, "sub/open.js", "x");
    write(root, "lib/index.js", "x");
    write(root, ".git/config", "x");
    write(root, "nested/.ignore", "tmp/\n*.bak\n");
    write(root, "nested/tmp/x.txt", "x");
    write(root, "nested/a.bak", "x");
    write(root, "nested/keep.txt", "x");
    std::fs::create_dir_all(root.join("empty")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("lib/index.js"), root.join("link.js")).unwrap();
    }

    let real = node_walk(&package, root).expect("node output");
    let ours = walk(&WalkOpts {
        path: root.to_path_buf(),
        ignore_files: vec![".ignore".to_string()],
        ..Default::default()
    })
    .unwrap();

    assert_eq!(ours, real);
}
