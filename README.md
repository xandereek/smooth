<p align="center"><img src="docs/images/banner.webp" width="100%" alt="Smooth floating glass bar over three wallpapers"></p>
<h1 align="center">Smooth</h1>
<p align="center">A native Windows 11 desktop shell written in Rust — floating Liquid Glass islands, a dynamic media &amp; notification pill, Start menu, Quick Settings, and instant Alt+Tab.</p>
<p align="center"><a href="https://github.com/xandereek/smooth/releases/latest">Download</a> · <a href="docs/FEATURES.md">Cheat Sheet</a> · <a href="CHANGELOG.md">Changelog</a> · <a href="docs/DESIGN.md">Architecture</a></p>

![Dark theme: quick settings, home panel and Start above the bar](docs/images/dark.jpg)

Smooth replaces the Windows 11 taskbar, Start menu, Alt+Tab switcher, and Quick Settings with a single native Rust executable rendered directly through `Windows.UI.Composition`, Direct2D/DirectWrite, and Direct3D 11. No Electron, no WebView, no background service, and no account required.

> This is a customized fork of [`fursonek/smooth`](https://github.com/fursonek/smooth) (GPL-3.0) with a hardware Direct3D 11 **Liquid Glass** renderer, refined split-bar layout and motion defaults, floating music controls, layered `Win+X` shortcuts, memory-only clipboard history, and self-updates pointed to `xandereek/smooth`.

---

## Highlights

- **Hardware Liquid Glass (D3D11 + HLSL)** — Real-time convex-lens optical refraction, curved-corner RGB chromatic dispersion, crisp optical micro-defocus on pills for legibility without heavy Acrylic blur, opposing-diagonal specular arcs, and cursor-tracking rim shimmer. Supports **Live windows** (visible in `Win+Shift+S`, Snipping Tool, and Windows Graphics Capture via `WCA_EXCLUDED_FROM_DDA`) and **Wallpaper** (visible in all screen shares including DXGI-only capture), plus classic **Live**, **Wallpaper**, and **Solid** styles.
- **Clean Split-Bar Layout** — Pill on the left, centered Apps dock with 130% icon magnification and live window previews, and Status/Clock on the right, with a uniform 42 px height, concentric corner radii, crisp zero-lag icon hover, and optional single-strip unified bar or vertical left/right screen edges.
- **Dynamic Pill & Floating Media Controls** — Displays currently playing music with a live audio visualizer, timers, reminders, notifications, volume, camera/mic indicators, login codes, and recent screenshots. Hovering the music pill opens a separate floating **Previous / Play-Pause / Next** controls pill beside it (shifting neighboring pills only when needed and locking pill width so skipping never dismisses controls), with an option in *Settings → Islands → Pill* to switch back to inline controls.
- **Home Panel, Screenshots & Memory-Only Clipboard** — Click the pill for media playback/lyrics, focus timer/stopwatch, to-dos, calendar (with optional secondary calendars), stash, and notifications. Screenshots auto-save to `Pictures\Screenshots` and float into the pill for instant drag-and-drop or annotation. `Win+V` clipboard history stays **in memory only**; copied pictures lie encrypted on the disk while Smooth runs and are wiped on startup and exit.
- **Start, Search & Layered `Win+X`** — Centered Start menu with apps, Steam games, Windows tools, files, math/date expressions, web shortcuts, folders, and smooth mouse-wheel momentum. `Win+X` opens a Windows-style tools menu with full keyboard accelerators — including a layered **Shut down or sign out** submenu (`Win+X` → `U` → `U` to shut down, `R` restart, `S` sleep, `H` hibernate, `I` sign out, `L` lock).
- **Quick Settings & Instant Alt+Tab** — Wide Quick Settings tiles (**Sound**, **Wi-Fi**, **Bluetooth**, **VPN**) open their expanded detail page when clicked on the card and toggle/mute when clicked on the round icon; `Esc` steps back from sub-pages instead of closing the whole panel. `Alt+Tab` opens immediately with live thumbnails, keyboard filtering, and click-only selection by default.
- **Multi-Monitor, Touch & 40 Languages** — Per-monitor bar and island settings, touch gestures with on-screen keyboard avoidance, UI Automation support, high-contrast theme integration, power-saver awareness, and 40 interface languages (including RTL layouts for Arabic and Persian).

![The clipboard list and a screenshot in the pill](docs/images/clipboard.jpg)

---

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| <kbd>Win</kbd> or <kbd>Ctrl</kbd>+<kbd>Esc</kbd> | Open Start & search (<kbd>→</kbd> reaches result actions) |
| <kbd>Win</kbd>+<kbd>1</kbd>…<kbd>9</kbd> | Focus app on bar (<kbd>Shift</kbd> opens a new window) |
| <kbd>Win</kbd>+<kbd>A</kbd> | Open Quick Settings (<kbd>Esc</kbd> steps back from sub-pages) |
| <kbd>Win</kbd>+<kbd>X</kbd> | Windows tools menu; press <kbd>U</kbd> for layered Power submenu (<kbd>U</kbd> shut down, <kbd>R</kbd> restart, <kbd>S</kbd> sleep, <kbd>H</kbd> hibernate, <kbd>I</kbd> sign out, <kbd>L</kbd> lock) |
| <kbd>Win</kbd>+<kbd>N</kbd> | Open notifications in the Home panel |
| <kbd>Win</kbd>+<kbd>Ctrl</kbd>+<kbd>V</kbd> | Open per-app audio mixer & output picker |
| <kbd>Win</kbd>+<kbd>B</kbd> | Focus notification-area tray icons |
| <kbd>Win</kbd>+<kbd>V</kbd> | Open memory-only clipboard history (<kbd>Ctrl</kbd>+<kbd>P</kbd> pin, <kbd>Ctrl</kbd>+<kbd>Tab</kbd> filter) |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | Instant live window switcher (type to filter, <kbd>Del</kbd> / <kbd>Ctrl</kbd>+<kbd>W</kbd> to close) |
| Middle-click app icon | Close app windows (configurable under *Settings → Apps and windows*) |
| Scroll over pill / status | Adjust volume (or switch virtual desktops under *Settings → Bar*) |

Every shortcut hook can be disabled individually in *Settings → Shortcuts* to hand it back to Windows.

![Light theme: weather, home panel and Start](docs/images/light.jpg)

---

## Getting Started

Download `smooth.exe` (x64) or `smooth-arm64.exe` (ARM64) from the [latest release](https://github.com/xandereek/smooth/releases/latest).

```powershell
.\smooth.exe --try        # Run beside the Windows taskbar without replacing it or hooking keys
.\smooth.exe              # Run normally (replaces the Windows taskbar)
.\smooth.exe --install    # Install to %LOCALAPPDATA%\Programs\Smooth with Start shortcut & uninstall entry
.\smooth.exe --quit       # Quit a running instance cleanly
.\smooth.exe --uninstall  # Uninstall Smooth cleanly
.\smooth.exe --restore    # Emergency command to restore the Windows taskbar
```

- **Requirements:** Windows 11 (x64 or ARM64).
- **Taskbar safety:** Original taskbar state is saved before hiding, and a tiny watchdog guard process (< 1 MB) automatically restores the Windows taskbar if Smooth exits, crashes, or is force-killed. No system files are modified, no DLL injection is used, and administrator rights are not required.
- **Settings:** Stored in `%LOCALAPPDATA%\Smooth\config.toml` (hot-reloads on edit, and supports export/import under *Settings → Privacy*).
- **Built-in updates:** Smooth checks `xandereek/smooth` releases and notifies you in the pill when a new version is available; updates install only when you click **Update now** and automatically roll back if the new binary fails to start.

### Verifying Downloads

Releases are unsigned, so Windows SmartScreen or Defender may warn on first run. Verify the SHA-256 hash against the release page or check the GitHub build attestation:

```powershell
(Get-FileHash .\smooth.exe -Algorithm SHA256).Hash
gh attestation verify smooth.exe -R xandereek/smooth
```

---

## Building from Source

Install [Rust](https://rustup.rs) (1.90+) and the **Visual Studio C++ Build Tools** (x64 MSVC toolchain), then run from a Developer Command Prompt (or after calling `vcvars64.bat`):

```powershell
# Fast debug/dev iteration
cargo build --profile fast -p smooth-shell

# Production release binary (target\release\smooth.exe, statically linked CRT)
set RUSTFLAGS=-Ctarget-feature=+crt-static
cargo build --release --locked -p smooth-shell
```

---

## Privacy

- **Zero telemetry and no account.** The only network request enabled by default is the update check against GitHub Releases (toggleable under *Settings → General*).
- Optional features (weather via Open-Meteo, GitHub contributions, `.ics` calendars, lyrics via LRCLIB, custom AI limit feeds) only make network requests when you enable or configure them.
- **Clipboard history is memory-only** — copied text and login codes are never written to disk, and password-manager / secret-like entries are skipped. Copied pictures are kept in a folder while Smooth runs, encrypted for your Windows account until you drag, open or edit one, and are wiped on exit and on the next start. Screenshots are also saved to `Pictures\Screenshots`, like Windows does.
- **Local-only capture:** Live Liquid Glass reads the desktop via DXGI Desktop Duplication purely on the GPU for optical refraction and never stores or transmits screen pixels.

---

## AI Plan Limits & Agents

Smooth includes an optional bar island for tracking AI usage limits (T3 Code, Claude app, Claude Code status line, Codex, Orca, or any custom JSON file / `https://` endpoint under *Settings → AI limits*) as well as optional agent notifications for T3 Code, GitHub Copilot, and OpenCode.

Custom feeds accept a JSON object or array:

```json
{
  "name": "Budget",
  "windows": [{ "label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200 }]
}
```

Or balance-based entries:

```json
[
  { "name": "API", "balance": 12.40, "currency": "USD" },
  { "name": "Work", "maker": "Claude", "windows": [{ "label": "Spending", "used": 250, "of": 1000, "currency": "USD" }] }
]
```

---

## Workspace Layout

| Crate | Purpose |
|---|---|
| [`crates/shapes`](crates/shapes) | Colours, wallpaper palettes, geometry primitives |
| [`crates/motion`](crates/motion) | Interruptible physics springs |
| [`crates/compose`](crates/compose) | `Windows.UI.Composition` glass, D3D11 Liquid Glass HLSL renderer, Direct2D/DirectWrite painting |
| [`crates/core`](crates/core) | Pure platform-independent state, config, layout, and search logic (unit-tested) |
| [`crates/platform`](crates/platform) | Win32 windows, keyboard hooks, audio/media, notifications, network, taskbar management |
| [`crates/shell`](crates/shell) | Main desktop shell binary (`smooth.exe`) |

---

## Licence

Licensed under the [GNU General Public License v3.0](LICENSE) (`crates/motion`, `crates/shapes`, and `crates/compose` are dual-licensed MIT / Apache-2.0). Weather data by [Open-Meteo](https://open-meteo.com) (CC BY 4.0).

Originally created by [`fursonek/smooth`](https://github.com/fursonek/smooth). Independent project, not affiliated with or endorsed by Microsoft.
