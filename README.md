# MacSlide

**An iPadOS-style "slide to power off" menu for Windows laptops — wrapped in a macOS-inspired frosted-glass panel.**

Instead of the plain Windows power flyout or a sudden shutdown, press **Ctrl + Alt + P** (or click the tray icon) and MacSlide blurs your live desktop, dims it, and floats a centred glass panel with two big iOS-style sliders:

- **slide to power off** — a graphite glass pill; drag the round power knob all the way to the right to shut down.
- **slide to restart** — an azure glass pill with a glowing blue knob; slide it to the right to restart.
- **✕** — a round close button (or just press **Esc**).

Release the knob early and it springs back, exactly like on an iPhone. Pass the threshold and the label switches to *"release to power off"*, the knob locks, and a spinner + *"Shutting down…"* appear while `shutdown.exe` is launched.

![MacSlide overlay](docs/preview.png)

| Mid-drag | Armed (release to power off) | Shutting down |
| --- | --- | --- |
| ![drag](docs/drag.png) | ![armed](docs/armed.png) | ![busy](docs/busy.png) |

---

## Install (from the internet, hosted on GitHub Releases)

The installer is a single PowerShell script that downloads `MacSlide.exe` from the latest GitHub release, installs it per-user into `%LOCALAPPDATA%\Programs\MacSlide` (no admin rights needed), adds Start Menu / Desktop shortcuts, registers it to start with Windows and launches it into the notification area.

**PowerShell one-liner:**

```powershell
irm https://github.com/1ucent/macslide/releases/latest/download/install.ps1 | iex
```

**Or double-click `install.cmd`** (downloadable from the release page or the repo root). It downloads `install.ps1` from the release and runs it:

```bat
curl -L -o MacSlide-install.cmd https://github.com/1ucent/macslide/releases/latest/download/install.cmd
MacSlide-install.cmd
```

**Or download the script and pass options:**

```powershell
# from a checkout / download
.\install.ps1                 # install latest, autostart on, launch
.\install.ps1 -Version v1.0.0 # pin a release tag
.\install.ps1 -NoAutostart    # don't add the HKCU Run entry
.\install.ps1 -NoDesktopShortcut -NoLaunch
.\install.ps1 -Repo somefork/macslide   # or set $env:MACSLIDE_REPO

.\install.ps1 -Uninstall      # remove app, shortcuts, startup entry and settings
```

`install.ps1` also copies itself to the install folder and writes `Uninstall.cmd` next to the app, so uninstalling later works offline.

> **SmartScreen note:** the executable is not code-signed, so the first launch may show "Windows protected your PC" → *More info* → *Run anyway*. Everything is built from this repository by the GitHub Actions workflow in `.github/workflows/release.yml`.

### What the installer does

| Step | Detail |
| --- | --- |
| Download | `https://github.com/<repo>/releases/<latest or tag>/download/MacSlide.exe`, plus `install.ps1` / `install.cmd` |
| Verify | checks the PE header (`MZ`) and size, so a 404 page can't be installed by mistake |
| Install | `%LOCALAPPDATA%\Programs\MacSlide\MacSlide.exe` (+ `install.ps1`, `Uninstall.cmd`) |
| Shortcuts | Start Menu `MacSlide.lnk`, Desktop `MacSlide Power Menu.lnk` |
| Autostart | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` → `"…\MacSlide.exe" --autostart` |
| Launch | starts the app; it parks itself in the notification area |

---

## Using MacSlide

| Action | How |
| --- | --- |
| Open the menu | **Ctrl + Alt + P**, or left-click / double-click the tray icon, or run `MacSlide.exe --show` |
| Shut down | drag the round knob of the dark pill to the far right and release past ~88 % of the track |
| Restart | drag the blue knob of the blue pill the same way |
| Cancel | click the **✕** button, press **Esc**, or release the knob early |
| Tray menu (right-click) | *Open power menu*, *Start with Windows* (toggle), *Exit MacSlide* |
| Custom hotkey | edit `%APPDATA%\MacSlide\config.json` → `{ "hotkey": "Ctrl+Alt+Shift+Q" }` (any combination of `Ctrl`, `Alt`, `Shift`, `Win` + a letter, digit, `F1`–`F24` or named key such as `Space`, `Insert`, `PageUp` …) |
| Quit the background app | tray menu → *Exit MacSlide*, or `MacSlide.exe --exit` |

**Command line:** `--show`, `--exit`, `--dry-run` (play the animations, never run the real shutdown), `--log <file>`, `--autostart`, `--help`.

**Notes**

- Shutdown and restart are executed with Windows' own `C:\Windows\System32\shutdown.exe /s /t 0` (or `/r /t 0`). No `/f`, so apps still get the normal chance to ask about unsaved work.
- The overlay covers the **primary monitor** and is always on top (it also covers the taskbar). It is not listed in the taskbar or Alt+Tab.
- Focus goes back to whatever window you were using when the menu closes.
- Windows does not offer a supported way for user-mode apps to hijack the Start-menu power flyout or the physical power button. MacSlide therefore gives you a global hotkey + tray icon + autostart — and you can also pin `MacSlide.exe` to the taskbar and click it to open the same menu.

---

## How it works

- **Blurred backdrop** — the overlay window is created once and parked off-screen at 8×8 px. When the menu is requested, MacSlide grabs the composited desktop with GDI `BitBlt`, shrinks it to a 240 px-wide thumbnail, desaturates/darkens it slightly and runs three separable box-blur passes (a Gaussian approximation). The tiny result is uploaded as one texture and stretched over the monitor with a dark tint + vignette — heavy iOS-style blur at almost zero GPU cost, and it works on any Windows version/GPU (no DWM acrylic tricks).
- **Frosted glass panel** — a custom-painted rounded card (egui/`eframe`) with a soft stacked shadow, Segoe UI Semibold typography and vector-drawn power / restart / close glyphs that stay crisp at every DPI.
- **Sliders** — pure geometry: the knob's x position maps linearly to progress `0..1`; releasing at ≥ 0.88 triggers the action, otherwise an ease-out-cubic "snap back" animation runs. Hovering lifts the knob, dragging shows *"release to power off / restart"* and lights up the pill.
- **Background app** — a hidden Win32 message window on a dedicated thread owns the tray icon (`Shell_NotifyIconW`), its popup menu, and the global hotkey (`RegisterHotKey`). It wakes the egui loop through `egui::Context::request_repaint()`. A second launch (`MacSlide.exe --show`) is forwarded to the running instance through a private window message.
- **Tray icon** — no icon resource or resource compiler needed: the azure power-button icon is rasterised from signed distance fields at startup (`platform.rs`).
- **Single binary** — no runtime, no installer framework, no admin rights.

### Project layout

```
src/
  main.rs       CLI parsing, single-instance forwarding, eframe bootstrap
  app.rs        state machine: park → capture/blur → intro → drag → acting → outro
  ui.rs         layout math, palette, fonts, glass card, pills, glyphs, hit tests
  blur.rs       downsample → grade → box blur pipeline (+ fallback backdrop)
  capture.rs    GDI BitBlt screen capture of the primary monitor
  platform.rs   Win32: tray icon + menu, hotkey, overlay placement/focus,
                autostart registry, shutdown.exe, single-instance IPC, icon SDF
  hotkey.rs     "Ctrl+Alt+P" parser/validator
  config.rs     %APPDATA%\MacSlide\config.json
  log.rs        optional --log file
install.ps1     online installer / uninstaller (downloads from GitHub Releases)
install.cmd     bootstrap that fetches install.ps1 and runs it
.github/workflows/release.yml  CI: test, build, publish release assets
```

---

## Build from source

Prerequisites: Windows 10/11 x64, [Rust (stable, MSVC)](https://rustup.rs) and the Visual Studio C++ Build Tools.

```powershell
cargo build --release      # -> target\release\MacSlide.exe
cargo test                 # unit tests: hotkey parsing, blur, layout, drag logic
cargo run -- --show --dry-run --log run.log   # try the UI without shutting down
```

Useful development flags:

```powershell
# Render the overlay, save a screenshot of the real composited screen, exit:
.\target\release\MacSlide.exe --shot shot.png
.\target\release\MacSlide.exe --shot drag.png --demo restart=0.55
.\target\release\MacSlide.exe --shot armed.png --demo shutdown=0.96
.\target\release\MacSlide.exe --shot busy.png --demo busy-restart
```

## Releasing (how the installer's download gets hosted)

1. Push the repository to GitHub (e.g. `1ucent/macslide`).
2. Tag and push a version: `git tag v1.0.0 && git push origin v1.0.0`.
3. `.github/workflows/release.yml` runs the tests, builds the release binary on `windows-latest` and publishes a GitHub Release containing:
   - `MacSlide.exe`
   - `install.ps1`
   - `install.cmd`
4. `irm https://github.com/1ucent/macslide/releases/latest/download/install.ps1 | iex` now works for everyone.

Manual runs of the workflow (Actions → Release → Run workflow) upload the same files as a workflow artifact.

## License

MIT — see [LICENSE](LICENSE). Not affiliated with Apple; "iPadOS" and "macOS" are mentioned only to describe the visual style.
