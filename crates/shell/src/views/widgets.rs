//! The panels that open above the smaller islands.
use super::bar::*;
use crate::state::*;
use crate::ui::*;
use smooth_compose::parts::Plate;
use smooth_compose::Align;
use smooth_core::color::{rgb, Color, Palette};
use smooth_core::config::{Count, Island, PlayerPreview, Showing, Units};
use smooth_core::date::{Date, DAY};
use smooth_core::feeds::air_level;
use smooth_core::gpu::At;
use smooth_core::i18n::{capital, pair, plural, span, tr, weekday, weekday_short};
use smooth_core::usage::{seats, Plan, Window};
use smooth_core::{rect, Rect};
use smooth_platform::media::{Button, Cmd, Player};
use smooth_platform::stats::{By, Gpu};
use smooth_platform::wins::Win;

const PAD: f32 = 18.0;
const TOP: usize = 6;
const TRANSPORT: f32 = 44.0;
/// How high the picture of a window is, what the glass leaves around it, and the line with its name below.
const SHOT: f32 = 132.0;
const MARGIN: f32 = 10.0;
const NAME: f32 = 32.0;
/// The cover of a song below the pictures, and that of one on its own with the room for its words.
const COVER: f32 = 44.0;
const ALONE: (f32, f32) = (300.0, 92.0);

/// The picture is as wide as its window is for that height. A very narrow or wide one is cut off.
fn shot_width(st: &State, h: isize) -> f32 {
    (SHOT * st.shape(h).clamp(1.0, 2.2)).round()
}
/// How round it is, so that it turns around the same point as the glass.
pub fn shot_radius(st: &State) -> f32 {
    (super::radius(st, &What::Windows(String::new()), (400.0, 400.0)) - MARGIN).max(4.0)
}
pub fn carried_size(st: &State, h: isize) -> (f32, f32) {
    (shot_width(st, h) + 2.0 * MARGIN, MARGIN + SHOT + NAME)
}
/// How wide the pictures of these windows are, row by row: not so many in one that they cover the icon at an upright bar.
fn abreast(st: &State, ctx: Ctx, list: &[&Win]) -> Vec<Vec<f32>> {
    let wide: Vec<f32> = list.iter().map(|w| shot_width(st, w.hwnd)).collect();
    let widest = wide.iter().copied().fold(1.0, f32::max) + MARGIN;
    let most = if st.cfg.bar.edge.upright() { (((ctx.w - crate::layout::strip(st) - 36.0) / widest) as usize).clamp(1, 4) } else { 4 };
    wide.chunks(most).map(<[f32]>::to_vec).collect()
}

/// Where everything is in the panel of an app.
struct Stand<'a> {
    size: (f32, f32),
    /// The windows with a picture. A single one that plays needs no name, as the song says it.
    shots: Vec<(&'a Win, Rect)>,
    named: bool,
    /// The song and the window it comes from.
    song: Option<(&'a Win, Rect)>,
    keys: Option<Rect>,
}
fn stand<'a>(st: &State, ctx: Ctx, id: &str, list: &[&'a Win]) -> Stand<'a> {
    let song = sings(st, list, id);
    let shown: Vec<&Win> = list.iter().copied().filter(|w| song != Some((w.hwnd, Song::Alone))).collect();
    let from = song.and_then(|s| list.iter().copied().find(|w| w.hwnd == s.0));
    let has_keys = preview_player(st, id).is_some();
    if let Some(w) = from.filter(|_| shown.is_empty()) {
        let r = rect(MARGIN, MARGIN, ALONE.0, ALONE.1);
        let words = r.w - r.h - 14.0;
        return Stand { size: (r.w + 2.0 * MARGIN, r.h + 2.0 * MARGIN), shots: vec![], named: false, song: Some((w, r)), keys: Some(rect(r.right() - words, r.bottom() - 36.0, words, 36.0)) };
    }
    let named = from.is_none() || list.len() > 1;
    let rows = abreast(st, ctx, &shown);
    let across = |row: &[f32]| row.iter().map(|w| w + MARGIN).sum::<f32>() - MARGIN;
    let wide = rows.iter().map(|r| across(r)).fold(if from.is_some() { 200.0 } else { 130.0 }, f32::max);
    // Cover, words and keys in one line where there is room for them.
    let line = named && wide >= ALONE.0;
    let name = if named { NAME } else { MARGIN };
    let below = match (from, has_keys) {
        (Some(_), _) if line => COVER + MARGIN,
        (Some(_), _) => COVER + TRANSPORT,
        (None, true) => TRANSPORT,
        (None, false) => 0.0,
    };
    let n = rows.len().max(1) as f32;
    let high = (n * (SHOT + name) + MARGIN + below).min(ctx.h - 90.0);
    let step = (high - MARGIN - below) / n;
    let places = rows.iter().enumerate().flat_map(|(i, row)| {
        let mut x = MARGIN + ((wide - across(row)) / 2.0).round();
        row.iter().map(move |w| {
            x += w + MARGIN;
            rect(x - w - MARGIN, MARGIN + i as f32 * step, *w, (step - name).max(0.0))
        })
    });
    let all = rect(MARGIN, high - below, wide, below);
    let keys = has_keys.then(|| if line && from.is_some() { rect(all.right() - 128.0, all.y, 128.0, COVER) } else { rect(all.x, all.bottom() - TRANSPORT, all.w, TRANSPORT) });
    let words = if line { all.w - 138.0 } else { all.w };
    Stand { size: (wide + 2.0 * MARGIN, high), shots: shown.iter().copied().zip(places).collect(), named, song: from.map(|w| (w, rect(all.x, all.y, words, COVER))), keys }
}

pub fn size(st: &State, ctx: Ctx, w: &What) -> (f32, f32) {
    let max = ctx.h - 90.0;
    match w {
        What::Weather => (400.0, WEATHER + forecast(st, max) as f32 * FORECAST),
        What::Windows(id) => stand(st, ctx, id, &st.windows_on(id, ctx.monitor)).size,
        What::Widget(i) => match i {
            Island::Memory | Island::Cpu => (340.0, PAD * 2.0 + 30.0 + 92.0 + 34.0 + TOP as f32 * 38.0),
            Island::Gpu => (340.0, (PAD * 2.0 + 30.0 + 92.0 + CARD + st.stats.gpus.len().saturating_sub(1) as f32 * OTHER + 34.0 + TOP as f32 * 38.0).min(max)),
            Island::Network => (340.0, PAD * 2.0 + 30.0 + 150.0 + 66.0),
            Island::Disk => (330.0, PAD * 2.0 + 34.0 + st.stats.disks.len().max(1) as f32 * 72.0 + 40.0),
            Island::Ai => (404.0, (PAD * 2.0 + 34.0 + if plans(st).next().is_none() { 210.0 } else { plans_height(st) }).min(max)),
            Island::Github if st.github.is_empty() => (400.0, 260.0),
            Island::Github => (400.0, PAD * 2.0 + 30.0 + 56.0 + 12.0 + 7.0 * week(400.0 - PAD * 2.0) - 3.0),
            Island::ScreenTime => (350.0, PAD * 2.0 + 40.0 + 60.0 + 118.0 + 8.0 + 6.0 * 38.0),
            Island::Wallpaper => (440.0, 460.0f32.min(max)),
            Island::Tray => super::quick::tray_size(st, ctx),
            Island::Apps => {
                let n = st.tasks_on(ctx.monitor).len().saturating_sub(ctx.apps).max(1);
                (n.min(5) as f32 * 84.0 + 24.0, (n.div_ceil(5) as f32 * 86.0 + 24.0).min(max))
            }
            _ => (300.0, 200.0),
        },
        _ => (300.0, 200.0),
    }
}

fn title(ui: &mut Ui, a: &mut Rect, s: &str, right: &str) {
    let mut h = a.cut_top(24.0);
    a.cut_top(6.0);
    let w = ui.p.measure(right, 12.5, 400) + 4.0;
    ui.right(right, h.cut_right(w), 12.5, 400, ui.c.dim);
    ui.text(s, h, 15.0, 600, ui.c.text);
}

/// The same with a way to the Task Manager, for those who want to know more.
fn meter_title(ui: &mut Ui, a: &mut Rect, s: &str, right: &str) {
    ui.icon_button(rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0), g::SPEED, tr("Task Manager"), Act::Url(smooth_platform::util::system("taskmgr.exe")));
    let mut t = rect(a.x, a.y, a.w - 34.0, a.h);
    title(ui, &mut t, s, right);
    *a = rect(a.x, t.y, a.w, t.h);
}

pub fn draw(ui: &mut Ui, w: &What) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let i = match w {
        What::Weather => return weather(ui, a),
        What::Windows(id) => return app_windows(ui, id),
        What::Carried(h) => {
            if let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) {
                let a = ui.p.area();
                preview(ui, w, rect(MARGIN, MARGIN, a.w - 2.0 * MARGIN, a.h - MARGIN - NAME));
                ui.center(&w.title, rect(MARGIN, a.h - NAME, a.w - 2.0 * MARGIN, NAME), 12.0, 500, ui.c.text);
            }
            return;
        }
        What::Widget(Island::Tray) => return super::quick::tray_panel(ui),
        What::Widget(i) => *i,
        _ => return,
    };
    match i {
        Island::Memory => {
            let s = &st.stats;
            meter_title(ui, &mut a, tr("Memory"), &format!("{} / {}", bytes(s.mem_used), bytes(s.mem_total)));
            big(ui, &mut a, part(s.mem_used, s.mem_total), tr("in use"));
            top(ui, a, By::Memory);
        }
        Island::Cpu => {
            let up = if st.stats.uptime > 0 { tr("Up for {}").replace("{}", &span(st.stats.uptime)) } else { String::new() };
            meter_title(ui, &mut a, tr("Processor"), &up);
            lately(ui, &mut a, st.stats.cpu, &st.cpu, "");
            top(ui, a, By::Cpu);
        }
        Island::Gpu => {
            meter_title(ui, &mut a, tr("Graphics card"), "");
            let Some((g, others)) = st.stats.gpus.split_first() else {
                return ui.empty(a, g::INFO, tr("No graphics card found"), "");
            };
            lately(ui, &mut a, g.load, st.gpu.of(g.id), doing(g.at));
            let r = a.cut_top(CARD);
            card(ui, rect(r.x, r.y - 4.0, r.w, r.h - 4.0), g);
            for g in others {
                let r = a.cut_top(OTHER);
                other(ui, rect(r.x, r.y, r.w, r.h - 8.0), g);
            }
            top(ui, a, By::Gpu);
        }
        Island::Network => {
            let bar = &st.cfg.bar;
            let name = if bar.adapter.is_empty() { &st.net.name } else { &st.stats.adapter };
            meter_title(ui, &mut a, tr("Network"), if name.is_empty() { tr("Not connected") } else { name });
            let r = a.cut_top(138.0);
            a.cut_top(12.0);
            ui.card(r);
            let peak = st.traffic.iter().flat_map(|t| [t.0, t.1]).fold(64.0 * 1024.0, f32::max);
            for (k, col) in [(0, c.accent), (1, c.good)] {
                let mut h: Vec<f32> = st.traffic.iter().map(|t| if k == 0 { t.0 } else { t.1 } / peak).collect();
                while h.len() < 60 {
                    h.insert(0, 0.0);
                }
                graph(ui, if k == 0 { "down" } else { "up" }, r.inset(12.0, 16.0), h, col, k == 0);
            }
            ui.right(&speed(bar, peak as f64), rect(r.x, r.y + 5.0, r.w - 10.0, 14.0), 10.5, 400, c.faint);
            for (r, (l, v, col)) in a.columns(2, 10.0).into_iter().zip([(tr("Download"), st.stats.down, c.accent), (tr("Upload"), st.stats.up, c.good)]) {
                ui.card(r);
                ui.p.circle(r.x + 17.0, r.y + 21.0, 4.0, col);
                ui.text(l, rect(r.x + 28.0, r.y + 11.0, r.w - 34.0, 18.0), 12.0, 400, c.dim);
                ui.text(&speed(bar, v), rect(r.x + 14.0, r.y + 31.0, r.w - 20.0, 22.0), 15.0, 600, c.text);
            }
        }
        Island::Disk => {
            meter_title(ui, &mut a, tr("Disks"), "");
            a.cut_top(4.0);
            for d in &st.stats.disks {
                let r = a.cut_top(72.0).inset(0.0, 4.0);
                ui.card(r);
                let mut q = r.inset(14.0, 11.0);
                let name = d.name();
                let mut t = q.cut_top(20.0);
                ui.right(&format!("{} · {}", tr("{} active").replace("{}", &percent(d.busy)), tr("{} free").replace("{}", &bytes(d.free))), t.cut_right(180.0), 12.0, 400, c.dim);
                ui.text(&name, t, 13.0, 600, c.text);
                let b = rect(q.x, q.bottom() - 10.0, q.w, 7.0);
                level(ui, &name, b, 1.0 - part(d.free, d.total));
                ui.spot(r, &name, 16.0, Act::Url(format!("{}:\\", d.letter)));
            }
            a.cut_top(6.0);
            ui.button(a.cut_top(34.0), None, tr("Free up space"), Kind::Normal, Act::Url("ms-settings:storagesense".into()));
        }
        Island::Ai => limits(ui, a),
        Island::Github => github(ui, a),
        Island::ScreenTime => screen(ui, a),
        Island::Wallpaper => {
            title(ui, &mut a, tr("Wallpaper"), "");
            a.cut_top(4.0);
            let foot = a.cut_bottom(34.0);
            a.cut_bottom(10.0);
            ui.button(foot, None, tr("Personalisation"), Kind::Normal, Act::Url("ms-settings:personalization-background".into()));
            ui.out.body = Some((a, st.wallpapers.len().div_ceil(3) as f32 * 88.0));
        }
        Island::Apps => {
            let n = st.tasks_on(ui.ctx.monitor).len().saturating_sub(ui.ctx.apps);
            ui.out.body = Some((ui.p.area().inset(12.0, 12.0), n.div_ceil(5) as f32 * 86.0));
        }
        _ => {}
    }
}

/// The apps there was no room for on the bar.
fn more_apps(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let tasks = st.tasks_on(ui.ctx.monitor);
    let mut a = ui.p.area();
    for row in tasks[ui.ctx.apps.min(tasks.len())..].chunks(5) {
        let mut line = a.cut_top(86.0);
        for t in row {
            let r = line.cut_left(84.0).inset(2.0, 2.0);
            let AppButton { name, act, menu, .. } = button(st, t);
            ui.spot(r, &name, 14.0, act).alt = menu;
            let icon = rect(r.cx() - 18.0, r.y + 12.0, 36.0, 36.0);
            ui.picture(&IconRef::App(t.id.clone()), icon);
            if let Some(b) = st.badge(t) {
                b.draw(ui.p, b.place(icon));
            }
            ui.center(&name, rect(r.x + 4.0, r.bottom() - 26.0, r.w - 8.0, 18.0), 11.5, 400, c.text);
            if !t.windows.is_empty() {
                let col = if st.alert(t) { c.warn } else { c.accent };
                ui.p.fill(rect(r.cx() - 3.0, r.y + 51.0, 6.0, 3.0), 1.5, col);
            }
        }
    }
}

/// The place of the graphics card that is shown.
const CARD: f32 = 84.0;
fn card(ui: &mut Ui, r: Rect, g: &Gpu) {
    let c = ui.c;
    ui.card(r);
    let mut q = r.inset(14.0, 10.0);
    let mut t = q.cut_top(20.0);
    if let Some(v) = g.celsius {
        ui.right(&temperature(ui.st, v), t.cut_right(60.0), 13.0, 600, c.text);
    }
    ui.text(&g.name, t, 13.0, 600, c.text);
    t = q.cut_top(20.0);
    ui.right(&format!("{} / {}", bytes(g.used), bytes(g.total)), t.cut_right(150.0), 12.0, 400, c.dim);
    ui.text(tr("Video memory"), t, 12.0, 400, c.dim);
    level(ui, &g.name, rect(q.x, q.y + 5.0, q.w, 7.0), part(g.used, g.total));
}
/// The place of each of the others: what it is at, as a picture and in words.
const OTHER: f32 = 72.0;
fn other(ui: &mut Ui, r: Rect, g: &Gpu) {
    let c = ui.c;
    ui.card(r);
    let mut q = r.inset(14.0, 0.0);
    let ring = q.cut_left(38.0);
    q.cut_left(12.0);
    let (sign, ink, track) = match g.at {
        At::Work => (g::SPEED, c.text, c.track),
        At::Rest => (g::MOON, c.dim, c.track),
        At::Off => (g::POWER, c.faint, c.well),
    };
    ui.ring(&format!("{} load", g.name), ring, 17.0, 4.0, if g.at == At::Work { g.load } else { 0.0 }, load_color(&c, g.load), track);
    ui.p.icon(sign, ring, 13.0, ink);
    let (mut name, mut says) = (rect(q.x, q.cy() - 20.0, q.w, 20.0), rect(q.x, q.cy() + 1.0, q.w, 18.0));
    if let Some(v) = g.celsius {
        ui.right(&temperature(ui.st, v), name.cut_right(60.0), 13.0, 600, c.text);
    }
    if g.at != At::Off {
        ui.right(&format!("{} / {}", bytes(g.used), bytes(g.total)), says.cut_right(130.0), 12.0, 400, c.dim);
    }
    ui.text(&g.name, name, 13.0, 600, if g.at == At::Off { c.dim } else { c.text });
    let doing = capital(doing(g.at));
    ui.text(&if g.at == At::Work { pair(&doing, percent(g.load)) } else { doing }, says, 12.0, 400, c.dim);
}
fn doing(at: At) -> &'static str {
    match at {
        At::Work => tr("in use"),
        At::Rest => tr("Idle"),
        At::Off => tr("Off"),
    }
}
fn level(ui: &mut Ui, key: &str, r: Rect, v: f32) {
    ui.level(key, r, v, load_color(&ui.c, v), ui.c.track);
}
fn graph(ui: &mut Ui, key: &str, r: Rect, loads: Vec<f32>, col: Color, fill: bool) {
    // The line is thicker than its place.
    ui.graph(key, r.inset(-2.0, -2.0), move |p| p.chart(r, &loads, 2.0, col, fill));
}
/// A load now, and how it was in the last minute. `what`: a word about it, if it needs one.
fn lately(ui: &mut Ui, a: &mut Rect, load: f32, loads: &std::collections::VecDeque<f32>, what: &str) {
    let mut r = a.cut_top(80.0);
    a.cut_top(12.0);
    ui.card(r);
    r = r.inset(14.0, 12.0);
    let mut says = r.cut_left(86.0);
    if !what.is_empty() {
        ui.text(what, says.cut_bottom(18.0).offset(0.0, -2.0), 12.5, 400, ui.c.dim);
    }
    ui.text(&percent(load), says, 26.0, 600, ui.c.text);
    graph(ui, "load", r, super::bar::lately(loads, 60), load_color(&ui.c, load), true);
}
fn big(ui: &mut Ui, a: &mut Rect, v: f32, what: &str) {
    let c = ui.c;
    let r = a.cut_top(80.0);
    a.cut_top(12.0);
    ui.card(r);
    let mut q = r.inset(16.0, 0.0);
    let ring = q.cut_left(56.0);
    ui.ring("part", ring, 24.0, 6.0, v, load_color(&c, v), c.track);
    q.cut_left(16.0);
    ui.text(&percent(v), rect(q.x, q.cy() - 25.0, q.w, 32.0), 26.0, 600, c.text);
    ui.text(what, rect(q.x, q.cy() + 7.0, q.w, 18.0), 12.5, 400, c.dim);
}

/// Small loads with a digit after the point, or everything would be 0%.
fn share(v: f32) -> String {
    let p = v * 100.0;
    smooth_core::i18n::percent(if p < 9.95 { tenths(p as f64) } else { format!("{p:.0}") })
}
fn top(ui: &mut Ui, mut a: Rect, by: By) {
    let (st, c) = (ui.st, ui.c);
    let head = match by {
        By::Memory => tr("Takes the most memory"),
        By::Cpu => tr("Works the hardest"),
        By::Gpu => tr("Uses it the most"),
    };
    ui.text(head, a.cut_top(28.0), 12.5, 600, c.dim);
    a.cut_top(6.0);
    for p in st.top.iter().take(TOP.min((a.h / 38.0) as usize)) {
        let mut r = a.cut_top(38.0);
        let act = super::menu::program(p);
        let at = r.cut_left(26.0).center(24.0, 24.0);
        let name = match part_of_windows(&p.exe) {
            Some((sign, name)) => {
                badge(ui, sign, at);
                name.into()
            }
            None => {
                ui.picture(&IconRef::App(p.exe.clone()), at);
                st.app_name(&p.exe)
            }
        };
        let all = rect(a.x - 8.0, r.y, a.w + 16.0, r.h);
        r.cut_left(10.0);
        let says = match by {
            By::Memory => bytes(p.memory),
            By::Cpu => share(p.cpu),
            By::Gpu => share(p.gpu),
        };
        if let Some(act) = act {
            let s = ui.spot(all, &name, 11.0, act.clone());
            (s.alt, s.detail) = (act, says.clone());
        }
        ui.right(&says, r.cut_right(74.0), 12.5, 600, c.text);
        ui.text(&name, r, 13.0, 400, c.text);
    }
}

/// Parts of Windows that have no icon, and names that tell nobody anything.
fn part_of_windows(exe: &str) -> Option<(char, &'static str)> {
    let file = exe.rsplit('\\').next()?.to_lowercase();
    Some(match file.trim_end_matches(".exe") {
        "dwm" => (g::SCREEN, tr("Windows desktop")),
        "csrss" | "wininit" | "winlogon" | "smss" | "sihost" | "lsass" | "services" | "system" | "registry" | "secure system" => (g::CPU, tr("Windows system")),
        "svchost" | "audiodg" | "wmiprvse" | "dllhost" | "taskhostw" | "runtimebroker" => (g::SETTINGS, tr("Windows services")),
        "memory compression" => (g::MEMORY, tr("Compressed memory")),
        "msmpeng" | "nissrv" | "mpdefendercoreservice" => (g::SHIELD, tr("Windows Security")),
        "searchindexer" | "searchprotocolhost" | "searchfilterhost" => (g::SEARCH, "Windows Search"),
        _ => return None,
    })
}
/// A sign on a tile, as the settings of a phone have it.
fn badge(ui: &Ui, sign: char, r: Rect) {
    let (q, r) = (r.h * 0.26, r.center(r.w - 2.0, r.h - 2.0));
    ui.p.fill_gradient(r, q, &[(0.0, rgb(0x9a9fa8)), (1.0, rgb(0x6a6f79))], false);
    ui.p.rim(r, q, Color::WHITE.alpha(0.3));
    ui.p.icon(sign, r, r.h * 0.56, Color::WHITE);
}

/// All but the days, and one of them.
const WEATHER: f32 = PAD * 2.0 + 64.0 + 8.0 + 46.0 + 10.0 + 92.0 + 10.0;
const FORECAST: f32 = 27.0;
fn forecast(st: &State, max: f32) -> usize {
    st.weather.as_ref().map_or(0, |w| w.days.len()).min(((max - WEATHER) / FORECAST) as usize)
}

fn weather(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(w) = &st.weather else { return };
    let town = st.cfg.weather.town.as_ref().map_or("", |t| t.name.as_str());
    let mut h = a.cut_top(64.0);
    ui.p.text(sky_glyph(w.sky, w.day), h.cut_left(60.0), Ui::style(42.0, 400, c.text, smooth_compose::Align::Left));
    h.cut_left(8.0);
    ui.text(&degrees(st, w.temp), h.cut_left(84.0), 38.0, 600, c.text);
    ui.right(town, rect(h.x, h.y + 10.0, h.w, 22.0), 15.0, 600, c.text);
    ui.right(sky_name(w.sky), rect(h.x, h.y + 32.0, h.w, 18.0), 12.5, 400, c.dim);
    a.cut_top(8.0);
    let fahrenheit = st.cfg.weather.units == Units::Fahrenheit;
    let mut facts = vec![
        (tr("Feels like"), degrees(st, w.feels), c.dim),
        (tr("Wind"), format!("{:.0} {}", w.wind, tr("km/h")), c.dim),
        (tr("Humidity"), smooth_core::i18n::percent(w.humidity.round()), c.dim),
        (tr("UV index"), w.days.first().and_then(|d| d.uv).map_or("–".into(), |v| format!("{v:.0}")), c.dim),
    ];
    facts.extend(w.sun().map(|(rises, at)| (if rises { tr("Sunrise") } else { tr("Sunset") }, st.clock(at), c.dim)));
    if let Some(v) = w.air.map(|v| v[fahrenheit as usize]) {
        let (word, col) = [(tr("good"), c.dim), (tr("moderate"), c.dim), (tr("poor"), c.warn), (tr("very poor"), c.warn)][air_level(v, fahrenheit)];
        facts.push((tr("Air"), format!("{v:.0} {word}"), col));
    }
    // The longest of each column decides how wide it is.
    let wide = |ui: &Ui, n: usize| facts.iter().skip(n).step_by(3).map(|(l, v, _)| ui.p.measure(l, 12.0, 400) + 5.0 + ui.p.measure(v, 12.0, 600)).fold(0.0, f32::max).ceil() + 1.0;
    let cols = [0, 1, 2].map(|n| wide(ui, n));
    let gap = ((a.w - cols.iter().sum::<f32>()) / 2.0).clamp(6.0, 40.0);
    for row in facts.chunks(3) {
        let mut line = a.cut_top(23.0);
        for ((l, v, col), w) in row.iter().zip(cols) {
            let mut r = line.cut_left(w);
            line.cut_left(gap);
            let lw = ui.p.measure(l, 12.0, 400) + 5.0;
            ui.text(l, r.cut_left(lw), 12.0, 400, c.faint);
            ui.text(v, r, 12.0, 600, *col);
        }
    }
    a.cut_top(10.0);
    let hours = a.cut_top(92.0);
    ui.card(hours);
    // `10:00 p. m.` is wider than a column.
    let size = 10.8 * ((hours.w - 16.0) / 7.0 / (ui.p.measure(&st.clock(22 * 60), 10.8, 400) + 5.0)).min(1.0);
    let chance = |rain: f32| if rain >= 10.0 { smooth_core::i18n::percent(rain.round()) } else { String::new() };
    for (r, h) in hours.inset(8.0, 8.0).columns(7, 0.0).into_iter().zip(w.hours(st.forecast)) {
        ui.center(&st.clock(h.hour as i64 * 60), rect(r.x, r.y, r.w, 16.0), size, 400, c.faint);
        ui.p.text(sky_glyph(h.sky, h.light), rect(r.x, r.y + 18.0, r.w, 24.0), Ui::style(17.0, 400, c.text, smooth_compose::Align::Center));
        ui.center(&degrees(st, h.temp), rect(r.x, r.y + 43.0, r.w, 18.0), 13.0, 600, c.text);
        ui.center(&chance(h.rain), rect(r.x, r.y + 61.0, r.w, 14.0), 10.5, 600, c.dim);
    }
    a.cut_top(10.0);
    let shown = &w.days[..((a.h / FORECAST + 0.5) as usize).min(w.days.len())];
    let (lo, hi) = shown.iter().fold((f32::MAX, f32::MIN), |m, d| (m.0.min(d.low), m.1.max(d.high)));
    for (n, d) in shown.iter().enumerate() {
        let mut r = a.cut_top(FORECAST);
        let name = if n == 0 { tr("Today").to_string() } else { capital(weekday(d.date.weekday())) };
        let row = rect(r.x - 8.0, r.y + 1.0, r.w + 16.0, r.h - 2.0);
        if n == st.forecast {
            ui.flat(row, row.h / 2.0, c.track);
        }
        ui.spot(row, &name, row.h / 2.0, Act::Forecast(n)).role = Role::Radio(n == st.forecast);
        ui.text(&name, r.cut_left(106.0), 13.0, 400, c.text);
        ui.p.text(sky_glyph(d.sky, true), r.cut_left(28.0), Ui::style(15.0, 400, c.text, smooth_compose::Align::Center));
        ui.right(&chance(d.rain), r.cut_left(36.0), 11.5, 400, c.dim);
        ui.right(&degrees(st, d.low), r.cut_left(36.0), 12.5, 400, c.dim);
        ui.right(&degrees(st, d.high), r.cut_right(36.0), 12.5, 600, c.text);
        let b = rect(r.x + 10.0, r.cy() - 2.5, r.w - 14.0, 5.0);
        let k = (hi - lo).max(1.0);
        ui.p.fill(b, 2.5, c.track);
        let span = rect(b.x + b.w * (d.low - lo) / k, b.y, (b.w * (d.high - d.low) / k).max(5.0), 5.0);
        let warm = [(0.0, warmth(&c, d.low)), (1.0, warmth(&c, d.high))];
        ui.graph(&name, span, move |p| p.fill_gradient(span, 2.5, &warm, true));
    }
}
/// The colour of a temperature in degrees Celsius, from blue over green and yellow to red.
fn warmth(c: &Palette, t: f32) -> Color {
    const STEPS: [(f32, u32); 5] = [(-8.0, 0x4aa3ff), (6.0, 0x4fd1c5), (15.0, 0xb5d63d), (24.0, 0xffb52e), (34.0, 0xff5a36)];
    if c.edge.is_some() {
        return c.accent;
    }
    let t = t.clamp(STEPS[0].0, STEPS[4].0);
    let i = STEPS[1..4].iter().filter(|s| s.0 < t).count();
    let ((from, a), (to, b)) = (STEPS[i], STEPS[i + 1]);
    let col = rgb(a).mix(rgb(b), (t - from) / (to - from));
    // On light glass they need more depth.
    if c.dark {
        col
    } else {
        col.mix(Color::BLACK, 0.18)
    }
}
pub fn sky_name(s: smooth_core::feeds::Sky) -> &'static str {
    use smooth_core::feeds::Sky::*;
    match s {
        Clear => tr("Clear"),
        Partly => tr("Partly cloudy"),
        Cloudy => tr("Cloudy"),
        Fog => tr("Fog"),
        Rain => tr("Rain"),
        Snow => tr("Snow"),
        Storm => tr("Storm"),
    }
}

/// What a limit is on, in words.
pub fn window_name(w: &Window) -> String {
    match w.length / DAY {
        _ if !w.label.is_empty() => &w.label,
        _ if w.length == 0 => tr("Limit"),
        0 | 1 => tr("Session"),
        2..=10 => tr("Week"),
        _ => tr("Month"),
    }
    .to_string()
}
/// The accounts of the panel.
fn plans(st: &State) -> impl Iterator<Item = &Plan> {
    st.accounts.iter().zip(seats(&st.cfg.ai, &st.accounts)).filter(|x| x.1 != Showing::Hidden).map(|x| x.0)
}
const GAP: f32 = 10.0;
const HEAD: f32 = 30.0;
const LIMIT: f32 = 44.0;
const LINE: f32 = 20.0;
/// Two limits side by side.
const PAIR: f32 = 32.0;
/// The worst that is about to happen to an account.
fn trouble(p: &Plan, now: i64) -> Option<String> {
    let soon = p.windows.iter().filter(|w| w.used < 99.5).filter_map(|w| Some((w.runs_out(now)?, w)));
    soon.min_by_key(|s| s.0).map(|(s, w)| pair(window_name(w), tr("at this pace runs out in {}").replace("{}", &span(s))))
}
fn plan_height(p: &Plan, now: i64) -> f32 {
    let lines = trouble(p, now).is_some() as u8 + (p.spare > 0) as u8 + p.balance.is_some() as u8;
    26.0 + HEAD + p.windows.len() as f32 * LIMIT + lines as f32 * LINE
}
/// The accounts of the panel by service.
fn groups(st: &State) -> Vec<Vec<&Plan>> {
    let mut all: Vec<Vec<&Plan>> = vec![];
    for p in plans(st) {
        match all.iter_mut().find(|g| g[0].maker == p.maker) {
            Some(g) => g.push(p),
            None => all.push(vec![p]),
        }
    }
    all
}
/// An account that is alone and called like its service needs no line for its name.
fn named(group: &[&Plan]) -> bool {
    group.len() > 1 || group[0].name != group[0].maker
}
const NEXT: f32 = 8.0;
fn group_height(group: &[&Plan]) -> f32 {
    let line = if named(group) { LINE } else { 0.0 };
    26.0 + HEAD + group.iter().map(|p| line + p.windows.len().div_ceil(2) as f32 * PAIR + NEXT).sum::<f32>() - NEXT
}
fn plans_height(st: &State) -> f32 {
    // The scroll extent and the space reserved by size() must agree. A gap
    // belongs between cards, never after the last one.
    let now = utc(st);
    let all: Vec<f32> = if st.cfg.ai.grouped { groups(st).iter().map(|g| group_height(g)).collect() } else { plans(st).map(|p| plan_height(p, now)).collect() };
    all.iter().sum::<f32>() + GAP * all.len().saturating_sub(1) as f32
}

fn limits(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let gear = rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0);
    let what = if st.cfg.ai.count == Count::Left { tr("what is left") } else { tr("what is used") };
    let w = ui.p.measure(tr("AI limits"), 15.0, 600) + 9.0;
    ui.text(what, rect(a.x + w, a.y + 1.0, a.w - w - 30.0, 24.0), 12.5, 400, ui.c.faint);
    title(ui, &mut a, tr("AI limits"), "");
    ui.icon_button(gear, g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Ai)));
    a.cut_top(4.0);
    if plans(st).next().is_none() {
        let foot = a.cut_bottom(36.0);
        ui.empty(a, g::BOLT, tr("No numbers yet"), tr("Choose where they should come from"));
        ui.button(foot, None, tr("Choose sources"), Kind::Normal, Act::Open(What::Settings(Page::Ai)));
        return;
    }
    ui.out.body = Some((a, plans_height(st)));
}
/// The card of a service, with its icon. What is left of its first line, and what is below.
fn service(ui: &mut Ui, r: Rect, maker: &str) -> (Rect, Rect) {
    let st = ui.st;
    ui.card(r);
    let mut q = r.inset(15.0, 13.0);
    let mut h = q.cut_top(HEAD).inset(0.0, 1.0);
    h.h = 22.0;
    // The program of that service lends its icon, if it is here.
    let app = st.apps.iter().find(|a| a.name.eq_ignore_ascii_case(maker)).or_else(|| st.apps.iter().find(|a| a.name.starts_with(maker)));
    let icon = h.cut_left(22.0);
    match app {
        Some(a) => ui.picture(&IconRef::App(a.id.clone()), icon),
        None if super::marks::known(maker).is_some() => super::marks::draw(ui.p, maker, icon.center(18.0, 18.0), ui.c.text),
        None => letter(ui.p, &ui.c, maker, icon),
    }
    h.cut_left(9.0);
    (h, q)
}
fn old(p: &Plan, now: i64) -> Option<String> {
    (now - p.seen > 1800).then(|| tr("Last seen {} ago").replace("{}", &span(now - p.seen)))
}
/// How full a limit is, and where an even pace would be by now.
fn limit_bar(ui: &mut Ui, bar: Rect, w: &Window) {
    let (c, v, ai) = (ui.c, w.used / 100.0, &ui.st.cfg.ai);
    ui.level(&window_name(w), bar, ai.shown(v), load_color(&c, v), load_track(&c, v));
    if let Some(g) = w.gone(utc(ui.st)) {
        // Above the bar, which has a layer of its own.
        let mark = bar.x + bar.w * ai.shown(g);
        let at = |x: f32| vec![Plate { r: rect(x, bar.y - 2.0, 2.0, bar.h + 4.0), radius: 1.0, color: c.text.alpha(0.55), rim: Color::WHITE.alpha(0.0) }];
        ui.grow(&(window_name(w) + "|"), bar.inset(0.0, -2.0), at(mark.clamp(bar.x + 1.0, bar.right() - 3.0)), at(bar.x + 1.0), None);
    }
}
fn group(ui: &mut Ui, r: Rect, group: &[&Plan]) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    let (mut head, mut q) = service(ui, r, &group[0].maker);
    let named = named(group);
    if !named {
        rest(ui, &mut head, group[0], 14.0);
    }
    ui.text(&group[0].maker, head, 14.0, 600, c.text);
    for p in group {
        if named {
            let mut l = q.cut_top(LINE);
            rest(ui, &mut l, p, 13.0);
            ui.text(&p.name, l, 13.0, 600, c.text);
        }
        for pair in p.windows.chunks(2) {
            for (w, r) in pair.iter().zip(q.cut_top(PAIR).columns(2, 14.0)) {
                let w = w.current(now);
                let v = w.used / 100.0;
                let mut t = rect(r.x, r.y, r.w, 20.0);
                // There is no room to say when it will be over, only that it will be too early.
                let col = if v > 0.8 { load_color(&c, v) } else { w.runs_out(now).map_or(c.text, |_| c.warn) };
                ui.right(&percent(st.cfg.ai.shown(v)), t.cut_right(40.0), 12.5, 600, col);
                let name = window_name(&w);
                let long = ui.p.measure(&name, 12.5, 400) + 6.0;
                ui.text(&name, t.cut_left(long), 12.5, 400, c.dim);
                // Of a limit on spending the sum says more than the time.
                let more = w.money(st.cfg.ai.shown(v)).map(|m| m.text()).or_else(|| (w.resets_at > now).then(|| span(w.resets_at - now)));
                ui.text(&more.unwrap_or_default(), t, 12.0, 400, c.faint);
                limit_bar(ui, rect(r.x, r.y + 22.0, r.w, 5.0), &w);
            }
        }
        q.cut_top(NEXT);
    }
}
/// What there is to say about an account besides its limits, at the end of its line, as far as its name leaves room.
fn rest(ui: &Ui, line: &mut Rect, p: &Plan, size: f32) {
    let name = ui.p.measure(&p.name, size, 600) + 8.0;
    let c = &ui.c;
    let balance = p.balance.as_ref().map(|b| (b.text(), if b.amount > 0.0 { c.text } else { c.bad }));
    let spare = (p.spare > 0).then(|| (plural(p.spare as u64, "reset left to use", "resets left to use"), c.dim));
    for (t, col) in [balance, spare, old(p, utc(ui.st)).map(|t| (t, c.faint))].into_iter().flatten() {
        let w = ui.p.measure(&t, 12.0, 400) + 4.0;
        if line.w < name + w {
            break;
        }
        ui.right(&t, line.cut_right(w), 12.0, 400, col);
        line.cut_right(8.0);
    }
}
fn plan(ui: &mut Ui, r: Rect, p: &Plan) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    let (mut h, mut q) = service(ui, r, &p.maker);
    if let Some(old) = old(p, now) {
        let w = ui.p.measure(&old, 11.5, 400) + 4.0;
        ui.right(&old, h.cut_right(w), 11.5, 400, c.faint);
    }
    let w = ui.p.measure(&p.name, 14.0, 600).min(h.w) + 7.0;
    ui.text(&p.name, h.cut_left(w), 14.0, 600, c.text);
    if p.name != p.maker {
        ui.text(&p.maker, h, 12.0, 400, c.faint);
    }
    for w in &p.windows {
        let mut l = q.cut_top(LIMIT);
        let w = w.current(now);
        let v = w.used / 100.0;
        let shown = st.cfg.ai.shown(v);
        let mut t = l.cut_top(20.0);
        ui.right(&percent(shown), t.cut_right(42.0), 13.0, 600, if v > 0.8 { load_color(&c, v) } else { c.text });
        let left = w.resets_at - now;
        let when = match left {
            _ if w.resets_at == 0 => String::new(),
            1.. => tr("resets in {}").replace("{}", &span(left)),
            _ => tr("just reset").into(),
        };
        let long = ui.p.measure(&when, 12.0, 400) + 6.0;
        ui.right(&when, t.cut_right(long), 12.0, 400, c.faint);
        let name = window_name(&w);
        let long = ui.p.measure(&name, 13.0, 400) + 8.0;
        ui.text(&name, t.cut_left(long), 13.0, 400, c.dim);
        if let Some(m) = w.money(shown) {
            ui.text(&words(&st.cfg.ai).replace("{}", &m.text()), t, 12.0, 400, c.faint);
        }
        limit_bar(ui, rect(l.x, l.y + 5.0, l.w, 7.0), &w);
    }
    if let Some(b) = &p.balance {
        let mut l = q.cut_top(LINE);
        let b = (b.text(), if b.amount > 0.0 { c.text } else { c.bad });
        let w = ui.p.measure(&b.0, 13.0, 600) + 4.0;
        ui.right(&b.0, l.cut_right(w), 13.0, 600, b.1);
        ui.text(tr("Balance"), l, 13.0, 400, c.dim);
    }
    if let Some(t) = trouble(p, now) {
        ui.text(&t, q.cut_top(LINE), 12.0, 400, c.warn);
    }
    if p.spare > 0 {
        ui.text(&plural(p.spare as u64, "reset left to use", "resets left to use"), q.cut_top(LINE), 12.0, 400, c.dim);
    }
}

const WEEKS: i64 = 24;
/// How wide one is, where `w` is for all.
fn week(w: f32) -> f32 {
    (w + 3.0) / WEEKS as f32
}
fn github(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let user = &st.cfg.feeds.github;
    let profile = Act::Url(format!("https://github.com/{user}"));
    if !user.is_empty() {
        // Also the way to see whether the name is right, as long as there is nothing else.
        let w = ui.p.measure(user, 12.5, 400) + 16.0;
        ui.spot(rect(a.right() + 8.0 - w, a.y, w, 24.0), tr("Open profile"), 8.0, profile.clone());
    }
    title(ui, &mut a, "GitHub", user);
    if user.is_empty() || st.github.is_empty() {
        ui.empty(rect(a.x, a.y, a.w, a.h - 46.0), g::CODE, if user.is_empty() { tr("Whose contributions?") } else { tr("Nothing to show yet") }, tr("Enter a user name in settings"));
        ui.button(a.cut_bottom(36.0), None, tr("Open settings"), Kind::Normal, Act::Open(What::Settings(Page::Feeds)));
        return;
    }
    let today = st.today();
    let sum = |n: i64| st.github.iter().filter(|d| d.0 > today.add(-n) && d.0 <= today).map(|d| d.2 as u64).sum::<u64>();
    let row = a.cut_top(56.0).columns(4, 8.0);
    let days = |n| plural(n, "day", "days");
    for (r, (l, v)) in row.into_iter().zip([(tr("Today").into(), sum(1)), (days(7), sum(7)), (days(30), sum(30)), (tr("Streak").into(), streak(st, today))]) {
        ui.card(r);
        ui.text(&v.to_string(), rect(r.x + 11.0, r.y + 7.0, r.w - 14.0, 24.0), 18.0, 600, c.text);
        ui.text(&l, rect(r.x + 11.0, r.y + 31.0, r.w - 14.0, 16.0), 11.5, 400, c.dim);
    }
    a.cut_top(12.0);
    let first = today.week_start(st.first_day()).add(-(WEEKS - 1) * 7);
    let cell = week(a.w);
    let area = rect(a.x, a.y, a.w, 7.0 * cell);
    let days: Vec<_> = st.github.iter().filter(|d| d.0 >= first && d.0 <= today).map(|d| (d.0.days() - first.days(), level_color(&c, d.1))).collect();
    ui.graph("year", area, move |p| {
        for (n, col) in &days {
            p.fill(rect(area.x + (n / 7) as f32 * cell, area.y + (n % 7) as f32 * cell, cell - 3.0, cell - 3.0), 3.4, *col);
        }
    });
    ui.spot(area, tr("Open profile"), 6.0, profile).glow = None;
}
fn streak(st: &State, today: Date) -> u64 {
    let n = |d: Date| st.github.iter().find(|x| x.0 == d).map_or(0, |x| x.2);
    // Today does not break the streak until it is over.
    let start = if n(today) > 0 { 0 } else { 1 };
    (start..400i64).take_while(|i| n(today.add(-i)) > 0).count() as u64
}

fn screen(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let today = st.today();
    let day = today.add(st.screen_day);
    let mut h = a.cut_top(34.0);
    a.cut_top(6.0);
    let next = h.cut_right(30.0).center(28.0, 28.0);
    if st.screen_day < 0 {
        ui.icon_button(next, g::RIGHT, tr("Next day"), Act::ScreenDay(st.screen_day + 1));
    } else {
        ui.p.icon(g::RIGHT, next, 13.0, c.faint.alpha(c.faint.a * 0.5));
    }
    ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Previous day"), Act::ScreenDay(st.screen_day - 1));
    let name = match st.screen_day {
        0 => tr("Today").to_string(),
        -1 => tr("Yesterday").to_string(),
        _ => st.long_date(day),
    };
    ui.text(tr("Screen time"), h, 15.0, 600, c.text);
    let mut t = a.cut_top(60.0);
    ui.text(&span(st.screen.total(day)), rect(t.x, t.y, t.w, 34.0), 28.0, 600, c.text);
    ui.text(&name, rect(t.x, t.y + 35.0, t.w, 18.0), 12.5, 400, c.dim);
    t = a.cut_top(118.0);
    a.cut_top(8.0);
    let first = day.week_start(st.first_day());
    let week: Vec<_> = (0..7).map(|i| first.add(i)).collect();
    let max = week.iter().map(|d| st.screen.total(*d)).max().unwrap_or(0).max(3600) as f32;
    for (d, r) in week.into_iter().zip(t.columns(7, 8.0)) {
        let v = st.screen.total(d) as f32 / max;
        let bar = rect(r.x + 4.0, r.y, r.w - 8.0, r.h - 24.0);
        ui.flat(bar, 8.0, c.card);
        let q = rect(bar.x, bar.bottom() - (bar.h * v).max(if v > 0.0 { 8.0 } else { 0.0 }), bar.w, (bar.h * v).max(8.0));
        if v > 0.0 {
            let bar = |r: Rect| vec![Plate { r, radius: 8.0, ..bare(r, if d == day { c.accent } else { c.accent.alpha(0.38) }) }];
            ui.grow(weekday(d.weekday()), q, bar(q), bar(rect(q.x, q.bottom() - 8.0, q.w, 8.0)), None);
        }
        ui.center(
            weekday_short(d.weekday()).trim_end_matches('.'),
            rect(r.x - 4.0, r.bottom() - 19.0, r.w + 8.0, 16.0),
            11.0,
            if d == day { 600 } else { 400 },
            if d == day { c.text } else { c.faint },
        );
        if d <= today {
            ui.spot(r, &pair(weekday(d.weekday()), span(st.screen.total(d))), 9.0, Act::ScreenDay(d.days() - today.days())).role = Role::Radio(d == day);
        }
    }
    let top = st.screen.top(day, 6);
    if top.is_empty() {
        ui.text(tr("Nothing recorded that day"), a.cut_top(38.0), 13.0, 400, c.faint);
    }
    for (id, s) in top {
        let mut r = a.cut_top(38.0);
        ui.picture(&IconRef::App(id.clone()), r.cut_left(26.0).center(24.0, 24.0));
        r.cut_left(10.0);
        ui.right(&span(s), r.cut_right(74.0), 12.5, 600, c.text);
        ui.text(&st.app_name(&id), r, 13.0, 400, c.text);
    }
}

/// A preview represents the whole app. Never guess between two sessions or use the current player as a fallback.
fn preview_player<'a>(st: &'a State, id: &str) -> Option<&'a Player> {
    if !st.cfg.home.media || st.players.is_empty() {
        return None;
    }
    let windows = st.wins.iter().filter_map(|w| Some((st.owner.get(&w.hwnd)?.as_str(), w.aumid.as_str(), w.exe.as_str())));
    let mut matches = st.players.iter().filter(|p| smooth_core::tasks::media_owner(&p.app, windows.clone()) == Some(id));
    let p = matches.next()?;
    (matches.next().is_none() && (p.can_prev || p.can_play_pause || p.can_next)).then_some(p)
}

/// How the song is shown with the window it comes from.
#[derive(Clone, Copy, PartialEq)]
enum Song {
    /// Instead of its picture.
    Alone,
    /// Below it.
    Below,
}
/// Which of the windows of an app plays the song, and how that is shown. With several it is the one that names it. A minimised
/// one has no live picture to go with the song.
fn sings(st: &State, list: &[&Win], id: &str) -> Option<(isize, Song)> {
    let t = st.track.as_ref().filter(|t| !t.title.is_empty() && st.cfg.bar.player_preview != PlayerPreview::Window)?;
    preview_player(st, id).filter(|p| p.app.eq_ignore_ascii_case(&t.app))?;
    let w = list.iter().find(|w| w.title.contains(&t.title)).or(list.first())?;
    let alone = st.cfg.bar.player_preview == PlayerPreview::Cover || w.minimized;
    Some((w.hwnd, if alone { Song::Alone } else { Song::Below }))
}

/// All windows of one app, as live pictures, and the song it plays.
fn app_windows(ui: &mut Ui, id: &str) {
    let (st, c) = (ui.st, ui.c);
    let list = st.windows_on(id, ui.ctx.monitor);
    let s = stand(st, ui.ctx, id, &list);
    let single = list.len() == 1;
    let window = |ui: &mut Ui, w: &Win, r: Rect| {
        let s = ui.spot(r, &w.title, shot_radius(st), Act::Window(w.hwnd));
        // No plate on the plate: its name lights up instead.
        (s.role, s.glow) = (Role::Radio(w.hwnd == st.active), None);
    };
    for (w, r) in &s.shots {
        window(ui, w, rect(r.x, r.y, r.w, r.h + if s.named { NAME } else { MARGIN }));
        preview(ui, w, *r);
        if s.named {
            let name = rect(r.x, r.bottom(), r.w, NAME);
            let lit = single || st.pointed == Some(w.hwnd);
            ui.center(&w.title, name.inset(26.0, 0.0), 12.0, if !single && w.hwnd == st.active { 700 } else { 500 }, if lit { c.text } else { c.dim });
            closes(ui, w, rect(name.right() - 24.0, name.cy() - 12.0, 24.0, 24.0));
        }
    }
    if let Some((w, r)) = s.song {
        window(ui, w, r);
        // The keys are below the words where there is a cover only.
        song(ui, r, if s.shots.is_empty() { r.h - 36.0 } else { r.h }, !s.named);
        if !s.named {
            closes(ui, w, rect(r.right() - 24.0, r.y, 24.0, 24.0));
        }
    }
    if let (Some(keys), Some(p)) = (s.keys, preview_player(st, id)) {
        let cmd = |b| Cmd::Preview(p.key, b);
        let toggle = if p.playing { Button::Pause } else { Button::Play };
        super::home::transport_keys(ui, keys, p.playing, p.can_prev.then(|| cmd(Button::Previous)), p.can_play_pause.then(|| cmd(toggle)), p.can_next.then(|| cmd(Button::Next)));
    }
}
/// The cross of a window. It is only to be seen while that is pointed at.
fn closes(ui: &mut Ui, w: &Win, r: Rect) {
    if ui.st.pointed == Some(w.hwnd) {
        ui.p.icon(g::CLOSE, r, 11.0, ui.c.dim);
    }
    ui.spot(r, &format!("{} {}", tr("Close"), w.title), 12.0, Act::CloseWindow(w.hwnd));
}
/// What plays: the cover, and beside it title and artist in the middle of `high`. `cross`: with room for one.
fn song(ui: &mut Ui, mut r: Rect, high: f32, cross: bool) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = &st.track else { return };
    let cover = r.cut_left(r.h);
    let large = r.h > COVER;
    let radius = if large { shot_radius(st) } else { 10.0 };
    match &st.cover {
        Some(k) => ui.moving("cover", cover, Look::Cover { picture: k.1.clone(), radius, playing: t.playing }),
        None => {
            ui.flat(cover, radius, c.track);
            let side = (r.h * 0.5).round();
            ui.picture(&super::home::player_icon(st, &t.app), cover.center(side, side));
        }
    }
    r.cut_left(if large { 14.0 } else { 11.0 });
    r.cut_right(if cross { 26.0 } else { 0.0 });
    let words = rect(r.x, r.y + ((high - 37.0) / 2.0).round(), r.w, 37.0);
    let line = |text: &str, size, weight, color| Look::Line { text: text.into(), style: Ui::style(size, weight, color, Align::Left), runs: false };
    let title = if t.artist.is_empty() { rect(words.x, words.y + 8.0, words.w, 20.0) } else { rect(words.x, words.y, words.w, 20.0) };
    ui.moving("title", title, line(&t.title, 13.5, 600, c.text));
    if !t.artist.is_empty() {
        ui.moving("artist", rect(words.x, words.y + 20.0, words.w, 17.0), line(&t.artist, 12.0, 400, c.dim));
    }
}
/// What a window looks like now.
fn preview(ui: &mut Ui, w: &Win, shot: Rect) {
    if shot.h <= 0.0 {
        return;
    }
    ui.flat(shot, shot_radius(ui.st), ui.c.card);
    if w.minimized {
        // The window manager keeps the last picture of it, which covers this. One that was never open has none.
        if let Some(id) = ui.st.owner.get(&w.hwnd) {
            ui.picture(&IconRef::App(id.clone()), shot.center(40.0, 40.0));
        }
    }
    ui.out.thumbs.push((w.hwnd, shot));
}

pub fn body(ui: &mut Ui, w: &What) {
    let st = ui.st;
    let mut a = ui.p.area();
    if *w == What::Widget(Island::Ai) {
        if st.cfg.ai.grouped {
            for g in groups(st) {
                group(ui, a.cut_top(group_height(&g)), &g);
                a.cut_top(GAP);
            }
            return;
        }
        let all: Vec<_> = plans(st).cloned().collect();
        let now = utc(st);
        for (i, p) in all.iter().enumerate() {
            if i > 0 {
                a.cut_top(GAP);
            }
            plan(ui, a.cut_top(plan_height(p, now)), p);
        }
        return;
    }
    if *w == What::Widget(Island::Apps) {
        return more_apps(ui);
    }
    if *w != What::Widget(Island::Wallpaper) {
        return;
    }
    for row in st.wallpapers.chunks(3) {
        for (p, r) in row.iter().zip(a.cut_top(88.0).columns(3, 8.0)) {
            let r = rect(r.x, r.y, r.w, r.h - 8.0);
            match st.icon(&format!("wall:{p}")) {
                Some(b) => ui.p.image(&b, r, 12.0, 1.0),
                None => ui.flat(r, 12.0, ui.c.card),
            }
            let name = smooth_platform::util::file_stem(p);
            ui.spot(r, &name, 12.0, Act::Wallpaper(p.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::Easel;
    use smooth_core::feeds::{Day, Sky, Weather};

    #[test]
    fn parts_of_windows_are_called_what_they_are() {
        let name = |exe| part_of_windows(exe).map(|p| p.1);
        assert_eq!((name("dwm"), name(r"C:\Windows\System32\DWM.exe")), (Some(tr("Windows desktop")), Some(tr("Windows desktop"))));
        assert_eq!((name(r"C:\Windows\explorer.exe"), name("Spotify.exe"), name("")), (None, None, None));
    }
    #[test]
    fn limits_fit_the_last_warning_and_scroll_only_at_the_screen_edge() {
        let mut st = example();
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let panel = What::Widget(Island::Ai);
        assert_eq!(size(&st, ctx, &panel).1, PAD * 2.0 + 34.0 + 210.0);
        for i in 1..=5 {
            let w = Window { used: 87.0, resets_at: utc(&st) + 4000, length: 7200, ..Default::default() };
            st.accounts.push(Plan { id: i.to_string(), windows: vec![w], spare: 1, ..Default::default() });
            let cards = i as f32 * (26.0 + HEAD + LIMIT + 2.0 * LINE) + (i - 1) as f32 * GAP;
            assert_eq!(plans_height(&st), cards);
            assert_eq!(size(&st, ctx, &panel).1, PAD * 2.0 + 34.0 + cards);
        }
        assert_eq!(size(&st, Ctx { h: 520.0, ..ctx }, &panel).1, 430.0);
        st.cfg.ai.accounts.insert("5".into(), Showing::Hidden);
        assert_eq!(plans(&st).count(), 4);
        assert_eq!(size(&st, ctx, &panel).1, PAD * 2.0 + 34.0 + plans_height(&st));
    }

    #[test]
    fn accounts_of_one_service_share_a_card() {
        let mut st = example();
        st.cfg.ai.grouped = true;
        let plan = |name: &str, maker: &str, n| Plan { id: name.into(), name: name.into(), maker: maker.into(), windows: vec![Window::default(); n], ..Default::default() };
        st.accounts = vec![plan("Claude", "Claude", 3), plan("Codex", "Codex", 2), plan("Claude work", "Claude", 2)];
        assert_eq!(groups(&st).iter().map(|g| (g[0].maker.as_str(), g.len(), named(g))).collect::<Vec<_>>(), [("Claude", 2, true), ("Codex", 1, false)]);
        assert_eq!(plans_height(&st), 2.0 * (26.0 + HEAD) + GAP + 2.0 * LINE + 4.0 * PAIR + NEXT);
    }

    #[test]
    fn the_weather_fits_and_each_day_can_be_chosen() {
        let easel = Easel::new();
        let mut st = example();
        let first = Date::new(2026, 12, 24);
        let day = |i| Day { date: first.add(i), low: -20.0, high: 30.0, sky: Sky::Rain, rain: 100.0, uv: None, sun: None };
        let days: Vec<_> = (0..7).map(day).collect();
        st.weather = Some(Weather { at: (first, 0), temp: 1.0, feels: 1.0, wind: 1.0, humidity: 1.0, sky: Sky::Rain, day: true, air: None, hours: vec![], days });
        for (h, n) in [(1080.0, 7), (540.0, 6), (480.0, 4)] {
            let ctx = Ctx { apps: 10, monitor: 1, w: 960.0, h };
            let (w, tall) = size(&st, ctx, &What::Weather);
            let days: Vec<_> = easel.draw(&st, ctx, (w, tall), |ui| draw(ui, &What::Weather)).spots.into_iter().filter(|s| matches!(s.act, Act::Forecast(_))).collect();
            assert_eq!(days.len(), n, "on {h}");
            assert!(tall <= h - 90.0 && days.iter().all(|d| d.r.bottom() <= tall - PAD + 1.0));
        }
    }

    #[test]
    fn previews_of_windows_leave_the_icons_of_an_upright_bar_free() {
        use smooth_core::config::Edge;
        let mut st = example();
        for hwnd in 10..16 {
            st.owner.insert(hwnd, "Player".into());
            st.wins.push(Win { hwnd, ..st.wins[0].clone() });
        }
        let what = What::Windows("Player".into());
        let wide = shot_width(&st, 10) + MARGIN;
        for (w, cols) in [(1920.0, 4), (1080.0, 4), (900.0, 3), (720.0, 2), (400.0, 1)] {
            let ctx = Ctx { apps: 10, monitor: 1, w, h: 1920.0 };
            for (edge, off) in [(Edge::Left, 12.0), (Edge::Right, w - 12.0 - 38.0)] {
                st.cfg.bar.edge = edge;
                let s = size(&st, ctx, &what);
                assert_eq!(s.0, cols as f32 * wide + MARGIN, "on {w}");
                let (icon, r) = (rect(off, 900.0, 38.0, 38.0), crate::layout::above(&st, ctx, rect(off, 900.0, 38.0, 38.0), s, 10.0));
                assert!(r.x >= icon.right() || r.right() <= icon.x, "{edge:?} on {w}: {r:?}");
            }
        }
        st.cfg.bar.edge = Edge::Bottom;
        assert_eq!(size(&st, Ctx { apps: 10, monitor: 1, w: 720.0, h: 1280.0 }, &what).0, 4.0 * wide + MARGIN);
        st.shapes = [(10, 0.4), (11, 9.0)].into();
        assert_eq!([10, 11].map(|h| shot_width(&st, h)), [SHOT, (SHOT * 2.2).round()], "what is beyond that is cut off");
    }

    fn example() -> State {
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.owner.insert(1, "Player".into());
        st.wins.push(Win { hwnd: 1, title: "Other.exe".into(), aumid: "Player.Id".into(), exe: r"C:\Apps\Player.exe".into(), pid: 1, minimized: false, monitor: 1 });
        for (key, app) in [(1, "Other.exe"), (2, "player.EXE")] {
            st.players.push(Player { key, app: app.into(), playing: key == 1, can_play_pause: true, can_prev: false, can_next: false });
        }
        st
    }

    #[test]
    fn shared_executable_does_not_target_another_profile() {
        let mut st = example();
        st.owner.insert(2, "Work".into());
        st.wins.push(Win { hwnd: 2, aumid: "Work.Id".into(), ..st.wins[0].clone() });
        assert!(preview_player(&st, "Player").is_none());
        assert!(preview_player(&st, "Work").is_none());
        st.players[1].app = "Work.Id".into();
        assert!(preview_player(&st, "Player").is_none());
        assert_eq!(preview_player(&st, "Work").unwrap().key, 2);
    }

    #[test]
    fn whole_numbers_have_no_zero_behind_them() {
        assert_eq!([80 << 20, 900 << 20, 3 << 29, 16 << 30].map(bytes), ["80 MB", "900 MB", "1.5 GB", "16 GB"]);
        assert_eq!([0.0, 0.004, 0.06, 0.0999, 0.12].map(share), ["0%", "0.4%", "6%", "10%", "12%"]);
    }

    #[test]
    fn preview_targets_the_owner_even_when_paused() {
        let mut st = example();
        assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        assert!(preview_player(&st, "Unrelated").is_none());
        for name in ["PLAYER.ID", "player", r"C:\Apps\Player.exe"] {
            st.players[1].app = name.into();
            assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        }
        st.players.pop();
        assert!(preview_player(&st, "Player").is_none());
    }

    #[test]
    fn preview_has_no_controls_for_ambiguous_disabled_or_read_only_sessions() {
        let mut st = example();
        st.players[0].app = "Player.exe".into();
        assert!(preview_player(&st, "Player").is_none());
        st.players.pop();
        st.cfg.home.media = false;
        assert!(preview_player(&st, "Player").is_none());
        st.cfg.home.media = true;
        st.players[0].can_play_pause = false;
        assert!(preview_player(&st, "Player").is_none());
        st.players[0].can_next = true;
        assert!(preview_player(&st, "Player").is_some());
    }

    #[test]
    fn preview_reserves_one_row_per_app_and_respects_screen_height() {
        let mut st = example();
        let mut ctx = Ctx { w: 1366.0, h: 768.0, monitor: 1, apps: 1 };
        let what = What::Windows("Player".into());
        let height = size(&st, ctx, &what).1;
        st.cfg.home.media = false;
        assert_eq!(height, size(&st, ctx, &what).1 + TRANSPORT);
        st.cfg.home.media = true;
        ctx.h = 300.0;
        assert_eq!(size(&st, ctx, &what).1, 210.0);
    }

    fn plays(app: &str) -> smooth_platform::media::Track {
        smooth_platform::media::Track {
            app: app.into(),
            title: "Song".into(),
            artist: "Singer".into(),
            cover: None,
            playing: true,
            position: 0.0,
            duration: 0.0,
            at: std::time::Instant::now(),
            can_next: true,
            can_prev: true,
            can_seek: false,
            sources: 1,
            source: None,
        }
    }

    #[test]
    fn minimized_windows_have_a_picture_too_unless_they_play() {
        use windows::Win32::System::WinRT::*;
        // The compositor wants one on its thread.
        let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
        let gfx = smooth_compose::Gfx::new().unwrap();
        let ctx = Ctx { w: 1920.0, h: 1080.0, monitor: 1, apps: 1 };
        let what = What::Windows("Player".into());
        let shown = |st: &State| {
            let (w, h) = size(st, ctx, &what);
            let mut list = vec![];
            gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1.0, |p| {
                p.inner(rect(0.0, 0.0, w, h), |p| {
                    let mut ui = Ui::new(p, st, ctx);
                    draw(&mut ui, &what);
                    list = ui.out.thumbs.iter().map(|t| t.0).collect();
                })
            })
            .unwrap();
            list
        };
        let mut st = example();
        let open = shown(&st);
        st.wins.iter_mut().for_each(|w| w.minimized = true);
        assert!(!open.is_empty());
        assert_eq!(shown(&st), open);
        // The cover of what plays says more than the window did.
        let app = st.wins[0].aumid.clone();
        st.players[1].app = app.clone();
        st.cover = Some((std::sync::Arc::new(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }), smooth_compose::Bitmap::new(1, 1, vec![255; 4]), None));
        st.track = Some(plays(&app));
        assert!(shown(&st).is_empty());
        let song = |st: &State| sings(st, &st.windows_on("Player", 1), "Player");
        assert!(song(&st) == Some((1, Song::Alone)));
        // An open one has both, unless one of them is enough.
        st.wins.iter_mut().for_each(|w| w.minimized = false);
        assert!(shown(&st) == open && song(&st) == Some((1, Song::Below)));
        st.cfg.bar.player_preview = PlayerPreview::Cover;
        assert!(shown(&st).is_empty());
        st.cfg.bar.player_preview = PlayerPreview::Window;
        assert!(shown(&st) == open && song(&st).is_none());
        // With several windows it is the one that names the song.
        st.cfg.bar.player_preview = PlayerPreview::Both;
        st.owner.insert(2, "Player".into());
        st.wins.push(Win { hwnd: 2, title: "Song - somewhere".into(), ..st.wins[0].clone() });
        assert!(song(&st) == Some((2, Song::Below)));
    }

    #[test]
    fn nothing_of_a_song_lies_on_the_picture_of_a_window() {
        let easel = Easel::new();
        let mut st = example();
        st.players[1].can_next = true;
        st.track = Some(plays("player.EXE"));
        let what = What::Windows("Player".into());
        for n in 1..=4 {
            for shape in [1.0, 1.78, 2.2] {
                st.shapes = (0..9).map(|h| (h, shape)).collect();
                let ctx = Ctx { w: 1920.0, h: 1080.0, monitor: 1, apps: 1 };
                let s = size(&st, ctx, &what);
                let out = easel.draw(&st, ctx, s, |ui| draw(ui, &what));
                let (glass, shots) = (rect(0.0, 0.0, s.0, s.1).inset(MARGIN - 1.0, MARGIN - 1.0), &out.thumbs);
                assert_eq!((shots.len(), out.moving.len() > 2), (n, true));
                let apart = |a: Rect, b: Rect| a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                for m in &out.moving {
                    assert!(m.r.x >= glass.x && m.r.right() <= glass.right() && shots.iter().all(|t| apart(t.1, m.r)), "{} of {n} at {shape}: {:?}", m.key, m.r);
                    assert!(out.moving.iter().all(|o| o.key == m.key || apart(o.r, m.r)), "{} of {n} at {shape}", m.key);
                }
            }
            st.owner.insert(n as isize + 1, "Player".into());
            st.wins.push(Win { hwnd: n as isize + 1, ..st.wins[0].clone() });
        }
    }
}
