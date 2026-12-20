# Runtime switches

Every game made with `aengine::run` understands these, without any code.

| variable / flag | effect |
|---|---|
| `--gpu`, `--term`, `AE_BACKEND=gpu\|term` | choose the backend |
| `AE_FONT=…` | `default`, `default:20`, `8x8`, `6x8`, `4x6`, `my.ttf:18`, `cp437_sheet.png`, plus optional `@WxH` cell size |
| `AE_HEADLESS=N` | run N frames with no output (fixed time step) and print the last frame as text |
| `AE_KEYS="5:Right 9:+w 40:-w 60:shot"` | scripted input on given frames, any backend: a tap, `+`/`-` to hold and let go, `shot` to save that frame (at `AE_SNAPSHOT`, numbered) |
| `AE_FIXED_STEP=1` | every frame advances one frame's time however long it took: smooth recordings with `AE_KEYS` shots |
| `AE_SNAPSHOT=out.png` | save the last frame as a PNG when the program ends |
| `AE_EXIT_AFTER=N` | quit after N frames (smoke tests) |
| `AE_PROFILE=1` | start with the profiler shown, and print a summary when the program ends |
| `AE_COLOR=truecolor\|256` | terminal colour mode |
| `AE_ASSETS=dir` | where `asset_path!` finds the game's files |
| `AE_AUDIO=off` | no sound device |
| `AE_NO_GAMEPAD=1` | don't look for gamepads |
| `AE_APP_ID=name` | the window's app id (Wayland) or class (X11), for window manager rules |

Keys: F3 shows the profiler; Ctrl + wheel or Ctrl + `=` `-` `0` zooms the
font in the GPU window.
