//! Parity check against the real `ignore-walk` package from the npm CLI tree.
//!
//! The test is skipped when Node or the npm CLI checkout is not present, so the
//! crate still builds on a machine without npm.

use libnthignorewalk::{walk, WalkOpts};
use std::path::{Path, PathBuf};
use std::process::Command;

fn cli_root() -> PathBuf {
    if let Ok(dir) = std::env::var("NTH_NPM_CLI_DIR") {
        return PathBuf::from(dir);
    }
    // Nthsrc/libnthignorewalk -> Nthsrc -> IDE
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../cli-latest/cli-latest")
        .to_path_buf()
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
    let package = cli_root().join("node_modules/npm-packlist/node_modules/ignore-walk");
    if !package.exists() || Command::new("node").arg("--version").output().is_err() {
        eprintln!("skipping parity test: {} or node is missing", package.display());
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
