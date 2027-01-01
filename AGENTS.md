# AGENTS.md — Fork Guide & Guardrails (`xandereek/smooth`)

This repository (`xandereek/smooth`) is a customized fork of [`fursonek/smooth`](https://github.com/fursonek/smooth).
Read this file **before making changes**, alongside [docs/DESIGN.md](docs/DESIGN.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

---

## 1. Collaboration & Default Policy (Read First)

Multiple people and AI assistants work on this repository. To avoid stepping on each other's work:

1. **Do NOT silently revert, remove, or overwrite intentional fork features or defaults** listed in Sections 2 and 3. Everything listed below was built and tuned deliberately — not left over by accident.
2. **Prefer toggles over replacements:** If you want different visual styling, layout, animation, or UX behavior, **add a setting/toggle** (keeping the existing fork behavior as the **default**) so both preferences work cleanly side by side.
3. **Do NOT change default config values** in `crates/core/src/config.rs` unless explicitly requested by the repo owner.
4. **Keep release/update plumbing pointed at `xandereek/smooth`** (never repoint self-updates back to `fursonek/smooth`).
5. When merging upstream changes from `upstream` (`fursonek/smooth`), preserve every fork feature and default listed below.

---

## 2. Intentional Fork Features (Do Not Break or Revert)

### A. Crystal Liquid Glass Renderer (`Glass::Liquid`)
- **Files:** `crates/compose/src/liquid.hlsl`, `crates/compose/src/liquid.rs`, `crates/compose/src/glass.rs`, `crates/shell/src/overlay.rs`, `crates/shell/src/win.rs`
- **Capture exclusion uses `WCA_EXCLUDED_FROM_DDA` (`24`), NOT `WDA_EXCLUDEFROMCAPTURE`:**
  - `win::exclude_from_dda()` keeps `WDA_NONE` active so `Win+Shift+S`, Snipping Tool, and Windows Graphics Capture (`WGC`) apps still see Smooth while DXGI Desktop Duplication captures unobstructed pixels behind Smooth.
  - Do **not** revert to `WDA_EXCLUDEFROMCAPTURE` (hides Smooth from screenshots & WGC) and do **not** replace Liquid Glass's interior with `CreateHostBackdropBrush()` (Windows 11 hardcodes heavy ~30 px Acrylic blur on `HostBackdropBrush`).
  - **Wallpaper** mode runs the same crystal refraction shader on the sharp unblurred wallpaper and stays visible even in DXGI-only screen shares.
- **Shader optics (`crates/compose/src/liquid.hlsl`):**
  - Uses a monotonic convex-lens displacement (`+n * refract_px * profile`, bounded slope so `ds/dy >= 1` everywhere). Do **not** flip to large inward `-n` refraction, which folds pixels backwards and creates vertical streaks / stretched cursors on 42–46 px pills.
  - Per-channel RGB chromatic dispersion concentrated on curved corners (`corner` factor), not straight sides.
  - Two-level Dual-Kawase pyramid: `TexHalf` (~2.2 px crisp optical micro-defocus) in pill interiors so sharp background text softens out without making pills fuzzy, `TexSoft` (~5.5 px optical frost) in large text panels (Settings/Start/Home), and `TexSharp` around curved lens lips.
  - Overlapping popups (e.g. Start → Power menu) rely on `if (d <= 0.0 || (hit < 0 && d <= 2.5))` so top popups never stamp a ghost double-rim onto underlying glass.
  - Hover lift offset (`Glass::lifted()`) is passed in `GlassRect.extra.zw` so hovered pills refract the real screen pixels behind their lifted position and cursor shimmer tracks accurately.
- **Config migration:** Pre-0.8 configs automatically migrate once to `Glass::Liquid` (`liquid_glass_is_default_and_upgrades_pre_0_8_configs` test in `crates/core/src/config.rs`).

### B. Floating Media Controls Pill
- **Files:** `crates/shell/src/views/bar.rs`, `crates/shell/src/layout.rs`, `crates/shell/src/acts.rs`, `crates/shell/src/overlay.rs`
- Hovering the music pill opens a separate floating pill (`What::MediaKeys`) beside it (`pill.keys_pill = true` by default) instead of covering the track title/artist/waveform.
- Neighboring bar pills glide aside only when space is needed (flipping to the left near the right screen edge).
- While the floating controls pill is open, the music pill **locks its width** (`music_pill_keeps_width_while_separate_controls_pill_is_open` test) and `Act::Media` preserves `keys.hold = true` so skipping tracks never resizes or drops the controls under the cursor.
- Classic inline controls remain available via *Settings → Islands → Pill → Music controls*.

### C. Split-Bar Layout, Hover & Motion
- **Default layout:** Split bar (`Pill` left, `Apps` centered, `Status` right) with no CPU island on by default, uniform 42 px bar/pill height, and concentric hover corner radii.
- **Start & Home anchoring:** Start morphs dead-center out of `Apps` when `Apps` is centered (`StartAt::Pill`); clicking Status/Clock opens Home on the right rather than warping across to the left.
- **Crisp icon hover:** Hover highlights on bar icons move cleanly without trailing spring lag across icons. Do **not** re-add slow trailing hover springs.
- **Smooth wheel momentum:** Start menu and list scroll wheels preserve scroll momentum across consecutive notches rather than resetting velocity to zero on each notch.

### D. Layered `Win+X` Power Submenu & Windows Accelerators
- **Files:** `crates/shell/src/views/menu.rs`, `crates/shell/src/input.rs`, `crates/shell/src/layout.rs`, `crates/shell/src/overlay.rs`, `crates/shell/src/app.rs`
- Pressing `Win+X` → `U` opens `Menu::Power` in `Slot::SubMenu` **layered beside** `Win+X` (do **not** replace the `Win+X` menu in place). `Esc` or `←` closes only the submenu.
- Full Windows `Win+X` keyboard accelerators work (`Win+X`, `U`, `U` to shut down; `R` Restart, `S` Sleep, `H` Hibernate, `I` Sign out, `L` Lock, plus standard `Win+X` letters; verified by `win_x_and_power_menu_accelerators_match_windows`).

### E. Quick Settings Interactions
- **Files:** `crates/shell/src/views/quick.rs`, `crates/shell/src/input.rs`
- Wide tiles (**Sound**, **Wi-Fi**, **Bluetooth**, **VPN**) open their expanded detail page when clicking the card body, and toggle/mute when clicking the round icon on the left (`wide_tile_opens_details_on_body_and_toggles_on_icon` test).
- Pressing `Esc` inside any Quick Settings sub-page navigates back to `Quick::Main` instead of dismissing Quick Settings.

### F. Instant Click-Only Alt+Tab
- `switcher.by_click = true` by default (Windows-style behavior) with instant live thumbnails and no laggy transition animation.

### G. Memory-Only Clipboard History (Intentional Security Choice)
- Clipboard history stays **strictly in memory** (`feeds.forget_days = 0`, disk clipboard file wiped on startup and exit, unused expiration setting hidden in Privacy UI).
- Do **not** re-enable on-disk clipboard persistence by default. If disk persistence is ever added back for a collaborator, it must be an opt-in toggle defaulting to off.

### H. Automatic `Pictures\Screenshots` Saving
- Captured screenshots automatically save to `Pictures\Screenshots` (without duplicating Snipping Tool's own saves), and **Show in folder** opens the saved file directly.

### I. Smart Clipboard & Supercharged Start (`docs/FEATURES.md`)
- **Smart Clipboard (`Win+V`, still memory-only):** `Shift+Enter` pastes cleaned single-line plain text (`Act::PastePlain`); `crates/core/src/stash.rs` scrubs retiring/dropped clipboard text buffers in RAM via volatile zero writes (`scrub_string`), provides extended color parsing (`#rgb`, `#rrggbb`, `rgb(...)`) with one-click HEX/RGB/HSL chips, and offers one-click URL decoding, JSON pretty-printing, and Base64 decoding in `views/clips.rs` and `Menu::Stash`.
- **Supercharged Start (`crates/core/src/convert.rs`, `crates/core/src/search.rs`, `crates/shell/src/search.rs`, `crates/shell/src/input.rs`):** instant unit & base converter (`100 km to mi`, `72 f to c`, `5'11" to cm`, `255 to hex`, etc.), instant default-browser web search (`Shift+Enter` on any query, `g`/`google <query>`, `? <query>`), `kill <app>` / `close <app>`, `todo <text>`, quick system commands (`empty bin`, `dark mode`, `light mode`, `night light`, `dnd`, `mute`, `airplane mode`, `ip`, `restart explorer`), and custom user shortcuts (`search.aliases` in `config.toml` and *Settings → Start and search*, preserved on settings reset).

### J. What 0.8.3 brought (details in `docs/DESIGN.md`)
Where this differs from an older paragraph above, this is what the code does now.
- **Live glass:** `crates/compose/src/behind.rs` leaves our windows out per capture, so they stay visible in every share and recording. `win::exclude_from_dda()` is no longer used. Glass is drawn on a thread of its own and rests while nothing changes.
- **Optics:** the lip shows what lies a little further inside. That stays monotonic (`nothing_is_upside_down_in_the_glass`); large panels are frosted more than the ~5.5 px above.
- **Motion:** panels, Start, previews and Win+Tab grow out of what opened them and go back into it. Nothing may appear or vanish within one frame.
- **Start** leaves the apps on the bar in place (`search.start_grows = "never"`); `"smart"` and `"always"` let the bar itself become Start, as before.
- **Alerts:** `alerts.instead_of_banners` is on, or every notification shows twice.
- **Search:** whole words count most, then beginnings. Commands from Section I come after an app that begins with what was typed.
- **No test code in commits:** no made-up pointer, song or clock outside of `#[cfg(test)]`.

---

## 3. Intentional Fork Defaults (`crates/core/src/config.rs`)

Keep these defaults intact unless the repo owner asks to change them:

| Setting | Fork Default | Notes |
|---|---|---|
| `look.glass` | `Glass::Liquid` | D3D11 Crystal Liquid Glass |
| `look.liquid_live` | `true` | Live window refraction via `WCA_EXCLUDED_FROM_DDA` |
| `look.tint` | `0.62` | Balanced dark/light glass tint |
| `look.shadows` / `look.corners` | `75.0` / `70.0` | Calmer depth and rounded corners |
| `bar.left` / `bar.order` / `bar.right` | `[Pill]` / `[Apps]` / `[Status]` | Clean split bar (no CPU meter by default) |
| `bar.hide` | `Hide::Covered` | Auto-hide when covered by a window |
| `bar.magnify` / `bar.growth` | `true` / `1.3` | 130% icon magnification |
| `bar.middle_click_closes` | `true` | Middle-click closes app windows |
| `pill.keys_pill` | `true` | Separate floating media controls pill |
| `pill.progress` / `pill.player` | `true` / `true` | Song progress bar + standalone player on click |
| `home.pill_dot` | `false` | Accent dot toggle under Home panel → Pill (off by default) |
| `alerts.in_gap` / `alerts.above` / `alerts.seconds` | `true` / `false` / `4` | Gap notifications default, 4 s duration |
| `switcher.by_click` | `true` | Click-only Alt+Tab (Windows-like) |
| `feeds.forget_days` | `0` | Memory-only clipboard history |

---

## 4. Technical Rules & CI Checks

- **i18n test trap (`search::tests::everything_has_a_translation`):**
  - Every string passed to `tr("...")` **must** exist in all 40 locale files under `crates/core/src/lang/`.
  - For fork-specific English UI labels/subtitles, use plain `&str` string literals (not `tr(...)`) unless you add translations across all 40 files.
- **Safety when running/testing locally:**
  - Never kill a running Smooth instance or run `--install` automatically unless the user explicitly asks; test locally with `.\target\release\smooth.exe --try` (or `target\fast\smooth.exe --try`).
- **Required checks before committing / releasing** (matches `.github/workflows/ci.yml` and `.github/workflows/release.yml`):
  ```powershell
  # From a Visual Studio x64 Build Tools environment (vcvars64.bat):
  cargo fmt --all --check
  cargo test --workspace --locked
  set RUSTFLAGS=-Dwarnings -Ctarget-feature=+crt-static
  cargo clippy --workspace --all-targets --locked
  cargo build --release --locked -p smooth-shell
  ```
- **Release checklist:**
  1. Match the version across `Cargo.toml`, `Cargo.lock` (`cargo update --workspace --offline`), and a top `## X.Y.Z` section in `CHANGELOG.md`.
  2. Verify `target\release\smooth.exe --version` and zero `vcruntime140` imports (`dumpbin /imports target\release\smooth.exe | findstr /i vcruntime`).
  3. Commit, tag `vX.Y.Z`, and push `main` and `vX.Y.Z` to `origin`. Note: GitHub Actions (`ci.yml` and `release.yml`) auto-run only on `v*.*.0` tags (e.g. `v0.9.0`, `v1.0.0`), with `workflow_dispatch` available for manual runs on any tag.
