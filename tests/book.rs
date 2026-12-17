//! The book's code is the examples' code: every Rust block in
//! `docs/book/src` marked `<!-- from: path -->` must appear in that file
//! (spacing aside; a crate's doc examples count, without their `//!`), and every chapter in `SUMMARY.md` must exist. The
//! tutorial steps themselves must run (`tutorial_steps_run`).

use std::path::{Path, PathBuf};

const BOOK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/book/src");

/// Lines with their leading and trailing spaces gone, blank ones dropped.
fn squash(text: &str) -> Vec<String> {
    text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

/// A source file's lines as code, and as its doc comments' examples
/// (`//! ` and `/// ` taken off), for blocks quoted from either.
fn readings(source: &str) -> [Vec<String>; 2] {
    let docs: String = source
        .lines()
        .map(|l| {
            let t = l.trim_start();
            t.strip_prefix("//!").or_else(|| t.strip_prefix("///")).unwrap_or(t)
        })
        .collect::<Vec<_>>()
        .join("\n");
    [squash(source), squash(&docs)]
}

fn chapters(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            chapters(&p, out);
        } else if p.extension().is_some_and(|e| e == "md") {
            out.push(p);
        }
    }
}

#[test]
fn quoted_code_matches_the_examples() {
    let mut files = Vec::new();
    chapters(Path::new(BOOK), &mut files);
    let mut checked = 0;
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let Some(src) = line.trim().strip_prefix("<!-- from: ").and_then(|l| l.strip_suffix(" -->")) else {
                continue;
            };
            assert_eq!(lines.next().map(str::trim), Some("```rust"), "{}: a code block after {line}", file.display());
            let block: Vec<&str> = lines.by_ref().take_while(|l| l.trim() != "```").collect();
            let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(src))
                .unwrap_or_else(|e| panic!("{}: {src}: {e}", file.display()));
            let want = squash(&block.join("\n"));
            let found =
                readings(&source).iter().any(|have| have.windows(want.len().max(1)).any(|w| w == want.as_slice()));
            assert!(found, "{}: this block is not in {src}:\n{}", file.display(), block.join("\n"));
            checked += 1;
        }
    }
    assert!(checked >= 15, "only {checked} quoted blocks found");
}

#[test]
fn every_chapter_in_the_summary_exists() {
    let summary = std::fs::read_to_string(Path::new(BOOK).join("SUMMARY.md")).unwrap();
    for part in summary.split("](").skip(1) {
        let link = &part[..part.find(')').unwrap()];
        assert!(Path::new(BOOK).join(link).is_file(), "SUMMARY.md: {link} is missing");
    }
}

/// Each tutorial step runs: a few frames headless with keys pressed.
#[test]
fn tutorial_steps_run() {
    // The examples sit in `<profile>/examples`, some folders above this test.
    let me = std::env::current_exe().unwrap();
    let exe_dir = me
        .ancestors()
        .map(|d| d.join("examples"))
        .find(|d| d.join(format!("tutorial1{}", std::env::consts::EXE_SUFFIX)).is_file())
        .expect("the tutorial examples are built (cargo test builds them)");
    for n in 1..=5 {
        let exe = exe_dir.join(format!("tutorial{n}{}", std::env::consts::EXE_SUFFIX));
        let out = std::process::Command::new(&exe)
            .env("AE_HEADLESS", "8")
            .env("AE_KEYS", "2:Right 3:Down 4:Right 5:Left 6:Up")
            .env("AE_AUDIO", "off")
            .output()
            .unwrap_or_else(|e| panic!("{}: {e}", exe.display()));
        assert!(out.status.success(), "tutorial{n}: {}", String::from_utf8_lossy(&out.stderr));
        let screen = String::from_utf8_lossy(&out.stdout);
        assert!(screen.contains('@'), "tutorial{n} drew no @:\n{screen}");
    }
}
