**Lanterns** is a small third-person game drawn entirely in letters, made with [a.engine](https://github.com/YugenUniverse/a.engine). Three nights ago the meadow's lanterns went out. Wren keeps the last fire on the hill; something in the fog put the rest out.

## Download

| System | File | Run |
|---|---|---|
| Linux (x86-64) | `lanterns-linux.tar.gz` | unpack, then `./lanterns` |
| Windows (x86-64) | `lanterns-windows.zip` | unzip, then `lanterns.exe` |
| macOS (Apple silicon) | `lanterns-macos.tar.gz` | unpack, then open `Lanterns.app` |

On Linux and Windows, keep the `assets` folder next to the game (on macOS it is inside the app).

- **macOS:** the app isn't signed. The first time, right-click `Lanterns.app` and choose **Open**, or run `xattr -dr com.apple.quarantine Lanterns.app`.
- **Linux:** needs Vulkan or OpenGL 3.3 drivers (Mesa is fine).
- **Graphics:** integrated GPUs work (it is developed on an Intel UHD 620). The resolution adapts on its own to keep it smooth; if it still runs slowly, turn grass or bloom down in the settings.

## Controls

| | Keyboard and mouse | Gamepad |
|---|---|---|
| Walk | `W A S D` or the arrows | left stick |
| Look | `Z` / `X`, drag with the mouse | right stick |
| Zoom | mouse wheel | bumpers |
| Talk | `T` or `Enter` | B / circle |
| Swing the lantern | `E` or right click | X / square |
| Jump | `Space` | A / cross |
| Journal | `J` | select |
| Change view | `V` | right stick click |
| Menu | `Esc` | start |

Keys can be rebound from the menu (**controls**). English and French.
