//! Quick settings: what the status island grows into.
use super::bar::{battery_color, device_color, device_glyph, net_glyph, percent};
use crate::state::*;
use crate::ui::*;
use smooth_core::color::Color;
use smooth_core::config::{Theme, Tile};
use smooth_core::i18n::{pair, tr};
use smooth_core::{rect, Rect};
use smooth_platform::drives::Drive;
use smooth_platform::net::{Bluetooth, Wifi};
use smooth_platform::power::Mode;
use smooth_platform::vpn;
use std::rc::Rc;

const W: f32 = 384.0;
const PAD: f32 = 16.0;
/// Between all that stands on the glass.
const GAP: f32 = 12.0;
const TRAY_COLS: usize = 8;
/// Where Windows has its Bluetooth devices, and pairs new ones.
const DEVICES: &str = "ms-settings:bluetooth";

/// The icons in the quick settings themselves.
fn tray(st: &State) -> Vec<usize> {
    if st.cfg.bar.tray_arrow {
        vec![]
    } else {
        st.tray_icons()
    }
}
/// All that can be pinned, and last those that are hidden.
fn every_tray(st: &State) -> Vec<usize> {
    let hidden = |i: &usize| st.tray[*i].available() && st.cfg.bar.tray_hidden.contains(&st.tray[*i].pin_key);
    st.tray_icons().into_iter().chain((0..st.tray.len()).filter(hidden)).collect()
}

fn tray_label(st: &State, i: usize) -> String {
    let tip = &st.tray[i].tip;
    if tip.is_empty() {
        tr("App in the background").to_string()
    } else {
        tip.replace(['\r', '\n'], " ")
    }
}

pub(super) fn toggle_pin(key: String) -> Act {
    Act::Set(Rc::new(move |cfg| cfg.bar.toggle_tray_pin(&key)))
}

pub(super) fn toggle_hidden(key: String) -> Act {
    Act::Set(Rc::new(move |cfg| cfg.bar.toggle_tray_hidden(&key)))
}

pub(super) fn tray_icon(ui: &mut Ui, i: usize, q: Rect) {
    let (tip, key) = (tray_label(ui.st, i), ui.st.tray[i].pin_key.clone());
    let icon = &ui.st.tray[i];
    let glides = |key, r, draw| Sprite { key, r, draw, badge: None, magnify: false };
    if ui.st.tray_drag.as_ref().is_some_and(|d| d.key == key) {
        // It hangs on the pointer, and this is where it would go.
        ui.out.sprites.push(glides("gap".into(), q.center(26.0, 26.0), Drawn::Dot(ui.c.track)));
    } else if let Some(b) = ui.st.icon(&format!("tray:{i}")) {
        ui.out.sprites.push(glides(format!("tray:{}:{}", icon.hwnd, icon.uid), q.center(16.0, 16.0), Drawn::Icon(b, 1.0)));
    }
    let s = ui.spot(q, &tip, super::bar::slot_radius(ui.st), Act::Tray(i));
    s.alt = Act::TrayMenu(i);
    s.tip = Some(tip);
    s.drag = Some(key);
}
fn tray_rows(ui: &mut Ui, a: &mut Rect, icons: &[usize], cols: usize) {
    for row in icons.chunks(cols) {
        for (i, r) in row.iter().zip(a.cut_top(42.0).columns(cols, 0.0)) {
            tray_icon(ui, *i, r.center(38.0, 38.0));
        }
    }
}
/// How many of `n` stand next to each other behind the arrow: one row, or a block that is wider than high with as few gaps as can be.
fn across(n: usize) -> usize {
    if n <= 5 {
        return n.max(1);
    }
    (3..=6usize).filter(|c| (2..*c).contains(&n.div_ceil(*c))).min_by_key(|c| (n.next_multiple_of(*c) - n, n.div_ceil(*c))).unwrap_or(6)
}
#[test]
fn icons_behind_the_arrow_take_no_more_room_than_they_need() {
    let shape = |n: usize| (across(n), n.div_ceil(across(n)));
    assert_eq!([0, 1, 5, 6, 7, 11, 16, 20, 40].map(shape), [(1, 0), (1, 1), (5, 1), (3, 2), (4, 2), (6, 2), (6, 3), (5, 4), (6, 7)]);
    assert!((6..25).all(|n| n % across(n) != 1), "none is alone in the last row");
}
pub fn tray_size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = super::bar::other_tray(st, ctx).len().max(1);
    (across(n) as f32 * 42.0 + 14.0, n.div_ceil(across(n)) as f32 * 42.0 + 14.0)
}
pub fn tray_panel(ui: &mut Ui) {
    let icons = super::bar::other_tray(ui.st, ui.ctx);
    let mut a = ui.p.area().inset(7.0, 7.0);
    tray_rows(ui, &mut a, &icons, across(icons.len()));
}
fn brightness(st: &State, ctx: Ctx) -> Option<&smooth_platform::power::Screen> {
    let all = || st.screens.first().filter(|_| st.cfg.quick.all_screens);
    st.screens.iter().find(|s| s.monitor == ctx.monitor).or_else(all)
}

#[test]
fn brightness_never_controls_a_different_screen() {
    let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
    let mut st = State::new(Default::default(), look);
    let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
    st.screens.push(smooth_platform::power::Screen { monitor: 2, level: 0.5, own: false });
    assert!(brightness(&st, ctx).is_none());
    st.screens.push(smooth_platform::power::Screen { monitor: 1, level: 0.3, own: true });
    assert_eq!(brightness(&st, ctx).unwrap().level, 0.3);
    // Unless it is there for all of them.
    st.screens.pop();
    st.cfg.quick.all_screens = true;
    assert_eq!(brightness(&st, ctx).unwrap().level, 0.5);
}

#[test]
fn one_click_does_not_cut_the_connection() {
    let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
    let mut st = State::new(Default::default(), look);
    let net = |ssid: &str, connected| Wifi { ssid: ssid.into(), secure: true, known: connected, connected, ..Default::default() };
    let (home, other) = (net("home", true), net("other", false));
    assert!(matches!(click(&st, &home), Some(Act::Network(s)) if s == "home"));
    assert!(matches!(click(&st, &other), Some(Act::Connect(s, true)) if s == "other"));
    st.wifi_open = Some("home".into());
    assert!(opened(&st, &home) && !opened(&st, &other));
    st.net.joining = Some("other".into());
    assert!(click(&st, &other).is_none());

    // A password is hidden until somebody wants to see it, and nothing else ever is.
    assert!(st.masked(Field::WifiPassword) && !st.masked(Field::Search));
    st.wifi_show = true;
    assert!(!st.masked(Field::WifiPassword));

    // One that could not be joined can be forgotten, if there is something to forget.
    (st.net.joining, st.net.failed) = (None, Some("other".into()));
    assert!(!opened(&st, &other));
    let saved = Wifi { known: true, ..other };
    assert!(opened(&st, &saved));
    st.net.joining = Some("other".into());
    assert!(!opened(&st, &saved));
}

/// How tiles look and what they are called.
pub fn tile(t: Tile) -> (char, &'static str) {
    match t {
        Tile::Network => (g::WIFI[4], tr("Network")),
        Tile::Bluetooth => (g::BLUETOOTH, "Bluetooth"),
        Tile::Sound => (g::SPEAKER, tr("Sound")),
        Tile::Power => (g::BOLT, tr("Power")),
        Tile::Vpn => (g::VPN, "VPN"),
        Tile::Quiet => (g::MOON_FULL, tr("Do not disturb")),
        Tile::Focus => (g::FOCUS, tr("Focus")),
        Tile::Theme => (g::HALF, tr("Theme")),
        Tile::Screenshot => (g::SHOT, tr("Screenshot")),
        Tile::ColourPicker => (g::PICKER, tr("Colour picker")),
        Tile::NightLight => (g::NIGHT, tr("Night light")),
        Tile::DarkMode => (g::CONTRAST, tr("Dark mode")),
        Tile::Airplane => (g::PLANE, tr("Airplane mode")),
        Tile::Hotspot => (g::HOTSPOT, tr("Hotspot")),
        Tile::BatterySaver => (g::LEAF, tr("Battery saver")),
        Tile::Microphones => (g::MIC_OFF, tr("Mute microphones")),
        Tile::Cast => (g::CAST, tr("Cast")),
        Tile::Project => (g::SCREEN, tr("Project")),
        Tile::Accessibility => (g::ACCESS, tr("Accessibility")),
    }
}
/// Where a right click leads: to the page Windows has for it, or else to the list of tiles.
fn page(t: Tile) -> Act {
    let page = match t {
        Tile::Network => "ms-settings:network",
        Tile::Bluetooth => DEVICES,
        Tile::Sound | Tile::Microphones => "ms-settings:sound",
        Tile::Power => "ms-settings:powersleep",
        Tile::Vpn => vpn::PAGE,
        Tile::NightLight => "ms-settings:nightlight",
        Tile::DarkMode => "ms-settings:personalization-colors",
        Tile::Airplane => "ms-settings:network-airplanemode",
        Tile::Hotspot => smooth_platform::hotspot::PAGE,
        Tile::BatterySaver => "ms-settings:batterysaver",
        Tile::Project => "ms-settings:display",
        Tile::Accessibility => "ms-settings:easeofaccess",
        _ => return Act::Open(What::Settings(Page::Quick)),
    };
    Act::Url(page.into())
}
/// Whether this computer has any use for it.
pub fn useful(st: &State, t: Tile) -> bool {
    t != Tile::BatterySaver || st.battery.is_some()
}
/// Those of one kind that are shown, in their order.
fn tiles(st: &State, wide: bool) -> Vec<Tile> {
    st.cfg.quick.tiles.iter().copied().filter(|t| t.wide() == wide && useful(st, *t)).collect()
}
/// A tile with words on it: on glass of its own, and as a line of a module.
const ALONE: f32 = 60.0;
const LINE: f32 = 56.0;
/// Next to a song a module is as high as that needs.
const SONG: f32 = 148.0;
/// A slider with its title.
const GAUGE: f32 = 66.0;
/// The round buttons with their labels below them, and how many stand side by side at most.
const ACROSS: usize = 5;
const BUTTON: f32 = 48.0;
const BUTTON_ROW: f32 = 68.0;
/// How wide each of `n` is that share the whole width.
const fn across_glass(n: usize) -> f32 {
    (W - 2.0 * PAD - (n - 1) as f32 * GAP) / n as f32
}

/// What stands side by side: so many tiles in a module next to another one or to the song, or each on glass of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Modules(usize),
    WithSong(usize),
    Apart(usize),
    Song,
}
impl Row {
    fn height(self) -> f32 {
        match self {
            Row::Modules(n) => n as f32 * LINE + 2.0 * 6.0,
            Row::WithSong(n) => (n as f32 * LINE + 2.0 * 6.0).max(SONG),
            Row::Apart(_) => ALONE,
            Row::Song => 76.0,
        }
    }
}
/// Every row is full, however many tiles there are.
fn rows(tiles: usize, song: bool) -> Vec<Row> {
    use Row::*;
    match (tiles, song) {
        (0, false) => vec![],
        (0, true) => vec![Song],
        (1, true) => vec![Song, Apart(1)],
        (n @ (2 | 3), true) => vec![WithSong(n)],
        (n, true) => vec![WithSong(n - 2), Apart(2)],
        (n @ (1 | 2), false) => vec![Apart(n)],
        (3, false) => vec![Apart(2), Apart(1)],
        (4, false) => vec![Modules(2)],
        (_, false) => vec![Modules(2), Apart(1)],
    }
}
#[test]
fn every_tile_with_words_has_a_place_and_no_row_is_half_empty() {
    for n in 0..=5 {
        for song in [false, true] {
            let all = rows(n, song);
            let places = all.iter().map(|r| match r {
                Row::Modules(n) => 2 * n,
                Row::WithSong(n) | Row::Apart(n) => *n,
                Row::Song => 0,
            });
            assert_eq!(places.sum::<usize>(), n, "{all:?}");
            assert_eq!(all.iter().filter(|r| matches!(r, Row::WithSong(_) | Row::Song)).count(), song as usize);
        }
    }
}
fn modules(st: &State) -> Vec<Row> {
    rows(tiles(st, true).len(), st.music().is_some())
}
/// What these take up, with the gap below each.
fn stacked(heights: impl Iterator<Item = f32>) -> f32 {
    heights.map(|h| h + GAP).sum()
}
/// How many round buttons are in each row: as even as can be, the longer ones first.
fn spread(n: usize) -> Vec<usize> {
    let rows = n.div_ceil(ACROSS);
    (0..rows).map(|i| n / rows + (i < n % rows) as usize).collect()
}
#[test]
fn no_row_of_buttons_is_half_empty() {
    assert_eq!([0, 3, 5, 7, 8, 10, 11, 14].map(spread), [vec![], vec![3], vec![5], vec![4, 3], vec![4, 4], vec![5, 5], vec![4, 4, 3], vec![5, 5, 4]]);
}
fn buttons_height(n: usize) -> f32 {
    stacked(spread(n).iter().map(|_| BUTTON_ROW))
}
fn small_height(st: &State) -> f32 {
    let h = buttons_height(tiles(st, false).len());
    // The mixer takes their place, and has to fit into it.
    if st.mixer {
        h.max(buttons_height(2 * ACROSS))
    } else {
        h
    }
}

/// The drives that can be pulled out. With more of them there would be no room for the rest.
fn drives(st: &State) -> &[Drive] {
    let n = if st.cfg.quick.drives { st.drives.len().min(4) } else { 0 };
    &st.drives[..n]
}
fn drives_height(st: &State) -> f32 {
    drives(st).len() as f32 * (52.0 + GAP)
}
/// The icons in the background.
fn tray_height(st: &State) -> f32 {
    match tray(st).len().div_ceil(TRAY_COLS) {
        0 => 0.0,
        rows => 36.0 + rows as f32 * 42.0 + 6.0 + GAP,
    }
}
/// The line at the top.
const TOP: f32 = 28.0;

pub fn size(st: &State, ctx: Ctx, q: Quick) -> (f32, f32) {
    let h = match q {
        Quick::Main => {
            let sliders = 1.0 + brightness(st, ctx).is_some() as u8 as f32;
            let above = PAD - 4.0 + TOP + 8.0 + stacked(modules(st).into_iter().map(Row::height)) + sliders * (GAUGE + GAP);
            above + small_height(st) + drives_height(st) + tray_height(st) - GAP + PAD
        }
        Quick::Wifi | Quick::Bluetooth => 440.0,
        Quick::Song => PAD + 48.0 + super::home::player_size(st).1,
        Quick::Vpn => (PAD * 2.0 + 48.0 + (st.net.vpns.len() as f32 * 48.0).max(150.0) + 46.0).min(440.0),
        Quick::Tray => (PAD * 2.0 + 48.0 + every_tray(st).len().max(1) as f32 * 46.0).min(500.0),
        Quick::Sound => (PAD * 2.0 + 48.0 + 28.0 + st.sound.devices.len() as f32 * 44.0 + 44.0 + session_height(st)).min(620.0),
        Quick::Power => {
            let above = if st.battery.is_some() { 76.0 } else { 0.0 } + if st.mode.is_some() { 28.0 + 40.0 + 12.0 } else { 0.0 };
            PAD * 2.0 + 48.0 + above + 28.0 + (st.plans.len() as f32 * 42.0).min(260.0) + 44.0
        }
    };
    (W, h.min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui, q: Quick) {
    let a = ui.p.area().inset(PAD, PAD);
    match q {
        Quick::Main => main(ui, a),
        Quick::Tray => {
            let mut a = a;
            head(ui, &mut a, tr("Show on the bar"), None);
            let n = every_tray(ui.st).len();
            if n == 0 {
                ui.center(tr("No tray icons"), a, 13.0, 400, ui.c.dim);
            } else {
                ui.out.body = Some((a, n as f32 * 46.0));
            }
        }
        Quick::Wifi => wifi(ui, a),
        Quick::Bluetooth => bluetooth(ui, a),
        Quick::Vpn => {
            let mut a = a;
            head(ui, &mut a, "VPN", None);
            ui.button(a.cut_bottom(36.0), Some(g::SETTINGS), tr("Windows settings"), Kind::Normal, page(Tile::Vpn));
            a.cut_bottom(10.0);
            let n = ui.st.net.vpns.len();
            if n == 0 {
                ui.empty(a, g::VPN, tr("No VPN is set up"), "");
            } else {
                ui.out.body = Some((a, n as f32 * 48.0));
            }
        }
        Quick::Sound => {
            let mut a = a;
            head(ui, &mut a, tr("Sound"), None);
            let st = ui.st;
            ui.out.body = Some((a, 28.0 + st.sound.devices.len() as f32 * 44.0 + 44.0 + session_height(st)));
        }
        Quick::Power => power(ui, a),
        Quick::Song => {
            let mut a = a;
            head(ui, &mut a, tr("Music"), None);
            // It has room around it already.
            let all = ui.p.area();
            super::home::player_in(ui, rect(all.x, a.y, all.w, all.bottom() - a.y));
        }
    }
}

fn head(ui: &mut Ui, a: &mut Rect, title: &str, switch: Option<(bool, Act)>) {
    let mut h = a.cut_top(36.0);
    a.cut_top(12.0);
    ui.icon_button(h.cut_left(34.0).center(32.0, 32.0), g::BACK, tr("Back"), Act::Open(What::Quick(Quick::Main)));
    h.cut_left(8.0);
    if let Some((on, act)) = switch {
        ui.toggle(h.cut_right(46.0), 0.0, 12.0, on, title, act);
    }
    ui.text(title, h, 15.0, 600, ui.c.text);
}

/// A tile with words: clicking it opens its expanded view when available, while clicking the round sign toggles it. `alone`:
/// it is a piece of glass itself, and no line of a module.
#[allow(clippy::too_many_arguments)]
fn wide(ui: &mut Ui, r: Rect, alone: bool, t: Tile, glyph: char, title: &str, sub: &str, on: bool, act: Act, more: Option<Act>) {
    let c = ui.c;
    let round = if alone { r.h / 2.0 } else { MODULE - 6.0 };
    if alone {
        ui.plate(r, round, c.card);
    }
    let has_toggle = !matches!(act, Act::Open(_) | Act::Url(_));
    let (card_act, icon_act) = match more {
        Some(m) if has_toggle => (m, Some(act)),
        _ => (act, None),
    };
    let s = ui.spot(r, &pair(title, sub), round, card_act);
    s.role = if icon_act.is_none() && has_toggle { Role::Toggle(on) } else { Role::Button };
    s.alt = page(t);
    let mut a = r.inset(if alone { 11.0 } else { 7.0 }, 0.0);
    let i = a.cut_left(38.0).center(38.0, 38.0);
    if on {
        ui.tinted(i, 19.0);
    } else {
        ui.flat(i, 19.0, c.track);
    }
    sign(ui, glyph, i, 18.0, if on { c.on_accent } else { c.text });
    if let Some(toggle) = icon_act {
        let icon = ui.spot(i, title, 19.0, toggle);
        icon.role = Role::Toggle(on);
        icon.alt = page(t);
    }
    a.cut_left(10.0);
    a.cut_right(3.0);
    ui.text(title, rect(a.x, a.cy() - 18.0, a.w, 18.0), 13.0, 600, c.text);
    ui.text(sub, rect(a.x, a.cy() + 0.5, a.w, 16.0), 11.5, 400, c.dim);
}

/// A round button with its label below it.
fn small(ui: &mut Ui, r: Rect, t: Tile, glyph: char, label: &str, on: Option<bool>, act: Act) {
    let c = ui.c;
    let lit = on == Some(true);
    let circle = rect(r.cx() - BUTTON / 2.0, r.y, BUTTON, BUTTON);
    if lit {
        ui.tinted(circle, BUTTON / 2.0);
    } else {
        ui.plate(circle, BUTTON / 2.0, c.card);
    }
    sign(ui, glyph, circle, 20.0, if lit { c.on_accent } else { c.text });
    ui.center(label, rect(r.x - 4.0, circle.bottom() + 3.0, r.w + 8.0, 16.0), 10.5, if lit { 600 } else { 500 }, if lit { c.text } else { c.dim });
    let cut = ui.p.measure(label, 10.5, 600) > r.w + 8.0;
    // The light is round like the button. What it is called stands below it, and counts as part of it.
    let s = ui.spot(circle, label, BUTTON / 2.0, act);
    (s.alt, s.reach) = (page(t), ((r.w - BUTTON) / 2.0, BUTTON_ROW - BUTTON));
    // Said once more only where there is not enough room for all of it.
    s.tip = cut.then(|| label.into());
    if let Some(v) = on {
        s.role = Role::Toggle(v);
    }
}

/// A sign as heavy as the words next to it. Those that the font has only as a thin outline are filled, and drawn by us.
fn sign(ui: &Ui, glyph: char, r: Rect, size: f32, col: Color) {
    let (x, y) = (r.cx(), r.cy());
    let shape = |all: &[(f32, f32)]| ui.p.solid(&all.iter().map(|p| (x + p.0 * size, y + p.1 * size)).collect::<Vec<_>>(), size * 0.07, col);
    match glyph {
        g::SUN => {
            ui.p.circle(x, y, size * 0.23, col);
            for i in 0..8 {
                let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                ui.p.circle(x + sin * size * 0.42, y + cos * size * 0.42, size * 0.062, col);
            }
        }
        g::BOLT => shape(&[(0.12, -0.5), (-0.34, 0.1), (-0.04, 0.1), (-0.12, 0.5), (0.34, -0.1), (0.04, -0.1)]),
        v if g::VOLUME.contains(&v) => {
            let waves = g::VOLUME.iter().position(|g| *g == v).unwrap_or(0);
            let left = [0.36, 0.25, 0.12, 0.0][waves] * size * 0.5;
            let body = [(-0.5, -0.15), (-0.32, -0.15), (-0.06, -0.38), (-0.06, 0.38), (-0.32, 0.15), (-0.5, 0.15)];
            ui.p.solid(&body.map(|p| (x + left + p.0 * size, y + p.1 * size)), size * 0.07, col);
            let (from, to) = if ui.p.mirrored() { (0.75 - 0.13, 0.75 + 0.13) } else { (0.25 - 0.13, 0.25 + 0.13) };
            for i in 0..waves {
                ui.p.arc(x + left - size * 0.06, y, size * (0.2 + 0.165 * i as f32), size * 0.085, from, to, col);
            }
        }
        // What is missing of the signal is still there, only faint.
        w if g::WIFI[1..4].contains(&w) => {
            ui.p.heavy(g::WIFI[4], r, size, col.alpha(0.35));
            ui.p.heavy(w, r, size, col);
        }
        _ => ui.p.heavy(glyph, r, size, col),
    }
}

pub fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Efficiency => tr("Efficiency"),
        Mode::Balanced => tr("Balanced"),
        Mode::Performance => tr("Performance"),
    }
}

fn wide_tile(ui: &mut Ui, r: Rect, alone: bool, t: Tile) {
    let st = ui.st;
    let n = &st.net;
    let open = |q: Quick| Act::Open(What::Quick(q));
    match t {
        Tile::Network => {
            let name = if n.name.is_empty() { tr("Not connected") } else { &n.name };
            match n.wifi {
                Some(on) if n.wireless || n.name.is_empty() => {
                    wide(ui, r, alone, t, if on { net_glyph(st) } else { g::WIFI[0] }, "Wi-Fi", if on { name } else { tr("Off") }, on, Act::Wifi(!on), Some(open(Quick::Wifi)))
                }
                w => {
                    let act = if w.is_some() { open(Quick::Wifi) } else { page(t) };
                    wide(ui, r, alone, t, net_glyph(st), tr("Network"), name, n.online, act, w.map(|_| open(Quick::Wifi)))
                }
            }
        }
        Tile::Bluetooth => {
            let on = n.bluetooth.unwrap_or(false);
            // Of several the one that needs charging first.
            let device = n.devices.iter().filter(|d| d.connected).min_by_key(|d| d.battery.unwrap_or(u8::MAX));
            let device = device.map(|d| d.battery.map_or(d.name.clone(), |v| format!("{} · {}", smooth_core::i18n::percent(v), d.name)));
            let sub = match &device {
                _ if n.bluetooth.is_none() => tr("Not available"),
                _ if !on => tr("Off"),
                Some(d) => d,
                None => tr("On"),
            };
            wide(ui, r, alone, t, g::BLUETOOTH, "Bluetooth", sub, on, Act::Bluetooth(!on), n.bluetooth.map(|_| open(Quick::Bluetooth)));
        }
        Tile::Sound => {
            let out = st.sound.devices.iter().find(|d| d.id == st.sound.device);
            let glyph = if out.is_some_and(|d| d.headphones) { g::HEADPHONES } else { g::SPEAKER };
            wide(ui, r, alone, t, glyph, tr("Sound"), out.map_or(tr("No output"), |d| &d.name), !st.sound.muted && out.is_some(), Act::Mute, Some(open(Quick::Sound)));
        }
        Tile::Power => {
            let plan = st.mode.map(mode_name).or(st.plans.iter().find(|p| p.active).map(|p| p.name.as_str())).unwrap_or("");
            let saver = st.battery.is_some_and(|b| b.saver) || st.mode == Some(Mode::Efficiency);
            wide(ui, r, alone, t, if saver { g::LEAF } else { g::BOLT }, tr("Power"), plan, saver, open(Quick::Power), Some(open(Quick::Power)));
        }
        Tile::Vpn => {
            let on = n.vpns.iter().find(|v| v.connected);
            let sub = match &n.dialing {
                Some((_, connect)) => under_way(*connect),
                None => on.map_or(tr("Not connected"), |v| &v.name),
            };
            wide(ui, r, alone, t, g::VPN, "VPN", sub, on.is_some(), dial(st), Some(open(Quick::Vpn)));
        }
        _ => {}
    }
}

fn small_tile(ui: &mut Ui, r: Rect, t: Tile) {
    let (st, dark) = (ui.st, ui.c.dark);
    let (mut glyph, mut name) = tile(t);
    let (on, act) = match t {
        Tile::Quiet => (Some(st.cfg.alerts.do_not_disturb), Act::Set(Rc::new(|c| c.alerts.do_not_disturb ^= true))),
        Tile::Focus => {
            let on = st.timer.as_ref().is_some_and(|t| t.focus);
            (Some(on), if on { Act::TimerStop } else { Act::Focus })
        }
        Tile::Theme => {
            name = if dark { tr("Dark") } else { tr("Light") };
            (Some(dark), Act::Set(Rc::new(move |c| c.look.theme = if dark { Theme::Light } else { Theme::Dark })))
        }
        Tile::Screenshot => (None, Act::Url("ms-screenclip:".into())),
        Tile::ColourPicker => (None, Act::ColorPicker),
        Tile::NightLight => (st.night, st.night.map_or(page(t), |on| Act::Night(!on))),
        Tile::DarkMode => (Some(st.all_dark), Act::AllDark(!st.all_dark)),
        Tile::Airplane => (st.net.airplane, st.net.airplane.map_or(page(t), |on| Act::Airplane(!on))),
        Tile::Hotspot => (st.net.hotspot, st.net.hotspot.map_or(page(t), |on| Act::Hotspot(!on))),
        // Windows lets nobody else switch it.
        Tile::BatterySaver => (st.battery.map(|b| b.saver), page(t)),
        Tile::Microphones => {
            let quiet = st.sound.quiet == Some(true);
            (glyph, name) = if quiet { (g::MIC_OFF, tr("Muted")) } else { (g::MIC_FULL, tr("Microphone")) };
            (st.sound.quiet, st.sound.quiet.map_or(page(t), |on| Act::Quiet(!on)))
        }
        Tile::Cast => (None, Act::Url("ms-settings-connectabledevices:devicediscovery".into())),
        Tile::Project => (None, Act::Url(smooth_platform::util::system("DisplaySwitch.exe"))),
        Tile::Accessibility => (None, page(t)),
        _ => return,
    };
    small(ui, r, t, glyph, name, on, act);
}

fn small_tiles(ui: &mut Ui, mut a: Rect) {
    let all = tiles(ui.st, false);
    let (rows, mut left) = (spread(all.len()), all.iter());
    // The rows are as wide as the modules above them. Fewer buttons are wider for that, as far as they still look like buttons.
    let w = across_glass(rows.first().map_or(ACROSS, |n| (*n).max(3)));
    for n in rows {
        let row = a.cut_top(BUTTON_ROW);
        for (r, t) in row.center(n as f32 * (w + GAP) - GAP, BUTTON_ROW).columns(n, GAP).into_iter().zip(&mut left) {
            small_tile(ui, r, *t);
        }
        a.cut_top(GAP);
    }
}

fn module(ui: &mut Ui, r: Rect, all: &[Tile]) {
    ui.plate(r, MODULE, ui.c.card);
    let mut a = r.inset(6.0, 6.0);
    let h = a.h / all.len() as f32;
    for t in all {
        wide_tile(ui, a.cut_top(h), false, *t);
    }
}

/// A slider with its title, and a sign at both of its ends. Returns what is left of the title's line.
fn gauge(ui: &mut Ui, r: Rect, title: &str, says: &str, v: f32, [low, high]: [char; 2], slide: Slide) -> Rect {
    let c = ui.c;
    ui.plate(r, MODULE, c.card);
    let mut a = r.inset(16.0, 0.0);
    let mut head = rect(a.x, r.y + 9.0, a.w, 20.0);
    let w = ui.p.measure(title, 12.5, 600) + 10.0;
    ui.text(title, head.cut_left(w), 12.5, 600, c.text);
    ui.text(says, head, 12.5, 400, c.dim);
    a = rect(a.x, r.y + 31.0, a.w, 26.0);
    sign(ui, low, a.cut_left(18.0), 15.0, c.dim);
    sign(ui, high, a.cut_right(20.0), 18.0, c.dim);
    let line = a.inset(10.0, 0.0);
    ui.thin(title, line.center(line.w, 7.0), v, false, Some(&slide));
    let s = ui.spot(line, title, 0.0, Act::Slide(slide));
    (s.role, s.glow, s.value) = (Role::Slider, None, v);
    head
}

/// Small and quiet, for what is seldom needed.
fn quiet(ui: &mut Ui, r: Rect, glyph: char, label: &str, act: Act) {
    sign(ui, glyph, r, 15.0, ui.c.dim);
    ui.spot(r, label, r.h / 2.0, act).tip = Some(label.into());
}
/// How the computer is, and what ends the work on it.
fn top(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    for (glyph, label, act) in
        [(g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power))), (g::GEAR, tr("Settings"), Act::Open(What::Settings(Page::General))), (g::LOCK, tr("Lock"), Act::Session(Session::Lock))]
    {
        quiet(ui, a.cut_right(TOP), glyph, label, act);
        a.cut_right(4.0);
    }
    a.cut_left(8.0);
    if let Some(b) = &st.battery {
        super::bar::battery(ui, a.cut_left(super::bar::BATTERY.0), b, battery_color(b, &c, c.text));
        a.cut_left(6.0);
        let left = b.minutes.map(|m| format!(" · {}", smooth_core::i18n::span(m as i64 * 60))).unwrap_or_default();
        let text = smooth_core::i18n::percent(b.percent) + &left;
        let w = ui.p.measure(&text, 12.5, 600) + 2.0;
        ui.text(&text, a.cut_left(w), 12.5, 600, c.dim);
        a.cut_left(14.0);
    }
    if let Some(m) = st.in_use.microphone.first() {
        ui.p.icon(g::MIC_FULL, a.cut_left(16.0), 14.0, c.warn);
        a.cut_left(4.0);
        let name = st.app_name(m);
        let whole = tr("{} is listening").replace("{}", &name);
        // Next to the battery there is often only room for the name.
        ui.text(if ui.p.measure(&whole, 12.5, 400) <= a.w { &whole } else { &name }, a, 12.5, 400, c.dim);
    } else if st.battery.is_none() {
        ui.text(tr("Quick settings"), a, 12.5, 600, c.dim);
    }
}

fn main(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    a = rect(a.x, a.y - 4.0, a.w, a.h + 4.0);
    top(ui, a.cut_top(TOP));
    a.cut_top(8.0);
    let all = tiles(st, true);
    let mut left = &all[..];
    for row in modules(st) {
        let r = a.cut_top(row.height());
        a.cut_top(GAP);
        let halves = r.columns(2, GAP);
        let mut take = |n: usize| {
            let (now, later) = left.split_at(n);
            left = later;
            now
        };
        match row {
            Row::Modules(n) => halves.into_iter().for_each(|r| module(ui, r, take(n))),
            Row::WithSong(n) => {
                module(ui, halves[0], take(n));
                super::home::small_song(ui, halves[1], MODULE);
            }
            Row::Apart(n) => r.columns(n, GAP).into_iter().zip(take(n)).for_each(|(r, t)| wide_tile(ui, r, true, *t)),
            Row::Song => super::home::small_song(ui, r, MODULE),
        }
    }
    let says = |s: String| if st.cfg.quick.percent { s } else { String::new() };
    if let Some(s) = brightness(st, ui.ctx) {
        gauge(ui, a.cut_top(GAUGE), tr("Brightness"), &says(percent(s.level)), s.level, [g::SUN; 2], Slide::Brightness(s.monitor));
        a.cut_top(GAP);
    }
    let loud = if st.sound.muted { 0.0 } else { st.sound.volume };
    let set = if st.sound.muted { tr("Muted").to_string() } else { says(percent(loud)) };
    let mut head = gauge(ui, a.cut_top(GAUGE), tr("Volume"), &set, loud, [g::VOLUME[0], g::VOLUME[3]], Slide::Volume);
    ui.out.spots.last_mut().unwrap().alt = Act::Open(What::Quick(Quick::Sound));
    a.cut_top(GAP);
    let label = tr("Volume mixer");
    let b = head.cut_right(22.0).center(26.0, 26.0);
    if st.mixer {
        ui.p.circle(b.cx(), b.cy(), 13.0, c.track);
    }
    quiet(ui, b, g::SLIDERS, label, Act::Mixer);
    ui.out.spots.last_mut().unwrap().role = Role::Toggle(st.mixer);

    // Use the tile area so the volume control and the tray stay under the pointer.
    let all = small_height(st);
    let room = a.h + GAP - drives_height(st) - tray_height(st);
    let area = a.cut_top(all.min(room.max(BUTTON_ROW + GAP)) - GAP);
    a.cut_top(GAP);
    if st.mixer {
        ui.plate(area, MODULE, c.card);
        ui.out.body = Some((area.inset(12.0, 8.0), session_height(st)));
    } else if room < all - 1.0 {
        // A low screen has no room for all of them at once.
        ui.out.body = Some((area, all - GAP));
    } else {
        small_tiles(ui, area);
    }
    for d in drives(st) {
        drive(ui, a.cut_top(52.0), d);
        a.cut_top(GAP);
    }
    let icons = tray(st);
    if !icons.is_empty() {
        let r = a.cut_top(tray_height(st) - GAP);
        ui.plate(r, MODULE, c.card);
        let mut r = r.inset(8.0, 0.0);
        let mut head = r.cut_top(36.0).inset(8.0, 0.0);
        quiet(ui, head.cut_right(22.0).center(26.0, 26.0), g::PIN, tr("Pin icons"), Act::Open(What::Quick(Quick::Tray)));
        ui.text(tr("In the background"), head, 12.5, 600, c.text);
        tray_rows(ui, &mut r, &icons, TRAY_COLS);
    }
}

/// A click opens it, the button lets go of it.
fn drive(ui: &mut Ui, r: Rect, d: &Drive) {
    let c = ui.c;
    let (name, going) = (d.name(), ui.st.ejecting.contains(&d.number));
    let free = || d.free().map(|n| tr("{} free").replace("{}", &bytes(n))).unwrap_or_default();
    let sub = if going { tr("Ejecting…").into() } else { free() };
    ui.plate(r, r.h / 2.0, c.card);
    let mut q = r.inset(18.0, 0.0);
    sign(ui, g::USB, q.cut_left(20.0), 17.0, c.text);
    q.cut_left(12.0);
    let label = tr("Eject");
    let b = q.cut_right(ui.p.measure(label, 12.0, 600) + 24.0);
    let b = b.center(b.w, 28.0);
    q.cut_right(8.0);
    ui.text(&name, if sub.is_empty() { q } else { rect(q.x, q.y + 8.0, q.w, 19.0) }, 13.0, 600, c.text);
    ui.text(&sub, rect(q.x, q.y + 26.0, q.w, 16.0), 11.5, 400, c.dim);
    if let Some(first) = d.disks.first().filter(|_| !going) {
        ui.spot(r, &name, r.h / 2.0, Act::Url(format!("{}:\\", first.letter))).detail = sub;
        ui.plate(b, b.h / 2.0, c.track);
        ui.center(label, b, 12.0, 600, c.text);
        ui.spot(b, &pair(label, name), b.h / 2.0, Act::Eject(d.number));
    }
}

/// What the battery is doing, in words.
pub fn battery(b: &smooth_platform::power::Battery) -> String {
    if b.charging {
        tr("Charging").to_string()
    } else if b.plugged {
        tr("Plugged in").to_string()
    } else {
        b.minutes.map_or(tr("On battery").to_string(), |m| tr("{} left").replace("{}", &smooth_core::i18n::span(m as i64 * 60)))
    }
}

fn wifi(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let on = st.net.wifi.unwrap_or(false);
    head(ui, &mut a, "Wi-Fi", st.net.wifi.map(|on| (on, Act::Wifi(!on))));
    let mut foot = a.cut_bottom(36.0);
    if on {
        let refresh = foot.cut_left(132.0);
        foot.cut_left(8.0);
        if st.net.scanning {
            ui.button(refresh, None, tr("Refreshing…"), Kind::Quiet, Act::None).glow = None;
        } else {
            ui.button(refresh, Some(g::REFRESH), tr("Refresh"), Kind::Normal, Act::RefreshWifi);
        }
    }
    ui.button(foot, None, tr("Network settings"), Kind::Normal, Act::Url("ms-settings:network-wifi".into()));
    a.cut_bottom(10.0);
    if !on {
        ui.empty(a, g::WIFI[0], tr("Wi-Fi is off"), "");
    } else if st.net.blocked {
        ui.empty(rect(a.x, a.y, a.w, a.h - 40.0), g::PLACE, tr("Windows hides the network list"), tr("Allow location access for desktop apps"));
        ui.button(rect(a.cx() - 90.0, a.bottom() - 110.0, 180.0, 34.0), None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-location".into()));
    } else if st.net.networks.is_empty() {
        ui.empty(a, g::WIFI[4], tr("Looking for networks…"), "");
    } else {
        let more = st.wifi_ask.is_some() as usize + st.net.networks.iter().filter(|w| opened(st, w)).count();
        ui.out.body = Some((a, st.net.networks.len() as f32 * 48.0 + more as f32 * 46.0));
    }
}

/// What a click on a paired device does. Only headphones and speakers can be asked, and one that was asked is left alone
/// until it has answered. Windows knows more about the others.
fn device(st: &State, d: &Bluetooth) -> Option<Act> {
    match st.net.asked(d) {
        Some(a) if !a.failed => None,
        _ if d.audio => Some(Act::Device(d.container, !d.connected)),
        _ => Some(Act::Url(DEVICES.into())),
    }
}

/// Whether there are buttons under a network: when the one in use was clicked, and when a saved one could not be joined.
/// Its password may have changed, and Windows asks for the new one only after the old one is forgotten.
fn opened(st: &State, w: &Wifi) -> bool {
    let is = |n: &Option<String>| n.as_deref() == Some(&w.ssid);
    !is(&st.net.joining) && if w.connected { is(&st.wifi_open) } else { w.known && is(&st.net.failed) }
}

/// What a click on a network does. The one in use is not given up before somebody has seen what the button says,
/// and one that is being joined is left alone.
fn click(st: &State, w: &Wifi) -> Option<Act> {
    match () {
        _ if st.net.joining.as_deref() == Some(&w.ssid) => None,
        _ if w.connected => Some(Act::Network(w.ssid.clone())),
        _ => Some(Act::Connect(w.ssid.clone(), w.secure && !w.known)),
    }
}

/// What a click on the tile does: with a single VPN there is nothing to choose.
fn dial(st: &State) -> Act {
    let all = &st.net.vpns;
    match (all.iter().find(|v| v.connected), all.as_slice()) {
        _ if st.net.dialing.is_some() => Act::Open(What::Quick(Quick::Vpn)),
        (Some(v), _) => Act::Vpn(v.name.clone(), false),
        (_, [v]) => Act::Vpn(v.name.clone(), true),
        (_, []) => page(Tile::Vpn),
        _ => Act::Open(What::Quick(Quick::Vpn)),
    }
}

fn bluetooth(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let on = st.net.bluetooth.unwrap_or(false);
    head(ui, &mut a, "Bluetooth", st.net.bluetooth.map(|on| (on, Act::Bluetooth(!on))));
    let foot = a.cut_bottom(36.0);
    ui.button(foot, Some(g::ADD), tr("Devices"), Kind::Normal, Act::Url(DEVICES.into()));
    a.cut_bottom(10.0);
    if !on {
        ui.empty(a, g::BLUETOOTH, tr("Bluetooth is off"), "");
    } else if st.net.devices.is_empty() {
        ui.empty(a, g::BLUETOOTH, tr("No paired devices"), "");
    } else {
        ui.out.body = Some((a, st.net.devices.len() as f32 * 48.0));
    }
}

fn power(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    head(ui, &mut a, tr("Power"), None);
    if let Some(b) = &st.battery {
        let mut r = a.cut_top(64.0);
        a.cut_top(12.0);
        ui.card(r);
        r = r.inset(16.0, 0.0);
        let ring = r.cut_left(44.0);
        let col = battery_color(b, &c, c.good);
        ui.ring("battery", ring, 18.0, 4.5, b.percent as f32 / 100.0, col, c.track);
        r.cut_left(12.0);
        ui.text(&smooth_core::i18n::percent(b.percent), rect(r.x, r.cy() - 21.0, r.w, 22.0), 17.0, 600, c.text);
        ui.text(&battery(b), rect(r.x, r.cy() + 2.0, r.w, 18.0), 12.5, 400, c.dim);
    }
    if let Some(m) = st.mode {
        ui.text(tr("Mode"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
        let items: Vec<_> = [Mode::Efficiency, Mode::Balanced, Mode::Performance].into_iter().map(|x| (mode_name(x).to_string(), x == m, Act::Mode(x))).collect();
        ui.segments(a.cut_top(40.0), &items);
        a.cut_top(12.0);
    }
    ui.text(tr("Plan"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
    ui.button(a.cut_bottom(36.0), None, tr("Power settings"), Kind::Normal, Act::Url("ms-settings:powersleep".into()));
    a.cut_bottom(8.0);
    ui.out.body = Some((a, st.plans.len() as f32 * 42.0));
}

fn choice(ui: &mut Ui, r: Rect, label: &str, on: bool, act: Act) {
    let c = ui.c;
    if on {
        ui.flat(r, 14.0, c.track);
    }
    let mut a = r.inset(14.0, 0.0);
    if on {
        ui.p.icon(g::CHECK, a.cut_right(20.0), 13.0, c.accent);
    }
    ui.text(label, a, 13.0, if on { 600 } else { 400 }, c.text);
    ui.spot(r, label, 14.0, act).role = Role::Radio(on);
}

pub fn body(ui: &mut Ui, q: Quick) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    match q {
        // The words of the song, if they are shown.
        Quick::Song => super::home::body(ui),
        Quick::Tray => {
            for i in every_tray(st) {
                let r = a.cut_top(46.0).inset(0.0, 2.0);
                let key = st.tray[i].pin_key.clone();
                let label = tray_label(st, i);
                let on = st.cfg.bar.tray_pins.contains(&key);
                let hidden = st.cfg.bar.tray_hidden.contains(&key);
                let mut row = r.inset(12.0, 0.0);
                if hidden {
                    let label = tr("Show again");
                    let w = ui.p.measure(label, 13.0, 600) + 24.0;
                    ui.button(row.cut_right(w).center(w, 28.0), None, label, Kind::Normal, toggle_hidden(key));
                    row.cut_right(8.0);
                } else {
                    ui.toggle(r, 12.0, 13.0, on, &label, toggle_pin(key.clone()));
                    row.cut_right(50.0);
                    ui.icon_button(row.cut_right(28.0).center(28.0, 28.0), g::HIDE, tr("Hide this icon"), toggle_hidden(key)).tip = Some(tr("Hide this icon").into());
                    row.cut_right(6.0);
                }
                ui.picture(&IconRef::File(format!("tray:{i}")), row.cut_left(22.0).center(16.0, 16.0));
                row.cut_left(10.0);
                ui.text(&label, row, 13.0, 500, if hidden { c.dim } else { c.text });
            }
        }
        Quick::Wifi => {
            for w in &st.net.networks {
                let r = a.cut_top(48.0).inset(0.0, 2.0);
                let act = click(st, w);
                let joining = act.is_none();
                if let Some(act) = act {
                    ui.spot(r, &w.ssid, 12.0, act).role = Role::Radio(w.connected);
                }
                let mut r = r.inset(12.0, 0.0);
                ui.p.icon(g::WIFI[(w.signal as usize / 25).clamp(1, 4)], r.cut_left(20.0), 16.0, if w.connected { c.accent } else { c.text });
                r.cut_left(12.0);
                if w.secure {
                    ui.p.icon(g::LOCK, r.cut_right(18.0), 11.0, c.faint);
                }
                if joining {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 600, c.text);
                    ui.text(tr("Connecting…"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.dim);
                } else if w.connected {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 600, c.text);
                    ui.text(tr("Connected"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.dim);
                } else if st.net.failed.as_deref() == Some(&w.ssid) {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 400, c.text);
                    ui.text(tr("Could not connect"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.warn);
                } else {
                    ui.text(&w.ssid, r, 13.0, 400, c.text);
                }
                if opened(st, w) {
                    let mut f = a.cut_top(46.0).inset(0.0, 4.0);
                    if st.wifi_forget.as_deref() == Some(&w.ssid) {
                        ui.button(f.cut_right(84.0), None, tr("Forget"), Kind::Primary, Act::Forget(w.ssid.clone()));
                        f.cut_right(8.0);
                        ui.button(f.cut_right(84.0), None, tr("Cancel"), Kind::Normal, Act::AskForget(None));
                        f.cut_right(8.0);
                        f.cut_left(12.0);
                        ui.text(tr("Forget this network?"), f, 13.0, 400, c.text);
                    } else {
                        if w.connected {
                            let half = if w.known { (f.w - 8.0) / 2.0 } else { f.w };
                            ui.button(f.cut_left(half), None, tr("Disconnect"), Kind::Normal, Act::Disconnect);
                            f.cut_left(8.0);
                        }
                        if w.known {
                            ui.button(f, None, tr("Forget"), Kind::Normal, Act::AskForget(Some(w.ssid.clone())));
                        }
                    }
                }
                if st.wifi_ask.as_deref() == Some(&w.ssid) {
                    let mut f = a.cut_top(46.0).inset(0.0, 4.0);
                    ui.button(f.cut_right(90.0), None, tr("Connect"), Kind::Primary, Act::Submit(Field::WifiPassword));
                    f.cut_right(4.0);
                    let eye = f.cut_right(34.0);
                    ui.icon_button(eye, if st.wifi_show { g::HIDE } else { g::SEE }, tr("Show password"), Act::ShowPassword).role = Role::Toggle(st.wifi_show);
                    f.cut_right(4.0);
                    ui.field(f, Field::WifiPassword, tr("Password"), Some(g::KEY), 13.0);
                }
            }
        }
        Quick::Bluetooth => {
            for d in &st.net.devices {
                let r = a.cut_top(48.0).inset(0.0, 2.0);
                let (sub, col) = match st.net.asked(d) {
                    Some(a) if !a.failed => (under_way(a.connect), c.dim),
                    Some(a) => (if a.connect { tr("Could not connect") } else { tr("That did not work") }, c.warn),
                    None => (if d.connected { tr("Connected") } else { tr("Paired") }, c.dim),
                };
                line(ui, r, (Tile::Bluetooth, device_glyph(d.kind)), &d.name, (sub, col), d.connected, d.battery, device(st, d));
            }
        }
        Quick::Vpn => {
            for v in &st.net.vpns {
                let r = a.cut_top(48.0).inset(0.0, 2.0);
                let (sub, act) = match &st.net.dialing {
                    Some((name, connect)) if *name == v.name => (under_way(*connect), None),
                    _ => (if v.connected { tr("Connected") } else { tr("Not connected") }, Some(Act::Vpn(v.name.clone(), !v.connected))),
                };
                line(ui, r, (Tile::Vpn, g::VPN), &v.name, (sub, c.dim), v.connected, None, act);
            }
        }
        Quick::Sound => {
            // Windows also has spatial sound, and an output of its own for each app.
            part(ui, a.cut_top(28.0), tr("Play through"), "ms-settings:sound");
            for d in &st.sound.devices {
                let r = a.cut_top(44.0).inset(0.0, 2.0);
                choice(ui, r, &d.name, d.id == st.sound.device, Act::Output(d.id.clone()));
            }
            a.cut_top(12.0);
            part(ui, a.cut_top(28.0), tr("Apps"), "ms-settings:apps-volume");
            a.cut_top(4.0);
            sessions(ui, a);
        }
        Quick::Power => {
            for p in &st.plans {
                choice(ui, a.cut_top(42.0).inset(0.0, 2.0), &p.name, p.active, Act::Plan(p.id));
            }
        }
        Quick::Main if st.mixer => sessions(ui, a),
        Quick::Main => small_tiles(ui, a),
    }
}

/// A heading with the way to the page of Windows that can do more.
fn part(ui: &mut Ui, r: Rect, title: &str, page: &str) {
    let mut r = r.inset(4.0, 0.0);
    let more = tr("Windows settings");
    let b = ui.icon_button(r.cut_right(28.0).center(28.0, 28.0), g::SETTINGS, &pair(title, more), Act::Url(page.into()));
    b.tip = Some(more.into());
    ui.text(title, r, 12.5, 600, ui.c.dim);
}

fn under_way(connect: bool) -> &'static str {
    if connect {
        tr("Connecting…")
    } else {
        tr("Disconnecting…")
    }
}
/// Something that can be connected, and how things stand. Without anything to do it is left alone.
#[allow(clippy::too_many_arguments)]
fn line(ui: &mut Ui, r: Rect, (t, glyph): (Tile, char), name: &str, (sub, col): (&str, Color), on: bool, battery: Option<u8>, act: Option<Act>) {
    let c = ui.c;
    let mut q = r.inset(12.0, 0.0);
    ui.p.icon(glyph, q.cut_left(20.0), 15.0, if on { c.accent } else { c.dim });
    q.cut_left(12.0);
    match &act {
        Some(Act::Device(_, connect) | Act::Vpn(_, connect)) => {
            let label = if *connect { tr("Connect") } else { tr("Disconnect") };
            let b = q.cut_right(ui.p.measure(label, 12.0, 600) + 22.0);
            let b = b.center(b.w, 28.0);
            ui.plate(b, b.h / 2.0, c.track);
            ui.center(label, b, 12.0, 600, c.text);
        }
        Some(_) => ui.p.icon(g::RIGHT, q.cut_right(12.0), 11.0, c.faint),
        None => {}
    }
    if let Some(b) = battery {
        q.cut_right(if act.is_some() { 10.0 } else { 0.0 });
        ui.right(&smooth_core::i18n::percent(b), q.cut_right(44.0), 12.5, 600, device_color(b, &c));
    }
    q.cut_right(8.0);
    ui.text(name, rect(q.x, q.y + 4.0, q.w, 20.0), 13.0, 600, c.text);
    ui.text(sub, rect(q.x, q.y + 22.0, q.w, 16.0), 11.5, 400, col);
    if let Some(act) = act {
        let s = ui.spot(r, name, 12.0, act);
        s.detail = sub.into();
        s.alt = page(t);
    }
}

fn session_height(st: &State) -> f32 {
    st.sound.sessions.len().max(1) as f32 * 56.0
}

fn sessions(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if st.sound.sessions.is_empty() {
        ui.text(tr("Nothing is playing"), a.cut_top(40.0).inset(4.0, 0.0), 13.0, 400, c.faint);
    }
    for s in &st.sound.sessions {
        let mut r = a.cut_top(56.0).inset(4.0, 2.0);
        let name = if s.exe.is_empty() { tr("System sounds").to_string() } else { st.app_name(&s.exe) };
        let i = r.cut_left(32.0).center(30.0, 30.0);
        if s.exe.is_empty() {
            ui.p.icon(g::SPEAKER, i, 18.0, c.dim);
        } else {
            ui.picture(&IconRef::App(s.exe.clone()), i);
        }
        ui.spot(i, &format!("{} {name}", if s.muted { tr("Unmute") } else { tr("Mute") }), 9.0, Act::MuteApp(s.exe.clone(), !s.muted)).role = Role::Toggle(s.muted);
        r.cut_left(12.0);
        let mut top = r.cut_top(24.0);
        ui.right(&if s.muted { tr("Muted").to_string() } else { percent(s.volume) }, top.cut_right(64.0), 11.5, 400, c.dim);
        ui.text(&name, top, 12.5, 600, c.text);
        let line = r.cut_top(18.0);
        let v = if s.muted { 0.0 } else { s.volume };
        let slide = Slide::App(s.exe.clone());
        ui.thin(&name, line.center(line.w, 6.0), v, false, Some(&slide));
        let s = ui.spot(line, &name, 0.0, Act::Slide(slide));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_paired_device_answers_a_click() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let (phones, mouse) = (Bluetooth { container: 1, audio: true, ..Default::default() }, Bluetooth { container: 2, ..Default::default() });
        assert!(matches!(device(&st, &phones), Some(Act::Device(1, true))));
        assert!(matches!(device(&st, &Bluetooth { connected: true, ..phones.clone() }), Some(Act::Device(_, false))));
        assert!(matches!(device(&st, &mouse), Some(Act::Url(u)) if u == DEVICES));
        let asked = |failed| vec![smooth_platform::net::Asked { device: 1, connect: true, failed }];
        st.net.asked = asked(false);
        assert!(device(&st, &phones).is_none() && device(&st, &mouse).is_some());
        st.net.asked = asked(true);
        assert!(matches!(device(&st, &phones), Some(Act::Device(_, true))));
    }
    #[test]
    fn mixer_keeps_volume_and_tray_in_place() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let closed = size(&st, ctx, Quick::Main);
        st.mixer = true;
        assert_eq!(size(&st, ctx, Quick::Main), closed);
        assert_eq!(session_height(&st), 56.0);
        st.sound.sessions = vec![smooth_platform::audio::Session { exe: String::new(), volume: 0.5, muted: false, playing: true }; 10];
        assert_eq!(size(&st, ctx, Quick::Main), closed);
        assert_eq!(session_height(&st), 560.0);
    }
    #[test]
    fn project_opens_the_windows_chooser_and_offers_display_settings() {
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.quick.tiles = vec![Tile::Project];
        let ctx = screen(1080.0);
        let out = Easel::new().draw(&st, ctx, size(&st, ctx, Quick::Main), |ui| draw(ui, Quick::Main));
        let spot = out.spots.iter().find(|s| s.label == tr("Project")).unwrap();
        assert!(matches!(spot.role, Role::Button));
        assert!(matches!(&spot.act, Act::Url(path) if path == &smooth_platform::util::system("DisplaySwitch.exe")));
        assert!(matches!(&spot.alt, Act::Url(url) if url == "ms-settings:display"));
    }
    #[test]
    fn every_tile_that_was_chosen_is_there_and_answers() {
        use crate::ui::tests::{screen, state, Easel};
        let easel = Easel::new();
        let mut st = state();
        st.battery = Some(smooth_platform::power::Battery { percent: 78, charging: false, plugged: false, saver: false, minutes: None });
        let ctx = screen(1080.0);
        for n in 0..=Tile::ALL.len() {
            st.cfg.quick.tiles = Tile::ALL[..n].to_vec();
            let (w, h) = size(&st, ctx, Quick::Main);
            let out = easel.draw(&st, ctx, (w, h), |ui| draw(ui, Quick::Main));
            // Whatever is chosen, the last row ends where the panel does. A slider is a little lower than its module.
            let end = out.spots.iter().map(|s| if s.r.h == BUTTON { s.r.y + BUTTON_ROW } else { s.r.bottom() }).fold(0.0, f32::max);
            assert!((end - (h - PAD)).abs() < 9.5, "{end} of {h} with {n}");
            let slider = out.spots.iter().find(|s| matches!(s.act, Act::Slide(Slide::Volume))).unwrap().r;
            let above = out.spots.iter().filter(|s| s.r.bottom() <= slider.y && s.r.w > 100.0).count();
            let below = out.spots.iter().filter(|s| s.r.y >= slider.bottom() && (s.r.h - BUTTON).abs() < 0.1).count();
            let wide = Tile::ALL[..n].iter().filter(|t| t.wide()).count();
            assert_eq!((above, below), (wide, n - wide));
        }
        // On a low screen they are in a list.
        let ctx = screen(440.0);
        let (w, h) = size(&st, ctx, Quick::Main);
        let out = easel.draw(&st, ctx, (w, h), |ui| draw(ui, Quick::Main));
        let (area, whole) = out.body.unwrap();
        assert!(area.bottom() <= h - PAD + 1.0);
        let list = easel.draw(&st, ctx, (area.w, whole), |ui| body(ui, Quick::Main));
        assert!(area.h < whole && (list.spots.last().unwrap().r.y + BUTTON_ROW - whole).abs() < 0.1);
    }
    #[test]
    fn wide_tile_opens_details_on_body_and_toggles_on_icon() {
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.quick.tiles = vec![Tile::Sound];
        let ctx = screen(1080.0);
        let out = Easel::new().draw(&st, ctx, size(&st, ctx, Quick::Main), |ui| draw(ui, Quick::Main));
        let card = out.spots.iter().find(|s| s.r.w > 100.0 && matches!(s.act, Act::Open(What::Quick(Quick::Sound)))).unwrap();
        let hit = |x, y| out.spots.iter().rfind(|s| s.r.contains(x, y)).map(|s| &s.act);
        // Clicking the round icon on the left mutes; clicking anywhere else on the card opens Sound.
        assert!(matches!(hit(card.r.x + 29.0, card.r.cy()), Some(Act::Mute)));
        assert!(matches!(hit(card.r.cx(), card.r.cy()), Some(Act::Open(What::Quick(Quick::Sound)))));
        assert!(matches!(hit(card.r.right() - 12.0, card.r.cy()), Some(Act::Open(What::Quick(Quick::Sound)))));
    }
}
