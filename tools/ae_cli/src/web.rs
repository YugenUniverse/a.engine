//! `ae web`: a game as a web page (WebAssembly; WebGPU, else WebGL2).
//!
//! Builds the game for `wasm32-unknown-unknown`, binds it to JavaScript
//! with `wasm-bindgen` and writes `<out>/<name>-web/` with an
//! `index.html` that runs it full-page. Serve the folder over HTTP (a
//! browser won't run WebAssembly from a `file://` page).

use std::path::{Path, PathBuf};
use std::process::Command;

pub const HELP: &str = "\
ae web <name> [options]          a game as a web page

  --example       <name> is an example (default: a binary of the package)
  --assets DIR    the assets folder (default: ./assets), loaded by the
                  page before the game starts
  --out DIR       where to put the page (default: ./dist)
  --serve [PORT]  then serve it on http://localhost:PORT (default 8000)
  Needs: rustup target add wasm32-unknown-unknown; cargo install
  wasm-bindgen-cli (the version in Cargo.lock).
";

const TARGET: &str = "wasm32-unknown-unknown";

pub fn web(args: &[String]) -> Result<(), String> {
    let mut name = None;
    let mut example = false;
    let mut out = PathBuf::from("dist");
    let mut assets = PathBuf::from("assets");
    let mut serve: Option<u16> = None;
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--example" => example = true,
            "--out" => out = it.next().ok_or("--out needs a value")?.into(),
            "--assets" => assets = it.next().ok_or("--assets needs a value")?.into(),
            "--serve" => {
                let port = it.peek().and_then(|p| p.parse().ok());
                if port.is_some() {
                    it.next();
                }
                serve = Some(port.unwrap_or(8000));
            }
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{HELP}")),
            s if name.is_none() => name = Some(s.to_string()),
            s => return Err(format!("one game at a time ({s:?})")),
        }
    }
    let name = name.ok_or(format!("which game?\n\n{HELP}"))?;
    let wasm = build(&name, example)?;
    let dir = out.join(format!("{name}-web"));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    bind(&wasm, &dir)?;
    if assets.is_dir() {
        let bundle = bundle(&assets)?;
        std::fs::write(dir.join("assets.pack"), bundle).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(dir.join("index.html"), page(&name)).map_err(|e| format!("{}: {e}", dir.display()))?;
    println!("{}", dir.display());
    if let Some(port) = serve {
        println!("http://localhost:{port}/");
        let status = Command::new("python3")
            .args(["-m", "http.server", &port.to_string(), "--bind", "127.0.0.1"])
            .current_dir(&dir)
            .status()
            .map_err(|e| format!("python3 (to serve the page): {e}"))?;
        if !status.success() {
            return Err(format!("the server stopped ({status})"));
        }
    }
    Ok(())
}

/// Build the game for the browser (the `dist` profile); its `.wasm`.
fn build(name: &str, example: bool) -> Result<PathBuf, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or("cargo".into());
    let status = Command::new(&cargo)
        // (Full stripping drops the section that says which WebAssembly
        // features the module uses, which wasm-bindgen reads.)
        .env("CARGO_PROFILE_DIST_STRIP", "debuginfo")
        .args(["build", "--profile", "dist", "--target", TARGET, if example { "--example" } else { "--bin" }, name])
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build failed ({status}); is the target installed? rustup target add {TARGET}"));
    }
    let mut path = crate::pack::target_dir()?;
    path.push(TARGET);
    path.push("dist");
    if example {
        path.push("examples");
    }
    path.push(format!("{name}.wasm"));
    Ok(path)
}

/// Every file under `assets` in one, for the page to fetch at once: a
/// count, then for each file its name (`assets/...`, the key the game reads
/// it by: `ae_core::files`) and bytes, each after its length (u32, little
/// endian).
pub fn bundle(assets: &Path) -> Result<Vec<u8>, String> {
    let names = file_list(assets, assets)?;
    let mut out = Vec::new();
    out.extend((names.len() as u32).to_le_bytes());
    for rel in &names {
        let bytes = std::fs::read(assets.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        // (Whatever the folder is called here, the game asks for `assets/`.)
        let name = format!("assets/{rel}");
        for part in [name.as_bytes(), &bytes] {
            out.extend((part.len() as u32).to_le_bytes());
            out.extend(part);
        }
    }
    Ok(out)
}

/// The files under `folder`, as paths from `root` with `/`.
fn file_list(root: &Path, folder: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut dirs = vec![folder.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.is_dir() {
                dirs.push(p);
            } else if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// `wasm-bindgen` the module into `dir` (as `game.js` + `game_bg.wasm`).
fn bind(wasm: &Path, dir: &Path) -> Result<(), String> {
    let status = Command::new("wasm-bindgen")
        .args(["--target", "web", "--no-typescript", "--out-name", "game", "--out-dir"])
        .arg(dir)
        .arg(wasm)
        .status()
        .map_err(|e| format!("wasm-bindgen: {e} (cargo install wasm-bindgen-cli)"))?;
    if !status.success() {
        return Err(format!("wasm-bindgen failed ({status})"));
    }
    Ok(())
}

/// The page: the game's canvas over the whole window, black around it.
pub fn page(name: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name}</title>
<style>
  html, body {{ margin: 0; height: 100%; background: #000; overflow: hidden; }}
  canvas {{ display: block; width: 100vw; height: 100vh; outline: none; }}
  #note {{ position: fixed; inset: 0; display: grid; place-items: center; color: #8a8; font: 16px monospace; }}
</style>
</head>
<body>
<div id="note">loading…</div>
<script type="module">
  import init from "./game.js";
  const note = document.getElementById("note");
  addEventListener("error", (e) => {{ note.textContent = "error: " + e.message; }});
  // The game's files, fetched in one before it starts (it reads them from
  // here): a count, then names and bytes, each after its u32 length.
  const files = new Map();
  const pack = await fetch("assets.pack").then((r) => (r.ok ? r.arrayBuffer() : null), () => null);
  if (pack) {{
    const view = new DataView(pack);
    const text = new TextDecoder();
    let at = 4;
    const part = () => {{
      const n = view.getUint32(at, true);
      const bytes = new Uint8Array(pack, at + 4, n);
      at += 4 + n;
      return bytes;
    }};
    for (let k = view.getUint32(0, true); k > 0; k--) {{
      const name = text.decode(part());
      files.set(name, part());
    }}
  }}
  globalThis.__ae_files = files;
  try {{
    await init(); // runs `main`; the page then drives the game's frames
    note.remove();
  }} catch (e) {{
    note.textContent = "error: " + e;
    throw e;
  }}
  document.querySelector("canvas")?.focus();
</script>
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bundle_holds_every_file_by_its_asset_path() {
        let d = std::env::temp_dir().join(format!("ae_web_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("assets/art")).unwrap();
        std::fs::write(d.join("assets/art/a.aeg"), b"AEG").unwrap();
        std::fs::write(d.join("assets/b.txt"), b"hi").unwrap();
        let b = super::bundle(&d.join("assets")).unwrap();
        let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        let mut at = 4;
        let mut files = Vec::new();
        for _ in 0..u32_at(0) {
            let n = u32_at(at);
            let name = String::from_utf8(b[at + 4..at + 4 + n].to_vec()).unwrap();
            at += 4 + n;
            let n = u32_at(at);
            files.push((name, b[at + 4..at + 4 + n].to_vec()));
            at += 4 + n;
        }
        assert_eq!(at, b.len());
        assert_eq!(files, [("assets/art/a.aeg".into(), b"AEG".to_vec()), ("assets/b.txt".into(), b"hi".to_vec())]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
