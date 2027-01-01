//! Right-click menus.
use crate::search;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_core::config::*;
use smooth_core::i18n::tr;
use smooth_core::jumps;
use smooth_core::removal::{self, Remove};
use smooth_core::start::Tile;
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};
use smooth_platform::stats::{may_end, Process};
use smooth_platform::util;

struct Item {
    glyph: char,
    label: String,
    act: Act,
    bad: bool,
}
const ROW: f32 = 32.0;
const GAP: f32 = 11.0;
/// Around the rows, and how round the light on one of them is: as round as the menu, less that room.
const PAD: f32 = 6.0;
const ROUND: f32 = 12.0;
/// Marks a line that only says something.
const QUESTION: char = ' ';
/// And one below it that says more.
const NOTE: char = '\u{1}';
const NOTE_H: f32 = 22.0;
/// Leaves the place of the icon empty.
const NONE: char = '\0';

/// Names what the uninstaller belongs to, which may be more than the app that was clicked.
pub fn question(st: &State, id: &str) -> String {
    let name = match st.app(id).map(|a| &a.remove) {
        Some(Remove::Entry(e)) => removal::title(&st.app_name(id), e),
        _ => st.app_name(id),
    };
    tr("Uninstall {}?").replace("{}", &name)
}
pub fn ending(st: &State, p: &Process) -> String {
    tr("End {}?").replace("{}", &st.app_name(&p.exe))
}
/// What can be done with a program from a list of the hungriest: nothing with most of what belongs to Windows.
pub fn program(p: &Process) -> Option<Act> {
    p.exe.contains('\\').then(|| Act::Open(What::Menu(Menu::Program(p.clone()))))
}
/// The page with the settings of an island.
fn page(i: Island) -> Page {
    match i {
        Island::Status => Page::Status,
        Island::Pill => Page::Pill,
        Island::Apps => Page::Apps,
        Island::Ai => Page::Ai,
        _ => Page::Islands,
    }
}
/// The few settings of an island that are changed most, right on it.
fn own(st: &State, i: Island) -> Vec<Option<Item>> {
    let cfg = &st.cfg;
    let says = |label: &str| Some(Item { glyph: QUESTION, label: label.into(), act: Act::None, bad: false });
    let leads = |label: &str, m: Menu| Some(Item { glyph: NONE, label: label.into(), act: Act::Open(What::Menu(m)), bad: false });
    let set = |label: &str, on: bool, f: fn(&mut Config)| Some(Item { glyph: if on { g::CHECK } else { NONE }, label: label.into(), act: Act::Set(std::rc::Rc::new(f)), bad: false });
    match i {
        Island::Pill => {
            let pill = &cfg.pill;
            let rest = leads(tr("The pill at rest"), Menu::AtRest);
            let Some(t) = st.track.as_ref().filter(|_| pill.music) else { return vec![rest] };
            let (app, quiet) = (t.app.clone(), pill.quiet.contains(&t.app));
            let more = |label: &str, on: bool, f: fn(&mut PillCfg, bool)| {
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| {
                    c.pill.keys = true;
                    f(&mut c.pill, !on);
                }));
                Some(Item { glyph: if on { g::CHECK } else { NONE }, label: label.into(), act, bad: false })
            };
            let mut v = vec![
                says(tr("Music controls")),
                set(tr("Beside the pill"), pill.keys && pill.keys_pill, |c| (c.pill.keys, c.pill.keys_pill) = (true, true)),
                set(tr("In the pill"), pill.keys && !pill.keys_pill, |c| (c.pill.keys, c.pill.keys_pill) = (true, false)),
                set(tr("Off"), !pill.keys, |c| c.pill.keys = false),
                more(tr("Always show"), pill.keys && pill.keys_always, |p, on| p.keys_always = on),
                more(tr("Volume slider"), pill.keys && pill.volume, |p, on| p.volume = on),
                None,
                set(tr("How far the song is"), pill.progress, |c| c.pill.progress ^= true),
                set(tr("Lyrics"), pill.lyrics, |c| c.pill.lyrics ^= true),
                set(tr("Show new songs in the pill"), cfg.home.new_songs, |c| c.home.new_songs ^= true),
                set(tr("The player on its own"), pill.player, |c| c.pill.player ^= true),
                leads(tr("Width of the song"), Menu::SongWidth),
            ];
            v.push(Some(Item {
                glyph: if quiet { NONE } else { g::CHECK },
                label: tr("Music from {}").replace("{}", &super::home::player_name(st, &t.app)),
                act: Act::Set(std::rc::Rc::new(move |c| if quiet { c.pill.quiet.retain(|q| *q != app) } else { c.pill.quiet.push(app.clone()) })),
                bad: false,
            }));
            v.push(rest);
            v
        }
        Island::Status => {
            let s = &cfg.status;
            let mut v = vec![set(tr("Show seconds"), s.seconds, |c| c.status.seconds ^= true), leads(tr("Date"), Menu::Date)];
            if s.date != DateShows::Off {
                v.push(set(tr("Date below the time"), s.two_lines, |c| c.status.two_lines ^= true));
            }
            if st.battery.is_some() {
                let shown = s.battery_percent != Percentage::Never;
                v.push(set(tr("Battery percentage"), shown, |c| c.status.battery_percent = if c.status.battery_percent == Percentage::Never { Percentage::Always } else { Percentage::Never }));
            }
            v.extend([None, says(tr("A click on the clock opens")), set(tr("Home"), !s.calendar, |c| c.status.calendar = false), set(tr("Calendar"), s.calendar, |c| c.status.calendar = true)]);
            v
        }
        Island::Apps => {
            let size = cfg.bar.icon_size;
            let mut v = vec![
                says(tr("App icon size")),
                set(tr("Small"), size == 22.0, |c| c.bar.icon_size = 22.0),
                set(tr("Normal"), size == 26.0, |c| c.bar.icon_size = 26.0),
                set(tr("Large"), size == 30.0, |c| c.bar.icon_size = 30.0),
                None,
                set(tr("Magnify icons"), cfg.bar.magnify, |c| c.bar.magnify ^= true),
            ];
            if cfg.bar.several == Several::Apart && !cfg.bar.edge.upright() {
                v.push(set(tr("Titles next to the icons"), cfg.bar.titles, |c| c.bar.titles ^= true));
            }
            v
        }
        Island::Ai => vec![leads(tr("How much to show"), Menu::Limits)],
        Island::Desktops => {
            let dots = cfg.bar.desktops == Desks::Dots;
            vec![set(tr("Dots"), dots, |c| c.bar.desktops = Desks::Dots), set(tr("Numbers"), !dots, |c| c.bar.desktops = Desks::Numbers)]
        }
        _ if i.meter() => {
            let mut v = vec![];
            // On an upright bar there is only room for the compact form.
            if !cfg.bar.edge.upright() {
                v.push(says(tr("How much to show")));
                for (label, form) in [(tr("Full"), Meters::Full), (tr("Compact"), Meters::Compact), (tr("Only the number"), Meters::Number)] {
                    let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| c.bar.set_form(i, form)));
                    v.push(Some(Item { glyph: if cfg.bar.form(i) == form { g::CHECK } else { NONE }, label: label.into(), act, bad: false }));
                }
            }
            let (disk, gpu, bits) = (cfg.bar.disk, cfg.bar.gpu, cfg.bar.bits);
            let more = match i {
                Island::Disk => {
                    vec![None, set(tr("Free space"), disk == DiskShows::Free, |c| c.bar.disk = DiskShows::Free), set(tr("Activity"), disk == DiskShows::Activity, |c| c.bar.disk = DiskShows::Activity)]
                }
                Island::Gpu => vec![
                    None,
                    set(tr("Load"), gpu == GpuShows::Load, |c| c.bar.gpu = GpuShows::Load),
                    set(tr("Video memory"), gpu == GpuShows::Memory, |c| c.bar.gpu = GpuShows::Memory),
                    set(tr("Temperature"), gpu == GpuShows::Temperature, |c| c.bar.gpu = GpuShows::Temperature),
                ],
                Island::Network => vec![None, set(&format!("{}{}", tr("MB"), tr("/s")), !bits, |c| c.bar.bits = false), set(tr("Mbps"), bits, |c| c.bar.bits = true)],
                _ => vec![],
            };
            v.extend(more.into_iter().skip(v.is_empty() as usize));
            v
        }
        _ => vec![],
    }
}
/// What there is to choose from in a menu that sets something, and whether it is that already.
pub fn choices(st: &State, ctx: Ctx, m: &Menu) -> Vec<(String, bool, Act)> {
    items(st, ctx, m).into_iter().flatten().map(|i| (i.label, i.glyph == g::CHECK, i.act)).collect()
}
fn items(st: &State, ctx: Ctx, m: &Menu) -> Vec<Option<Item>> {
    let i = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: false });
    let bad = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: true });
    let says = |glyph, label| Some(Item { glyph, label, act: Act::None, bad: false });
    match m {
        Menu::App(id) => {
            let t = st.tasks.iter().find(|t| t.id == *id);
            let windows = st.windows_on(id, ctx.monitor).len();
            let open = windows > 0;
            let game = id.starts_with("steam:");
            let mut v = vec![];
            // Above the rest, as on the taskbar of Windows. The other lines need about 400 pixels.
            let most = (((ctx.h - 480.0) / ROW) as usize).clamp(3, 12);
            for group in jumps::fit(&st.jumps, most, &["New window", tr("New window")]) {
                let glyph = if group.title.is_empty() { g::RIGHT } else { g::CLOCK };
                if !group.title.is_empty() {
                    v.push(i(QUESTION, &group.title, Act::None));
                }
                let act = |j: &jumps::Jump| if j.exe.is_empty() { Act::Document(id.clone(), j.args.clone()) } else { Act::Jump(j.exe.clone(), j.args.clone()) };
                v.extend(group.jumps.iter().map(|j| i(glyph, &j.label, act(j))));
                v.push(None);
            }
            if open && !game {
                v.push(i(g::ADD, tr("New window"), Act::NewWindow(id.clone())));
            } else if !open {
                v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            }
            if st.in_tray {
                let (k, on) = (id.clone(), st.cfg.bar.by_tray.contains(id));
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| if on { c.bar.by_tray.retain(|x| *x != k) } else { c.bar.by_tray.push(k.clone()) }));
                v.push(i(if on { g::CHECK } else { NONE }, tr("Open by its tray icon"), act));
            }
            if !game {
                v.push(i(g::SHIELD, tr("Run as administrator"), Act::Admin(id.clone())));
            }
            v.extend(search::place(st, id).map(|(glyph, label, act)| i(glyph, label, act)));
            if windows > 1 {
                // The way to them without a mouse to hover with.
                v.push(i(g::APPS, tr("All windows"), Act::Windows(id.clone())));
            }
            v.push(None);
            v.push(if t.is_some_and(|t| t.pinned) { i(g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.clone())) } else { i(g::PIN, tr("Pin to the bar"), Act::Pin(id.clone())) });
            v.push(i(g::PICTURE, tr("Change icon…"), Act::ChooseIcon(id.clone())));
            if st.cfg.bar.icons.contains_key(id) {
                v.push(i(g::RESTART, tr("Original icon"), Act::ResetIcon(id.clone())));
            }
            v.push(i(g::HIDE, tr("Hide from the bar"), Act::HideApp(id.clone())));
            if open {
                v.push(None);
                // Explorer is also the desktop.
                if !id.eq_ignore_ascii_case(smooth_core::tasks::EXPLORER) {
                    v.push(bad(g::STOP, tr("End task"), Act::EndTask(id.clone())));
                }
                // Last, where Windows has it.
                v.push(i(g::CLOSE, if windows > 1 { tr("Close all windows") } else { tr("Close") }, Act::CloseApp(id.clone())));
            }
            v
        }
        Menu::One(id, window) => {
            let mut v = items(st, ctx, &Menu::App(id.clone()));
            if st.windows_on(id, ctx.monitor).len() > 1 {
                v.push(i(g::CLOSE, tr("Close window"), Act::CloseWindow(*window)));
            }
            v
        }
        Menu::StartApp(id) => {
            let [run, pins, gone] = search::with_app(st, id);
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Launch(id.clone()))];
            v.extend(run.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            v.push(None);
            let start = st.start_pins();
            if let Some(f) = st.start_folder().filter(|f| f.apps.contains(id)) {
                v.push(i(g::BACK, tr("Move out of folder"), Act::MoveOut(f.id, id.clone())));
            } else if let Some(next) = start.neighbour(id) {
                // What dragging does, for the keyboard.
                v.extend(start.folders().take(4).map(|f| i(g::FOLDER, &tr("Move to {}").replacen("{}", &f.name, 1), Act::Group(id.clone(), Tile::Folder(f.id)))));
                v.push(i(g::ADD, &tr("New folder with {}").replacen("{}", &st.app_name(next), 1), Act::Group(id.clone(), Tile::App(next.into()))));
            }
            v.extend(pins.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            if st.cfg.search.all_apps && !start.contains(id) {
                let (k, hidden) = (id.clone(), st.cfg.search.hidden.contains(id));
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| if hidden { c.search.hidden.retain(|x| *x != k) } else { c.search.hidden.push(k.clone()) }));
                v.push(if hidden { i(g::APPS, tr("Show again"), act) } else { i(g::HIDE, tr("Hide from Start"), act) });
            }
            if !gone.is_empty() {
                v.push(None);
                v.extend(gone.into_iter().map(|(glyph, label, act)| bad(glyph, label, act)));
            }
            v
        }
        Menu::Letters => vec![],
        Menu::StartFolder(id) => {
            vec![i(g::FOLDER, tr("Open folder"), Act::StartTile(smooth_core::start::Tile::Folder(*id))), i(g::EDIT, tr("Rename"), Act::EditFolder(*id)), i(g::APPS, tr("Ungroup"), Act::Ungroup(*id))]
        }
        Menu::Uninstall(id) => {
            // The question comes first, right under the pointer, so a second click hits nothing.
            let first = Item { glyph: QUESTION, label: question(st, id), act: Act::None, bad: false };
            vec![Some(first), None, bad(g::DELETE, tr("Uninstall"), Act::Uninstall(id.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::Program(p) => {
            let mut v = vec![i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.exe.clone()))];
            if may_end(p) {
                v.extend([None, bad(g::STOP, tr("End task"), Act::Open(What::Menu(Menu::End(p.clone()))))]);
            }
            v
        }
        Menu::Reset(p) => {
            let (what, keys) = super::settings::reset(*p);
            let does = Act::Set(std::rc::Rc::new(move |c| *c = c.reset(&keys)));
            vec![says(QUESTION, what.into()), says(NOTE, tr("What you pinned, hid or named stays").into()), None, bad(g::RESTART, tr("Reset"), does), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::End(p) => {
            let lost = says(NOTE, tr("What is not saved in it is lost").into());
            vec![says(QUESTION, ending(st, p)), lost, None, bad(g::STOP, tr("End task"), Act::EndProgram(p.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::File(path) => {
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Url(path.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(path.clone())), i(g::COPY, tr("Copy the path"), Act::Copy(path.clone()))];
            // The search finds files that are on no list.
            if st.recent.iter().any(|r| r.1.eq_ignore_ascii_case(path)) {
                v.extend([None, i(g::CLOSE, tr("Remove from the list"), Act::Unlist(path.clone()))]);
            }
            v
        }
        Menu::Bar | Menu::Island(_) => {
            let mut v = vec![];
            if st.update.newer().is_some() {
                v = vec![i(g::DOWNLOAD, tr("Update Smooth"), Act::Open(What::Update)), None];
            }
            if !super::bar::opens_quick(st) {
                v.extend([i(g::WIFI[4], tr("Quick settings"), Act::Open(What::Quick(Quick::Main))), None]);
            }
            let on = if let Menu::Island(i) = m { Some(*i) } else { None };
            let few = on.map_or(vec![], |i| own(st, i));
            if !few.is_empty() {
                v.extend(few);
                v.push(None);
            }
            let to = on.map_or(Page::General, page);
            v.push(i(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(to))));
            if to != Page::Islands {
                v.push(i(g::ISLANDS, tr("What is on the bar"), Act::Open(What::Settings(Page::Islands))));
            }
            // The tray goes with its icons.
            if let Some(gone) = on.filter(|i| !i.fixed() && *i != Island::Tray) {
                let (screen, main) = (st.key(ctx.monitor).to_owned(), !st.beside(ctx.monitor));
                v.push(i(g::HIDE, tr("Hide from the bar"), Act::Set(std::rc::Rc::new(move |c: &mut Config| c.bar.rows_mut(&screen, main).put(gone, None)))));
            }
            v.extend([
                None,
                i(g::SPEED, tr("Task Manager"), Act::Url(smooth_platform::util::system("taskmgr.exe"))),
                i(g::RESTART, tr("Restart Explorer"), Act::RestartExplorer),
                None,
                i(g::CLOSE, tr("Quit"), Act::Quit),
            ]);
            v
        }
        Menu::Language => {
            let now = st.cfg.general.language.as_str();
            let line = |code: &str, label: &str| {
                let chosen = code.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.language = chosen.clone()));
                i(if now == code { g::CHECK } else { NONE }, label, act)
            };
            let mut v = vec![line(smooth_core::i18n::AUTO, tr("Auto"))];
            v.extend(smooth_core::i18n::locales().iter().map(|l| line(l.code, l.name())));
            v
        }
        Menu::Calendar => {
            let line = |of: Calendar| {
                i(if st.cfg.general.calendar == of { g::CHECK } else { NONE }, super::settings::calendar_name(of), Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.calendar = of)))
            };
            Calendar::MAIN.map(line).into()
        }
        Menu::SecondCalendar => {
            let line = |of: Calendar| {
                i(
                    if st.cfg.general.second_calendar == of { g::CHECK } else { NONE },
                    super::settings::calendar_name(of),
                    Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.second_calendar = of)),
                )
            };
            Calendar::ALL.iter().filter(|of| **of != st.cfg.general.calendar).map(|of| line(*of)).collect()
        }
        Menu::Glow => {
            let line =
                |of: EdgeGlow| i(if st.cfg.bar.edge_glow == of { g::CHECK } else { NONE }, super::settings::glow_name(of), Act::Set(std::rc::Rc::new(move |c: &mut Config| c.bar.edge_glow = of)));
            super::settings::GLOWS.map(line).into()
        }
        Menu::Fonts => {
            let now = st.cfg.look.font.as_str();
            let line = |font: &str, label: &str| {
                let chosen = font.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| c.look.font = chosen.clone()));
                i(if now.eq_ignore_ascii_case(font) { g::CHECK } else { NONE }, label, act)
            };
            // The one in use comes first, even if it is not installed any more.
            let used = Some(now).filter(|n| !n.is_empty()).map(|n| line(n, n));
            let others = st.fonts.iter().filter(|f| !f.eq_ignore_ascii_case(now)).map(|f| line(f, f));
            [line("", tr("Like Windows"))].into_iter().chain(used).chain([None]).chain(others).collect()
        }
        Menu::Engine => {
            let now = st.cfg.search.engine;
            let line = |e: Engine, label: &str| i(if now == e { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c: &mut Config| c.search.engine = e)));
            Engine::KNOWN.iter().map(|k| line(k.0, k.1)).chain([None, line(Engine::Own, tr("Another one"))]).collect()
        }
        Menu::System => {
            let tools = ["Installed apps", "Power options", "Event Viewer", "About this PC", "Device Manager", "Network connections", "Disk Management", "Computer Management"];
            let mut v: Vec<_> = tools.into_iter().filter_map(search::tool).map(|(glyph, label, act)| i(glyph, label, act)).collect();
            v.extend([
                i(g::CODE, tr("Terminal"), Act::Terminal(false)),
                i(g::SHIELD, tr("Terminal (Admin)"), Act::Terminal(true)),
                None,
                i(g::SPEED, tr("Task Manager"), Act::Url(util::system("taskmgr.exe"))),
                i(g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
                i(g::FOLDER, tr("File Explorer"), Act::Url(util::files())),
                i(g::SEARCH, tr("Search"), Act::Open(What::Start)),
                i(g::WINDOW, tr("Run"), Act::RunDialog),
                None,
                i(g::POWER, tr("Shut down or sign out"), Act::Open(What::Menu(Menu::Power))),
                i(g::HIDE, tr("Show desktop"), Act::ShowDesktop),
            ]);
            v
        }
        Menu::Screens => {
            let now = st.only().map(|d| &d.key);
            let line = |key: Option<&String>, label: &str| i(if now == key { g::CHECK } else { NONE }, label, Act::Only(key.cloned()));
            [line(None, tr("Main screen"))].into_iter().chain(st.choice().map(|d| line(Some(&d.key), &d.name))).collect()
        }
        Menu::Date => {
            let line = |d: DateShows| {
                let act = Act::Set(std::rc::Rc::new(move |c: &mut smooth_core::config::Config| c.status.date = d));
                i(if st.cfg.status.date == d { g::CHECK } else { NONE }, &super::settings::date_name(st, d), act)
            };
            DateShows::ALL.iter().map(|d| line(*d)).collect()
        }
        Menu::Keyboard => {
            let now = &st.keyboard;
            let mut v: Vec<_> = now.layouts.iter().map(|l| i(if l.id == now.id { g::CHECK } else { NONE }, &l.name, Act::Keyboard(l.id))).collect();
            v.extend([None, i(g::SETTINGS, tr("Language settings"), Act::Url("ms-settings:regionlanguage".into()))]);
            v
        }
        Menu::AtRest => {
            let now = st.cfg.pill.at_rest;
            let line = |(which, label): (AtRest, &str)| i(if now == which { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.pill.at_rest = which)));
            super::settings::at_rest().map(line).into()
        }
        Menu::SongWidth => {
            let now = st.cfg.pill.song_width;
            let line = |(label, w): (&str, f32)| i(if now == w { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.pill.song_width = w)));
            [(tr("Automatic"), 0.0), (tr("Narrow"), 110.0), (tr("Normal"), 170.0), (tr("Wide"), 260.0)].map(line).into()
        }
        Menu::Desktops => {
            let desks = &st.desks;
            let mut v: Vec<_> = (0..desks.all.len()).map(|n| i(if n == desks.shown { g::CHECK } else { NONE }, &super::bar::desk_name(st, n), Act::Desktop(n))).collect();
            v.extend([None, i(g::ADD, tr("New desktop"), Act::NewDesktop)]);
            if desks.all.len() > 1 {
                v.push(i(g::CLOSE, tr("Close desktop"), Act::CloseDesktop));
            }
            v.extend([i(g::TASK_VIEW, tr("Task View"), Act::TaskView), None]);
            v.extend(own(st, Island::Desktops));
            v.extend([None, i(g::ISLANDS, tr("What is on the bar"), Act::Open(What::Settings(Page::Islands)))]);
            v
        }
        Menu::Drive => {
            let bar = &st.cfg.bar;
            let line = |to: String, label: &str, now| i(if now { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.drive = to.clone())));
            let shown = bar.drives(&st.stats.disks, |d| d.letter);
            let all = bar.drive == Bar::ALL_DRIVES;
            let mut v: Vec<_> = st.stats.disks.iter().map(|d| line(d.letter.into(), &d.name(), !all && shown.contains(d))).collect();
            v.push(line(Bar::ALL_DRIVES.into(), tr("All together"), all));
            v
        }
        Menu::RecycleBin => {
            vec![i(g::FOLDER, tr("Open"), Act::Url(super::bar::BIN.into())), None, bad(g::DELETE, tr("Empty Recycle Bin"), Act::EmptyRecycleBin)]
        }
        Menu::Adapter => {
            let now = &st.cfg.bar.adapter;
            let line = |id: &str, label: &str| {
                let to = id.to_string();
                i(if now == id { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.adapter = to.clone())))
            };
            std::iter::once(line("", tr("Automatic"))).chain(st.adapters.iter().map(|a| line(&a.id, &a.name))).collect()
        }
        Menu::Card => {
            let now = &st.cfg.bar.card;
            let line = |to: &str, label: &str| {
                let to = to.to_string();
                i(if *now == to { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.card = to.clone())))
            };
            std::iter::once(line("", tr("Automatic"))).chain(st.cards().iter().map(|c| line(c, c))).collect()
        }
        Menu::Limits => {
            let now = st.cfg.ai.detail;
            let line = |(which, label): (Detail, &str)| i(if now == which { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.ai.detail = which)));
            super::settings::details().map(line).into()
        }
        Menu::Power => {
            let mut v = vec![i(g::LOCK, tr("Lock"), Act::Session(Session::Lock)), i(g::MOON, tr("Sleep"), Act::Session(Session::Sleep))];
            if st.can_hibernate {
                v.push(i(g::HIBERNATE, tr("Hibernate"), Act::Session(Session::Hibernate)));
            }
            v.extend([
                i(g::SIGN_OUT, tr("Sign out"), Act::Session(Session::SignOut)),
                None,
                i(g::RESTART, tr("Restart"), Act::Session(Session::Restart)),
                i(g::POWER, tr("Shut down"), Act::Session(Session::ShutDown)),
            ]);
            v
        }
        Menu::Tray(pid, key) => {
            let (glyph, label) = if st.cfg.bar.tray_pins.contains(key) { (g::UNPIN, tr("Unpin from the bar")) } else { (g::PIN, tr("Pin to the bar")) };
            let mut rows = vec![i(glyph, label, super::quick::toggle_pin(key.clone())), i(g::HIDE, tr("Hide this icon"), super::quick::toggle_hidden(key.clone()))];
            if let Some(pid) = pid {
                rows.push(bad(g::STOP, tr("End task"), Act::EndProcess(*pid)));
            }
            rows
        }
        Menu::Sender(id, flash) => {
            let mut v = vec![i(if st.cfg.alerts.muted.contains(id) { g::CHECK } else { g::MUTE }, &tr("Keep {} quiet").replace("{}", &st.app_name(id)), Act::Hush(id.clone(), false))];
            if *flash {
                v.push(i(g::HIDE, tr("Ignore when it flashes"), Act::Hush(id.clone(), true)));
            }
            // Where the next ones show.
            let bar = (st.cfg.alerts.in_gap, st.cfg.alerts.above);
            let line = |label: &str, to: ((bool, bool), Corner)| {
                let now = st.cfg.alerts.in_pill && (bar, st.cfg.alerts.card) == to;
                i(if now { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c: &mut Config| (c.alerts.in_pill, ((c.alerts.in_gap, c.alerts.above), c.alerts.card)) = (true, to))))
            };
            v.extend([None, says(QUESTION, tr("Show new ones").into())]);
            v.extend([(super::above_the_bar(st), (true, true)), (tr("In a gap of the bar"), (true, false)), (tr("In the pill"), (false, bar.1))].map(|(label, at)| line(label, (at, Corner::Off))));
            v.extend([("↖", Corner::TopLeft), ("↗", Corner::TopRight), ("↙", Corner::BottomLeft), ("↘", Corner::BottomRight)].map(|(label, at)| line(label, (bar, at))));
            v
        }
        Menu::Stash(id) => {
            let Some(x) = st.stash.items.iter().find(|i| i.id == *id) else { return vec![] };
            let mut v = vec![
                i(g::PASTE, tr("Paste"), Act::Paste(*id)),
                i(g::COPY, tr("Copy"), Act::StashCopy(*id)),
                i(if x.pinned { g::UNPIN } else { g::PIN }, if x.pinned { tr("Unpin") } else { tr("Keep") }, Act::StashPin(*id)),
                None,
            ];
            match &x.kind {
                StashKind::Files(f) => {
                    if let Some(f) = f.first() {
                        v.push(i(g::WINDOW, tr("Open"), Act::Url(f.clone())));
                        v.push(i(g::FOLDER, tr("Show in folder"), Act::Reveal(f.clone())));
                    }
                }
                StashKind::Text(_) if x.color().is_some() => {
                    v.extend(x.color().into_iter().flat_map(|c| [c.hex().to_uppercase(), c.css_rgb(), c.css_hsl()]).map(|f| i(g::COPY, &f, Act::Copy(f.clone()))))
                }
                StashKind::Text(t) => {
                    if smooth_core::stash::clean_plain_text(t) != *t {
                        v.push(i(g::TEXT, "Paste clean plain text", Act::PastePlain(*id)));
                    }
                    if let Some(l) = x.link() {
                        v.push(i(g::GLOBE, tr("Open link"), Act::Url(l.into())));
                    }
                    if let Some(dec) = smooth_core::stash::decode_url(t) {
                        v.push(i(g::COPY, "Copy decoded URL", Act::Copy(dec)));
                    }
                    if let Some(pretty) = smooth_core::stash::format_json(t) {
                        v.push(i(g::COPY, "Copy formatted JSON", Act::Copy(pretty)));
                    }
                    if let Some(b64) = smooth_core::stash::decode_base64(t) {
                        v.push(i(g::COPY, "Copy decoded Base64", Act::Copy(b64)));
                    }
                }
                StashKind::Image(p) => {
                    let reveal = st.shot_files.get(id).cloned().unwrap_or_else(|| p.clone());
                    v.extend([i(g::WINDOW, tr("Open"), Act::Url(p.clone())), i(g::EDIT, tr("Draw on it"), Act::Edit(p.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(reveal))]);
                    if st.reads == Some(true) {
                        v.push(i(g::TEXT, tr("Copy the text in it"), Act::Words(p.clone())));
                    }
                }
                _ => {}
            }
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
            v.push(bad(g::DELETE, tr("Delete"), Act::StashDelete(*id)));
            v
        }
    }
}

/// The letters stand in rows, so that they are close to each other.
const LETTER: f32 = 38.0;
const LETTERS: usize = 7;

fn letters(ui: &mut Ui) {
    let mut a = ui.p.area().inset(PAD, PAD);
    let all = crate::views::start::letters(ui.st);
    for row in all.chunks(LETTERS) {
        let mut line = a.cut_top(LETTER);
        for (l, _) in row {
            let (r, l) = (line.cut_left(LETTER), l.to_string());
            ui.spot(r.inset(1.0, 1.0), &l, ROUND, Act::Letter(l.chars().next().unwrap_or_default()));
            ui.center(&l, r, 14.0, 600, ui.c.text);
        }
    }
}

/// So much of a list without end is seen at once. The half row says that there is more.
const SEEN: f32 = 10.5 * ROW;
fn scrolls(m: &Menu) -> bool {
    *m == Menu::Fonts
}
/// The languages are read down one column after the other, so that all of them are seen at once.
fn columns(m: &Menu) -> usize {
    match m {
        Menu::Language => 3,
        _ => 1,
    }
}
fn tall(i: &Option<Item>, row: f32) -> f32 {
    match i {
        None => GAP,
        Some(i) if i.glyph == NOTE => NOTE_H,
        Some(_) => row,
    }
}
fn height(items: &[Option<Item>], row: f32) -> f32 {
    items.iter().map(|i| tall(i, row)).sum()
}
/// Less where a long menu would not fit above the bar otherwise.
fn row_height(ctx: Ctx, items: &[Option<Item>]) -> f32 {
    let rows = items.iter().flatten().count().max(1);
    let room = ctx.h - 90.0 - (items.len() - rows) as f32 * GAP;
    (room / rows as f32).floor().clamp(20.0, ROW)
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    if *m == Menu::Letters {
        let n = crate::views::start::letters(st).len().max(1);
        return (n.min(LETTERS) as f32 * LETTER + 2.0 * PAD, n.div_ceil(LETTERS) as f32 * LETTER + 2.0 * PAD);
    }
    let v = items(st, ctx, m);
    let w = v.iter().flatten().map(|i| match i.glyph {
        QUESTION => sh.measure(&i.label, 13.0, 600, None).0 - 28.0,
        NOTE => sh.measure(&i.label, 12.0, 400, None).0 - 28.0,
        _ => sh.measure(&i.label, 13.0, 400, None).0 + if matches!(i.act, Act::Open(What::Menu(_))) { 18.0 } else { 0.0 },
    });
    let cols = columns(m);
    let w = w.fold(if cols > 1 { 0.0 } else { 120.0 }, f32::max).min(if matches!(m, Menu::App(_)) { 400.0 } else { 320.0 });
    let first = &v[..v.len().div_ceil(cols)];
    let h = if scrolls(m) { height(&v, ROW).min(SEEN) } else { height(first, row_height(ctx, first)) };
    ((w.ceil() + 54.0) * cols as f32 + 2.0 * PAD, h + 2.0 * PAD)
}

pub fn draw(ui: &mut Ui, m: &Menu) {
    if *m == Menu::Letters {
        return letters(ui);
    }
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut items = items(ui.st, ui.ctx, m);
    if scrolls(m) {
        ui.out.body = Some((a, height(&items, ROW)));
        return;
    }
    let (n, w) = (items.len().div_ceil(columns(m)), a.w / columns(m) as f32);
    let row = row_height(ui.ctx, &items[..n]);
    while !items.is_empty() {
        let rest = items.split_off(n.min(items.len()));
        rows(ui, a.cut_left(w), std::mem::replace(&mut items, rest), row);
    }
}
/// The rows of a menu that scrolls.
pub fn body(ui: &mut Ui, m: &Menu) {
    rows(ui, ui.p.area(), items(ui.st, ui.ctx, m), ROW);
}
fn rows(ui: &mut Ui, mut a: Rect, items: Vec<Option<Item>>, row: f32) {
    let c = ui.c;
    let mut items = items.into_iter().peekable();
    while let Some(i) = items.next() {
        let r = a.cut_top(tall(&i, row));
        let Some(i) = i else {
            ui.p.fill(rect(r.x + 11.0, r.cy() - 0.5, r.w - 22.0, 1.0), 0.0, c.line);
            continue;
        };
        if i.glyph == NOTE {
            ui.text(&i.label, rect(r.x + 11.0, r.y - 5.0, r.w - 22.0, 18.0), 12.0, 400, c.dim);
            continue;
        }
        if i.glyph == QUESTION {
            // Above rows it is the name of what follows, otherwise what is asked.
            if items.peek().is_some_and(|next| next.as_ref().is_some_and(|n| n.glyph != NOTE)) {
                ui.text(&i.label, r.inset(11.0, 0.0).offset(0.0, 3.0), 12.0, 600, c.dim);
            } else {
                ui.text(&i.label, r.inset(11.0, 0.0), 13.0, 600, c.text);
            }
            continue;
        }
        let sub = matches!(i.act, Act::Open(What::Menu(_)));
        ui.spot(r, &i.label, ROUND, i.act);
        let mut q = r.inset(11.0, 0.0);
        let col = if i.bad { c.bad } else { c.text };
        let place = q.cut_left(16.0);
        if i.glyph != NONE {
            ui.p.icon(i.glyph, place, 15.0, if i.bad { c.bad } else { c.dim });
        }
        q.cut_left(12.0);
        if sub {
            let arrow = q.cut_right(14.0);
            ui.p.icon(g::RIGHT, arrow, 10.0, c.dim);
        }
        ui.text(&i.label, q, 13.0, 400, col);
    }
}

/// Windows-style single-key accelerators for `Win+X` (`Menu::System`) and its power submenu (`Menu::Power`).
/// Enables classic sequences such as `Win+X, U, U` (Shut down) and `Win+X, U, R` (Restart).
pub fn shortcut(menu: &Menu, vk: u16, can_hibernate: bool) -> Option<Act> {
    let key = u8::try_from(vk).ok()?.to_ascii_uppercase() as char;
    match menu {
        Menu::System => match key {
            'F' => search::tool("Installed apps").map(|t| t.2),
            'O' => search::tool("Power options").map(|t| t.2),
            'V' => search::tool("Event Viewer").map(|t| t.2),
            'Y' => search::tool("About this PC").map(|t| t.2),
            'M' => search::tool("Device Manager").map(|t| t.2),
            'W' => search::tool("Network connections").map(|t| t.2),
            'K' => search::tool("Disk Management").map(|t| t.2),
            'G' => search::tool("Computer Management").map(|t| t.2),
            'I' => Some(Act::Terminal(false)),
            'A' => Some(Act::Terminal(true)),
            'T' => Some(Act::Url(util::system("taskmgr.exe"))),
            'N' => Some(Act::Url("ms-settings:".into())),
            'E' => Some(Act::Url(util::files())),
            'S' => Some(Act::Open(What::Start)),
            'R' => Some(Act::RunDialog),
            'U' => Some(Act::Open(What::Menu(Menu::Power))),
            'D' => Some(Act::ShowDesktop),
            _ => None,
        },
        Menu::Power => match key {
            'L' => Some(Act::Session(Session::Lock)),
            'S' => Some(Act::Session(Session::Sleep)),
            'H' if can_hibernate => Some(Act::Session(Session::Hibernate)),
            'I' => Some(Act::Session(Session::SignOut)),
            'R' => Some(Act::Session(Session::Restart)),
            'U' => Some(Act::Session(Session::ShutDown)),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_typeface_in_use_comes_first_and_only_once() {
        let mut st = crate::ui::tests::state();
        st.fonts = ["Arial", "Consolas", "Georgia"].map(String::from).into();
        let mut list = |font: &str| {
            st.cfg.look.font = font.into();
            let all = items(&st, crate::ui::tests::screen(1080.0), &Menu::Fonts);
            let chosen: Vec<_> = all.iter().flatten().filter(|i| i.glyph == g::CHECK).map(|i| i.label.clone()).collect();
            (chosen, all.into_iter().flatten().skip(1).map(|i| i.label).collect::<Vec<_>>())
        };
        assert_eq!(list(""), (vec!["Like Windows".into()], vec!["Arial".into(), "Consolas".into(), "Georgia".into()]));
        assert_eq!(list("georgia"), (vec!["georgia".into()], vec!["georgia".into(), "Arial".into(), "Consolas".into()]));
        assert_eq!(list("Gone").1.len(), 4, "one that is not there any more can be seen and left");
    }
    #[test]
    fn the_menu_of_an_island_leads_to_what_belongs_to_it() {
        let st = crate::ui::tests::state();
        let leads = |m: Menu| {
            let all = items(&st, crate::ui::tests::screen(1080.0), &m);
            let first = all.iter().flatten().find(|i| i.glyph == g::SETTINGS).map(|i| i.act.clone());
            let hides = all.into_iter().flatten().find(|i| i.glyph == g::HIDE).map(|i| i.act);
            (matches!(first, Some(Act::Open(What::Settings(p))) if p == if let Menu::Island(i) = m { page(i) } else { Page::General }), hides)
        };
        assert!(matches!(leads(Menu::Bar), (true, None)));
        for i in [Island::Status, Island::Pill, Island::Apps, Island::Tray] {
            assert!(matches!(leads(Menu::Island(i)), (true, None)), "{i:?} stays");
        }
        // The rest is on the page of all islands, and one line for that is enough.
        let to_islands = items(&st, crate::ui::tests::screen(1080.0), &Menu::Island(Island::Github)).into_iter().flatten();
        assert_eq!(to_islands.filter(|i| matches!(i.act, Act::Open(What::Settings(Page::Islands)))).count(), 1);
        let (true, Some(Act::Set(hide))) = leads(Menu::Island(Island::Memory)) else { panic!() };
        let mut c = Config::default();
        c.bar.put(Island::Memory, Some(smooth_core::config::Zone::Right));
        hide(&mut c);
        assert_eq!(c.bar.zone(Island::Memory), None);
    }
    #[test]
    fn an_island_has_its_own_settings_at_hand() {
        let mut st = crate::ui::tests::state();
        let ctx = crate::ui::tests::screen(1080.0);
        let on = |st: &State, i| choices(st, ctx, &Menu::Island(i)).into_iter().filter(|c| c.1).map(|c| c.0).collect::<Vec<_>>();
        let choose = |st: &mut State, i, label: &str| {
            let Some((_, _, Act::Set(f))) = choices(st, ctx, &Menu::Island(i)).into_iter().find(|c| c.0 == label) else { panic!("no {label}") };
            f(&mut st.cfg);
        };
        assert_eq!(on(&st, Island::Cpu), ["Full"]);
        choose(&mut st, Island::Cpu, "Only the number");
        assert_eq!((on(&st, Island::Cpu), on(&st, Island::Memory)), (vec!["Only the number".into()], vec!["Full".into()]), "for this one alone");
        choose(&mut st, Island::Disk, "Activity");
        assert_eq!(on(&st, Island::Disk), ["Full", "Activity"]);
        st.cfg.bar.edge = Edge::Left;
        assert_eq!(on(&st, Island::Disk), ["Activity"], "there is one form on an upright bar");

        // The keys of the music are where one says, also when there were none.
        st.track = Some(crate::state::tests::track("Player", true));
        st.cfg.pill.keys = false;
        assert!(!on(&st, Island::Pill).contains(&"In the pill".to_string()));
        choose(&mut st, Island::Pill, "In the pill");
        assert!(st.cfg.pill.keys && !st.cfg.pill.keys_pill);
        choose(&mut st, Island::Pill, "Always show");
        assert!(!st.cfg.pill.keys_pill && st.cfg.pill.keys_always, "in either form");
        choose(&mut st, Island::Pill, "Off");
        assert!(!st.cfg.pill.keys && on(&st, Island::Pill).contains(&"Off".to_string()));
        choose(&mut st, Island::Pill, "Music from Player");
        assert_eq!(st.cfg.pill.quiet, ["Player"]);
        assert!(!on(&st, Island::Pill).contains(&"Music from Player".to_string()));
    }
    #[test]
    fn win_x_and_power_menu_accelerators_match_windows() {
        assert!(matches!(shortcut(&Menu::System, b'U' as u16, false), Some(Act::Open(What::Menu(Menu::Power)))));
        assert!(matches!(shortcut(&Menu::System, b'I' as u16, false), Some(Act::Terminal(false))));
        assert!(matches!(shortcut(&Menu::System, b'A' as u16, false), Some(Act::Terminal(true))));
        assert!(matches!(shortcut(&Menu::System, b'R' as u16, false), Some(Act::RunDialog)));
        assert!(matches!(shortcut(&Menu::System, b'D' as u16, false), Some(Act::ShowDesktop)));
        assert!(matches!(shortcut(&Menu::Power, b'U' as u16, false), Some(Act::Session(Session::ShutDown))));
        assert!(matches!(shortcut(&Menu::Power, b'R' as u16, false), Some(Act::Session(Session::Restart))));
        assert!(matches!(shortcut(&Menu::Power, b'S' as u16, false), Some(Act::Session(Session::Sleep))));
        assert!(matches!(shortcut(&Menu::Power, b'I' as u16, false), Some(Act::Session(Session::SignOut))));
        assert!(matches!(shortcut(&Menu::Power, b'L' as u16, false), Some(Act::Session(Session::Lock))));
        assert!(shortcut(&Menu::Power, b'H' as u16, false).is_none());
        assert!(matches!(shortcut(&Menu::Power, b'H' as u16, true), Some(Act::Session(Session::Hibernate))));
        assert!(shortcut(&Menu::Bar, b'U' as u16, true).is_none());
    }
}
