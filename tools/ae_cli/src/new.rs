//! `ae new`: a game to start from, as its own Cargo project using this
//! engine.
//!
//! The templates are the book's own examples (`examples/tutorial`), so
//! they are built and tested with the engine and never fall behind it.

use std::path::{Path, PathBuf};

pub const HELP: &str = "\
ae new <name> [options]          a new game to start from

  --template T    grid (default): Delve, the book's finished roguelike
                  3d: a lit 3D scene in letters to build on
                  walk: a dungeon to walk in, the book's step 2
  --engine DIR    the a.engine folder (default: this one)
  --dir DIR       where to make it (default: ./<name>)
";

/// One starting point: its source, and what it says when made.
#[derive(Debug)]
struct Template {
    name: &'static str,
    source: &'static str,
    about: &'static str,
}

const TEMPLATES: [Template; 3] = [
    Template {
        name: "grid",
        source: include_str!("../../../examples/tutorial/step5.rs"),
        about: "Delve, a small roguelike: the book's tutorial, finished",
    },
    Template {
        name: "3d",
        source: include_str!("../../../examples/tutorial/scene3d.rs"),
        about: "a lit 3D scene in letters (see the book's \"Going 3D\")",
    },
    Template {
        name: "walk",
        source: include_str!("../../../examples/tutorial/step2.rs"),
        about: "a dungeon to walk in (the book's step 2)",
    },
];

pub fn new(args: &[String]) -> Result<(), String> {
    let mut name = None;
    let mut template = "grid".to_string();
    let mut engine = None;
    let mut dir = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |flag: &str| it.next().cloned().ok_or(format!("{flag} needs a value"));
        match a.as_str() {
            "--template" => template = val("--template")?,
            "--engine" => engine = Some(PathBuf::from(val("--engine")?)),
            "--dir" => dir = Some(PathBuf::from(val("--dir")?)),
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{HELP}")),
            s if name.is_none() => name = Some(s.to_string()),
            s => return Err(format!("one name only (got {s:?} too)")),
        }
    }
    let name = name.ok_or(format!("a name, please\n\n{HELP}"))?;
    let engine = match engine {
        Some(e) => e,
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    let engine = engine.canonicalize().map_err(|e| format!("{}: {e}", engine.display()))?;
    if !engine.join("crates/ae_core").is_dir() {
        return Err(format!("{} is not the a.engine folder (no crates/ae_core)", engine.display()));
    }
    let dir = dir.unwrap_or_else(|| PathBuf::from(&name));
    let t = make(&name, &template, &engine, &dir)?;
    println!("made {} ({})", dir.display(), t.about);
    println!("    cd {}", dir.display());
    println!("    cargo run --release");
    Ok(())
}

/// Write the project; it must not exist yet (nothing is overwritten).
fn make(name: &str, template: &str, engine: &Path, dir: &Path) -> Result<&'static Template, String> {
    let t = TEMPLATES.iter().find(|t| t.name == template).ok_or_else(|| {
        let names: Vec<_> = TEMPLATES.iter().map(|t| t.name).collect();
        format!("no template {template:?} (there are {})", names.join(", "))
    })?;
    let package = package_name(name)?;
    if dir.exists() {
        return Err(format!("{} is already there", dir.display()));
    }
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir.join("src")).map_err(io)?;
    std::fs::create_dir_all(dir.join("assets")).map_err(io)?;
    std::fs::write(dir.join("Cargo.toml"), manifest(&package, engine)).map_err(io)?;
    std::fs::write(dir.join("src/main.rs"), main_rs(name, t)).map_err(io)?;
    std::fs::write(dir.join(".gitignore"), "/target\n/dist\n").map_err(io)?;
    std::fs::write(
        dir.join("assets/README.md"),
        "The game's files: name them with `aengine::asset_path!(\"file\")`, \
         which finds this folder while you develop and in a packaged game \
         (`ae pack`).\n",
    )
    .map_err(io)?;
    // The engine's tested versions of every dependency, so the new game
    // builds with exactly what the engine was built with.
    if let Ok(lock) = std::fs::read_to_string(engine.join("Cargo.lock")) {
        std::fs::write(dir.join("Cargo.lock"), lock).map_err(io)?;
    }
    Ok(t)
}

/// A Cargo package name from the game's: lowercase, `-` and `_` kept,
/// other separators made `_`; it must start with a letter.
fn package_name(name: &str) -> Result<String, String> {
    let p: String = name
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '_' })
        .collect();
    if !p.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Err(format!("{name:?}: a game's name starts with a letter"));
    }
    Ok(p)
}

/// A path for a `Cargo.toml`: without Windows' `\\?\` prefix (which
/// `canonicalize` adds there, and Cargo can't take), and with `/` for
/// `\` (backslashes are escapes in a TOML string).
fn toml_path(path: &Path) -> String {
    let s = path.display().to_string();
    let s = match s.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => s.strip_prefix(r"\\?\").map_or(s.clone(), str::to_string),
    };
    s.replace('\\', "/")
}

fn manifest(package: &str, engine: &Path) -> String {
    let path = toml_path(engine);
    format!(
        r#"[package]
name = "{package}"
version = "0.1.0"
edition = "2024"

[dependencies]
aengine = {{ path = "{path}" }}

# The engine optimized even in debug builds: 3D and big maps are slow
# without it, and your own code still builds fast.
[profile.dev.package."*"]
opt-level = 3

# `ae pack` builds with this.
[profile.dist]
inherits = "release"
lto = "thin"
codegen-units = 1
strip = true
"#
    )
}

/// The template's source with its own header swapped for the game's.
fn main_rs(name: &str, t: &Template) -> String {
    let body: Vec<&str> = t.source.lines().skip_while(|l| l.starts_with("//!") || l.is_empty()).collect();
    format!(
        "//! {name}: started from a.engine's `{}` template, {}.\n//!\n//!     cargo run --release\n\n{}\n",
        t.name,
        t.about,
        body.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
    }

    #[test]
    fn windows_paths_suit_a_manifest() {
        let p = |s: &str| toml_path(Path::new(s));
        assert_eq!(p(r"\\?\C:\Users\me\a.engine"), "C:/Users/me/a.engine");
        assert_eq!(p(r"\\?\UNC\server\share\a.engine"), "//server/share/a.engine");
        assert_eq!(p(r"C:\games\a.engine"), "C:/games/a.engine");
        assert_eq!(p("/home/me/a.engine"), "/home/me/a.engine");
    }

    #[test]
    fn makes_a_project() {
        let tmp = std::env::temp_dir().join(format!("ae_new_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        for t in TEMPLATES.iter() {
            let dir = tmp.join(t.name);
            make("My Game", t.name, &engine(), &dir).unwrap();
            let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
            assert!(manifest.contains("name = \"my_game\""), "{manifest}");
            assert!(manifest.contains(&format!("aengine = {{ path = \"{}\" }}", toml_path(&engine()))), "{manifest}");
            let main = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
            assert!(main.starts_with("//! My Game: started from"), "{main}");
            assert!(main.contains("fn main()") && !main.contains("Tutorial step"), "{}", t.name);
            assert!(dir.join("assets/README.md").is_file() && dir.join(".gitignore").is_file());
            assert!(dir.join("Cargo.lock").is_file());
            // Nothing is overwritten.
            assert!(make("My Game", t.name, &engine(), &dir).unwrap_err().contains("already there"));
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn checks_names() {
        assert_eq!(package_name("Lantern Keeper").unwrap(), "lantern_keeper");
        assert_eq!(package_name("delve-2").unwrap(), "delve-2");
        assert!(package_name("2048").is_err());
        let tmp = std::env::temp_dir().join("ae_new_never_made");
        assert!(make("x", "nope", &engine(), &tmp).unwrap_err().contains("grid, 3d, walk"));
        assert!(!tmp.exists());
    }

    /// The made projects build (slow: a whole engine build of their own;
    /// `cargo test -p ae_cli -- --ignored new_builds`).
    #[test]
    #[ignore]
    fn new_builds() {
        let tmp = std::env::temp_dir().join(format!("ae_new_build_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let target = engine().join("target/ae_new");
        for t in TEMPLATES.iter() {
            let dir = tmp.join(t.name);
            make(&format!("game_{}", t.name), t.name, &engine(), &dir).unwrap();
            let ok = std::process::Command::new(env!("CARGO"))
                .args(["check", "--quiet"])
                .env("CARGO_TARGET_DIR", &target)
                .current_dir(&dir)
                .status()
                .unwrap()
                .success();
            assert!(ok, "template {} does not build", t.name);
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
