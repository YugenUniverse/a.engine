//! Every engine loader reads through `ae_core::files`, the one reader
//! that also works in the browser (where the page holds the files in
//! memory). A loader that opens the disk itself works on a desktop and
//! fails only on the web, where no test here runs: so this looks for it.

use std::path::Path;

/// Calls that read a file straight from the disk.
const DIRECT: [&str; 5] =
    ["image::open(", "std::fs::read(", "std::fs::read_to_string(", "File::open(", "fs::read_to_string("];

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn loaders_read_through_ae_core_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates");
    let mut files = Vec::new();
    sources(&root, &mut files);
    let mut found = Vec::new();
    for f in files {
        // Test code may read the disk; `ae_core::files` itself is the reader.
        if f.components().any(|c| c.as_os_str() == "tests") || f.ends_with("ae_core/src/files.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&f).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap_or("");
        for (n, line) in code.lines().enumerate() {
            let line = line.trim_start();
            if !line.starts_with("//") && DIRECT.iter().any(|d| line.contains(d)) {
                found.push(format!("{}:{}: {line}", f.display(), n + 1));
            }
        }
    }
    assert!(found.is_empty(), "read through ae_core::files instead:\n{}", found.join("\n"));
}
