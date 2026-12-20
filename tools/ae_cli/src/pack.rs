//! `ae pack`: a game, its assets and their licenses in one folder to ship.
//!
//! Linux and Windows: `<out>/<name>-<platform>/` with the executable and
//! `assets/` beside it. macOS: `<out>/<name>-macos/<Name>.app` with the
//! executable in `Contents/MacOS` and `assets/` in `Contents/Resources`.
//! Games find the folder with `aengine::asset_path!`.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const HELP: &str = "\
ae pack <name> [options]         a game + its assets, ready to ship

  --example       <name> is an example (default: a binary of the package)
  --name N        ship it as N (folder, executable, app; default: <name>)
  --target T      a Rust target (default: this machine), e.g.
                  x86_64-pc-windows-gnu, aarch64-apple-darwin
  --bin FILE      an already built executable (no cargo build)
  --assets DIR    the assets folder (default: ./assets)
  --out DIR       where to put the package (default: ./dist)
  --archive       also a .zip (Windows) or .tar.gz (Linux, macOS)
  --console       Windows: keep the console window (a packaged game is
                  a windowed program otherwise; started from a terminal
                  it still writes there)
";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Platform {
    Linux,
    Windows,
    MacOs,
}

impl Platform {
    /// The platform a Rust target triple builds for (None: this machine).
    pub fn of(target: Option<&str>) -> Self {
        let t = target.unwrap_or(std::env::consts::OS);
        if t.contains("windows") {
            Platform::Windows
        } else if t.contains("apple") || t.contains("darwin") || t == "macos" {
            Platform::MacOs
        } else {
            Platform::Linux
        }
    }

    fn name(self) -> &'static str {
        match self {
            Platform::Linux => "linux",
            Platform::Windows => "windows",
            Platform::MacOs => "macos",
        }
    }

    fn exe(self, name: &str) -> String {
        if self == Platform::Windows { format!("{name}.exe") } else { name.to_string() }
    }
}

pub fn pack(args: &[String]) -> Result<(), String> {
    let mut name = None;
    let mut example = false;
    let mut target: Option<String> = None;
    let mut bin: Option<PathBuf> = None;
    let mut assets = PathBuf::from("assets");
    let mut out = PathBuf::from("dist");
    let mut archive = false;
    let mut console = false;
    let mut ship: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--example" => example = true,
            "--target" => target = Some(value()?),
            "--bin" => bin = Some(value()?.into()),
            "--assets" => assets = value()?.into(),
            "--out" => out = value()?.into(),
            "--archive" => archive = true,
            "--console" => console = true,
            "--name" => ship = Some(value()?),
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{HELP}")),
            s if name.is_none() => name = Some(s.to_string()),
            s => return Err(format!("one game at a time ({s:?})")),
        }
    }
    let name = name.ok_or(format!("which game?\n\n{HELP}"))?;
    let platform = Platform::of(target.as_deref());
    let bin = match bin {
        Some(b) => b,
        None => build(&name, example, target.as_deref(), platform)?,
    };
    let name = ship.unwrap_or(name);
    let assets = assets.is_dir().then_some(assets.as_path());
    let dir = layout(&name, platform, &bin, assets, &out)?;
    if platform == Platform::Windows && !console {
        let exe = dir.join(platform.exe(&name));
        let mut bytes = std::fs::read(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
        windowed(&mut bytes).map_err(|e| format!("{}: {e}", exe.display()))?;
        std::fs::write(&exe, bytes).map_err(|e| format!("{}: {e}", exe.display()))?;
    }
    println!("{}", dir.display());
    if archive {
        let file = compress(&dir, platform)?;
        println!("{}", file.display());
    }
    Ok(())
}

/// Build the game (the `dist` profile: release, stripped); its executable.
fn build(name: &str, example: bool, target: Option<&str>, platform: Platform) -> Result<PathBuf, String> {
    let mut cmd = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()));
    cmd.args(["build", "--profile", "dist", if example { "--example" } else { "--bin" }, name]);
    if let Some(t) = target {
        cmd.args(["--target", t]);
    }
    let status = cmd.status().map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build failed ({status})"));
    }
    let mut path = target_dir()?;
    if let Some(t) = target {
        path.push(t);
    }
    path.push("dist");
    if example {
        path.push("examples");
    }
    path.push(platform.exe(name));
    Ok(path)
}

/// The workspace's target folder (`cargo metadata`).
pub(crate) fn target_dir() -> Result<PathBuf, String> {
    let out = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()))
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let key = "\"target_directory\":\"";
    let start = text.find(key).ok_or("cargo metadata: no target_directory")? + key.len();
    let end = text[start..].find('"').ok_or("cargo metadata: bad target_directory")? + start;
    Ok(PathBuf::from(text[start..end].replace("\\\\", "\\")))
}

/// Lay out the package under `out`; its folder.
pub fn layout(
    name: &str,
    platform: Platform,
    bin: &Path,
    assets: Option<&Path>,
    out: &Path,
) -> Result<PathBuf, String> {
    if !bin.is_file() {
        return Err(format!("{}: no such executable", bin.display()));
    }
    let dir = out.join(format!("{name}-{}", platform.name()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let (exe_dir, res_dir) = match platform {
        Platform::MacOs => {
            let app = dir.join(format!("{}.app/Contents", title(name)));
            write(&app.join("Info.plist"), &info_plist(name))?;
            (app.join("MacOS"), app.join("Resources"))
        }
        _ => (dir.clone(), dir.clone()),
    };
    let exe = exe_dir.join(platform.exe(name));
    mkdir(&exe_dir)?;
    std::fs::copy(bin, &exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    if let Some(a) = assets {
        copy_dir(a, &res_dir.join("assets"))?;
    }
    write(&dir.join("README.txt"), &readme(name, platform))?;
    Ok(dir)
}

/// "night_garden" → "Night Garden".
fn title(name: &str) -> String {
    name.split(['_', '-'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn info_plist(name: &str) -> String {
    let id: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>{title}</string>
    <key>CFBundleDisplayName</key><string>{title}</string>
    <key>CFBundleExecutable</key><string>{name}</string>
    <key>CFBundleIdentifier</key><string>game.aengine.{id}</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>CFBundleShortVersionString</key><string>1.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#,
        title = title(name)
    )
}

fn readme(name: &str, platform: Platform) -> String {
    let run = match platform {
        Platform::Linux => format!("./{name}"),
        Platform::Windows => format!("{name}.exe"),
        Platform::MacOs => format!("open \"{}.app\"", title(name)),
    };
    format!(
        "{title}\n\nRun: {run}\nIn a terminal instead of a window: add --term.\n\n\
         Made with a.engine. The licenses of the bundled fonts and sounds are in\n\
         assets/ next to them.\n",
        title = title(name)
    )
}

fn mkdir(p: &Path) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))
}

fn write(p: &Path, text: &str) -> Result<(), String> {
    mkdir(p.parent().unwrap_or(Path::new(".")))?;
    std::fs::write(p, text).map_err(|e| format!("{}: {e}", p.display()))
}

pub(crate) fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    mkdir(to)?;
    for e in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// Marks a Windows executable as a windowed program (the PE header's
/// subsystem: 2, GUI, in place of 3, console), as
/// `#![windows_subsystem = "windows"]` would: no console window opens
/// beside the game.
pub fn windowed(exe: &mut [u8]) -> Result<(), String> {
    let at = |i: usize, n: usize| exe.get(i..i + n).ok_or("not a Windows executable (too short)");
    if at(0, 2)? != b"MZ" {
        return Err("not a Windows executable (no MZ)".into());
    }
    let pe = u32::from_le_bytes(at(0x3c, 4)?.try_into().unwrap()) as usize;
    if at(pe, 4)? != b"PE\0\0" {
        return Err("not a Windows executable (no PE header)".into());
    }
    // The optional header follows the 20-byte file header; its subsystem
    // field is at 68 in both PE32 and PE32+.
    let opt = pe + 24;
    if !matches!(u16::from_le_bytes(at(opt, 2)?.try_into().unwrap()), 0x10b | 0x20b) {
        return Err("unknown PE optional header".into());
    }
    let sub = opt + 68;
    match u16::from_le_bytes(at(sub, 2)?.try_into().unwrap()) {
        2 | 3 => {
            exe[sub..sub + 2].copy_from_slice(&2u16.to_le_bytes());
            Ok(())
        }
        n => Err(format!("unexpected PE subsystem {n}")),
    }
}

/// `dir` as a `.zip` at `file`, its entries under `dir`'s own name.
/// Written here (deflated) rather than by a `zip` program, which
/// Windows doesn't have.
pub fn zip_dir(dir: &Path, file: &Path) -> Result<(), String> {
    use std::io::Write;
    let base = dir.file_name().ok_or("no folder name")?.to_string_lossy().into_owned();
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                files.push(p);
            }
        }
    }
    files.sort();
    let big = |n: usize| u32::try_from(n).map_err(|_| "over 4 GB: too big for a plain .zip".to_string());
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for f in &files {
        let rel = f.strip_prefix(dir).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
        let name = format!("{base}/{rel}");
        let data = std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
        let mut crc = flate2::Crc::new();
        crc.update(&data);
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(&data).map_err(|e| e.to_string())?;
        let packed = z.finish().map_err(|e| e.to_string())?;
        let offset = big(out.len())?;
        // Version 2.0, UTF-8 names, deflate, 1980-01-01 00:00.
        let common = |h: &mut Vec<u8>| -> Result<(), String> {
            for v in [20u16, 0x0800, 8, 0, 0x21] {
                h.extend(v.to_le_bytes());
            }
            for v in [crc.sum(), big(packed.len())?, big(data.len())?] {
                h.extend(v.to_le_bytes());
            }
            h.extend((name.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes()); // no extra field
            Ok(())
        };
        out.extend(0x0403_4b50u32.to_le_bytes());
        common(&mut out)?;
        out.extend(name.as_bytes());
        out.extend(&packed);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes()); // made by
        common(&mut central)?;
        for v in [0u16, 0, 0] {
            central.extend(v.to_le_bytes()); // comment, disk, internal attributes
        }
        central.extend(0u32.to_le_bytes()); // external attributes
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let count = u16::try_from(files.len()).map_err(|_| "over 65535 files: too many for a plain .zip")?;
    let at = big(out.len())?;
    let size = big(central.len())?;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    for v in [0u16, 0, count, count] {
        out.extend(v.to_le_bytes());
    }
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend(0u16.to_le_bytes()); // no comment
    let mut f = std::fs::File::create(file).map_err(|e| format!("{}: {e}", file.display()))?;
    f.write_all(&out).map_err(|e| format!("{}: {e}", file.display()))
}

/// The package folder as one file beside it.
fn compress(dir: &Path, platform: Platform) -> Result<PathBuf, String> {
    let parent = dir.parent().unwrap_or(Path::new("."));
    let base = dir.file_name().ok_or("no folder name")?.to_string_lossy().into_owned();
    if platform == Platform::Windows {
        let file = parent.join(format!("{base}.zip"));
        zip_dir(dir, &file)?;
        return Ok(file);
    }
    let file = parent.join(format!("{base}.tar.gz"));
    let mut cmd = Command::new("tar");
    cmd.args(["-czf", &format!("{base}.tar.gz"), &base]);
    let _ = std::fs::remove_file(&file);
    let status = cmd.current_dir(parent).status().map_err(|e| format!("{:?}: {e}", cmd.get_program()))?;
    if !status.success() {
        return Err(format!("{:?} failed ({status})", cmd.get_program()));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ae_pack_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("assets/sounds")).unwrap();
        std::fs::write(d.join("game"), b"exe").unwrap();
        std::fs::write(d.join("assets/sounds/a.ogg"), b"ogg").unwrap();
        d
    }

    #[test]
    fn platforms_from_targets() {
        assert_eq!(Platform::of(Some("x86_64-pc-windows-gnu")), Platform::Windows);
        assert_eq!(Platform::of(Some("aarch64-apple-darwin")), Platform::MacOs);
        assert_eq!(Platform::of(Some("x86_64-unknown-linux-gnu")), Platform::Linux);
        assert_eq!(title("night_garden"), "Night Garden");
    }

    #[test]
    fn assets_sit_where_the_game_looks() {
        let d = scratch("layout");
        let out = d.join("dist");
        for (p, exe, assets) in [
            (Platform::Linux, "night_garden-linux/night_garden", "night_garden-linux/assets"),
            (Platform::Windows, "night_garden-windows/night_garden.exe", "night_garden-windows/assets"),
            (
                Platform::MacOs,
                "night_garden-macos/Night Garden.app/Contents/MacOS/night_garden",
                "night_garden-macos/Night Garden.app/Contents/Resources/assets",
            ),
        ] {
            let dir = layout("night_garden", p, &d.join("game"), Some(&d.join("assets")), &out).unwrap();
            assert!(out.join(exe).is_file(), "{p:?}");
            assert_eq!(std::fs::read(out.join(assets).join("sounds/a.ogg")).unwrap(), b"ogg");
            assert!(dir.join("README.txt").is_file());
            // The executable's folder + what `asset_path!` tries.
            let exe_dir = out.join(exe).parent().unwrap().to_path_buf();
            let found = [exe_dir.join("assets"), exe_dir.join("../Resources/assets")].into_iter().any(|a| a.is_dir());
            assert!(found, "{p:?}");
        }
        let plist =
            std::fs::read_to_string(out.join("night_garden-macos/Night Garden.app/Contents/Info.plist")).unwrap();
        assert!(plist.contains("<string>night_garden</string>"));
        // Packing again replaces the old package.
        layout("night_garden", Platform::Linux, &d.join("game"), None, &out).unwrap();
        assert!(!out.join("night_garden-linux/assets").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// A minimal PE header: the subsystem field flips from console to
    /// windowed; anything else is refused untouched.
    #[test]
    fn windows_executables_become_windowed_programs() {
        let mut pe = vec![0u8; 0x200];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
        pe[0x98 + 68..0x98 + 70].copy_from_slice(&3u16.to_le_bytes());
        windowed(&mut pe).unwrap();
        assert_eq!(&pe[0x98 + 68..0x98 + 70], &2u16.to_le_bytes());
        assert!(windowed(&mut b"#!/bin/sh".to_vec()).is_err());
        assert!(windowed(&mut b"MZ".to_vec()).is_err());
        // A real one, if the Windows examples are built.
        let real =
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/x86_64-pc-windows-gnu/release/examples/hello.exe");
        if let Ok(mut exe) = std::fs::read(real) {
            let before = exe.clone();
            windowed(&mut exe).unwrap();
            let changed: Vec<usize> = (0..exe.len()).filter(|&i| exe[i] != before[i]).collect();
            assert_eq!(changed.len(), 1, "only the subsystem's low byte");
            assert_eq!((before[changed[0]], exe[changed[0]]), (3, 2));
        }
    }

    /// The `.zip` opens in other tools' readers, every file whole.
    #[test]
    fn zips_open_elsewhere() {
        let d = scratch("zip");
        let pkg = d.join("game-windows");
        std::fs::create_dir_all(pkg.join("assets/art")).unwrap();
        std::fs::write(pkg.join("game.exe"), vec![7u8; 100_000]).unwrap();
        std::fs::write(pkg.join("assets/art/ünï.txt"), "text ".repeat(500)).unwrap();
        std::fs::write(pkg.join("empty"), b"").unwrap();
        let zip = d.join("game-windows.zip");
        zip_dir(&pkg, &zip).unwrap();
        assert!(std::fs::metadata(&zip).unwrap().len() < 20_000, "deflated");
        let check = r#"
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
assert z.testzip() is None
names = sorted(z.namelist())
assert names == ["game-windows/assets/art/ünï.txt", "game-windows/empty", "game-windows/game.exe"], names
assert z.read("game-windows/game.exe") == bytes([7]) * 100000
assert z.read("game-windows/assets/art/ünï.txt") == b"text " * 500
"#;
        match Command::new("python3").args(["-I", "-c", check]).arg(&zip).status() {
            Ok(s) => assert!(s.success(), "python's zipfile refused it"),
            Err(_) => eprintln!("(no python3: zip not checked by another reader)"),
        }
        if let Ok(o) = Command::new("unzip").arg("-t").arg(&zip).output() {
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
