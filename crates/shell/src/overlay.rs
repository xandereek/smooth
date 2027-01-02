//! One screen: its two windows, the islands and whatever is open above them.
use crate::clips::Flight;
use crate::layout;
use crate::state::*;
use crate::surface::{px, Cx, Place, Spout, Surface};
use crate::ui::{Ctx, Spot, Ui};
use crate::views;
use crate::win;
use smooth_compose::frames::{self, Wake};
use smooth_compose::glass::{fade, fade_late, go_at, put};
use smooth_compose::painter::Shared;
use smooth_compose::parts::{glide, Frame, Lens};
use smooth_compose::play::{Away, Carrier, Held, Touch};
use smooth_compose::shuffle::{Card, Path, Role, Shuffle};
use smooth_compose::{Backdrop, Bitmap, Gfx, Glass, GlassStyle, Layer, LiquidEngine, LiquidParams, LiquidShape, LiquidTarget, Mouth, Shape, Stage, Thumbs, Trip};
use smooth_core::color::Color;
use smooth_core::config::{Backing, Corner, Edge, EdgeGlow, Island, StartAt, SwitcherAt, TrayDrop, Zone};
use smooth_core::layout::Seat;
use smooth_core::shuffle::{self, Way};
use smooth_core::{rect, Rect};
use smooth_motion::{Animated, Motion, Spring};
use smooth_platform::taskbar::{strip_rect, Strip};
use smooth_platform::util::Monitor;
use smooth_platform::wins::{self, Landing};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// The three buttons of a window together, in pixels at 100 % scaling.
const BUTTONS: f32 = 138.0;
/// How high they are at most.
const BUTTONS_HIGH: f32 = 48.0;

/// Pixels of an edge those buttons take on a screen. They follow its scaling, not the size chosen for the bar.
fn buttons(edge: Edge, scale: f32, whole: i32) -> i32 {
    ((if edge.upright() { BUTTONS_HIGH } else { BUTTONS } * scale).round() as i32).min(whole)
}

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
    /// Override which island expands into this panel.
    pub owner: Option<Island>,
}

/// A window taken from the bar by its picture, on its way to another place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub win: isize,
    /// The pointer, on the desktop, and where on the picture it holds it, in units of the interface.
    pub at: (i32, i32),
    pub grip: (f32, f32),
    /// How large the picture is, also in those units.
    pub size: (f32, f32),
    /// The part of the desktop where letting go puts it back.
    pub home: Rect,
    /// Where it goes when it is let go now, if anywhere.
    pub to: Option<Landing>,
}

/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    grows_on(st, st.main, w)
}
fn grows_on(st: &State, monitor: isize, w: &What) -> Option<Island> {
    let owner = match w {
        // It comes out of the middle of the bar, whatever is there.
        What::Start => [Island::Apps, Island::Pill].into_iter().find(|i| st.rows(monitor).zone(*i) == Some(Zone::Middle)),
        _ => panel_owner(w),
    };
    owner.filter(|_| !floats(st, w))
}
/// Which island a concrete open panel grows out of, respecting any per-click owner override.
pub fn panel_grows_from(st: &State, p: &Panel) -> Option<Island> {
    if floats(st, &p.what) {
        return None;
    }
    p.owner.or_else(|| grows_on(st, p.monitor, &p.what))
}
/// Whether a panel that could grow out of an island opens beside the bar instead. Start can do so on its own, and the icons
/// behind the arrow always do: their island has to be there for those that are pulled onto the bar. So does a screenshot that is
/// not in the pill.
pub fn floats(st: &State, w: &What) -> bool {
    *w == What::Widget(Island::Tray)
        || *w == What::Shot && st.cfg.alerts.in_gap
        || panel_owner(w).is_some() && (st.cfg.bar.floats() || *w == What::Start && (st.start_over || st.cfg.search.start_at != StartAt::Pill))
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(w: &What) -> Option<Island> {
    match w {
        What::Home | What::Player | What::Start | What::Code | What::Clips | What::Shot | What::Update => Some(Island::Pill),
        What::Quick(_) => Some(Island::Status),
        _ => layout::widget_owner(w),
    }
}
/// The places of the islands while that is open. The pill of an upright bar says less where it would lie down on it.
pub fn arrange(st: &State, sh: &Shared, ctx: &mut Ctx, open: Option<&Panel>, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    if st.no_place.get() == Some(ctx.monitor) {
        st.no_place.set(None);
    }
    let places = layout::islands(st, sh, ctx, grown);
    let pill = places.iter().find(|p| p.0 == Island::Pill && st.pill_lies(ctx.monitor)).map(|p| p.1);
    let Some((p, b)) = open.zip(pill) else { return places };
    let a = place_of(st, sh, *ctx, &Panel { from: layout::anchored(&p.what, p.from, &places), ..p.clone() }, None);
    if a.x >= b.right() || b.x >= a.right() || a.y >= b.bottom() || b.y >= a.bottom() {
        return places;
    }
    st.no_place.set(Some(ctx.monitor));
    layout::islands(st, sh, ctx, grown)
}

/// Where something goes that is open. `apps`: their island, if its icons get larger under the pointer.
pub fn place_of(st: &State, sh: &Shared, ctx: Ctx, p: &Panel, apps: Option<Rect>) -> Rect {
    let s = views::size(st, sh, ctx, &p.what);
    match &p.what {
        What::Settings(_) => layout::aside(ctx, s, st.settings_at).0,
        What::Switcher if st.stays => rect(0.0, 0.0, ctx.w, ctx.h),
        What::Switcher if st.cfg.switcher.place == SwitcherAt::Bar => {
            let (edge, screen) = (st.cfg.bar.edge, (ctx.w, ctx.h));
            let middle = Seat { at: edge.turn(screen).0 / 2.0, ..Default::default() };
            layout::above(st, ctx, edge.place(screen, middle), s, 10.0)
        }
        w if in_the_middle(w) => layout::middle(ctx, s),
        w if centred(st, w) => views::start::middle(st, ctx, s),
        What::StartFolder(_) => p.from.center(s.0, s.1),
        What::Note | What::MediaKeys => p.from,
        What::Menu(_) if p.from.w > 0.0 => layout::beside(st, ctx, p.from, s),
        What::Menu(_) => layout::at(st, ctx, p.from.x, p.from.y, s),
        // Magnified apps reach above the bar.
        What::Tip(_) => layout::above(st, ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
        What::Shot if st.cfg.alerts.in_gap => layout::above(st, ctx, p.from, s, 10.0),
        // Start without an island on this screen to grow out of.
        w if floats(st, w) || *w == What::Start => layout::popover(st, ctx, p.from, s),
        _ => layout::above(st, ctx, p.from, s, 10.0),
    }
}

/// Start can open in the middle of the screen too.
fn centred(st: &State, w: &What) -> bool {
    *w == What::Start && st.cfg.search.start_at == StartAt::Middle
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Settings(_) | What::Welcome(_) | What::Switcher)
}

/// Past the side of the screen a card is next to, which is where it comes from and leaves to.
fn beyond(ctx: Ctx, r: Rect) -> Rect {
    rect(if r.cx() < ctx.w / 2.0 { -r.w } else { ctx.w }, r.y, r.w, r.h)
}
/// Past the edge the bar is at.
fn over(edge: Edge, ctx: Ctx, r: Rect) -> Rect {
    let s = edge.seat((ctx.w, ctx.h), r);
    edge.place((ctx.w, ctx.h), Seat { off: -s.deep, ..s })
}

/// Room around the bar for its shadow, for magnified apps and for the light where the pointer calls it.
const REACH: f32 = 40.0;

/// Tie what is drawn to the edge of the window that stays where it is when the window gets larger or smaller.
fn pin(desk: &ContainerVisual, edge: Edge, m: &Monitor) -> Result<()> {
    let (x, y) = match edge {
        Edge::Bottom => (0.0, 1.0),
        Edge::Right => (1.0, 0.0),
        Edge::Top | Edge::Left => (0.0, 0.0),
    };
    desk.SetRelativeOffsetAdjustment(Vector3 { X: x, Y: y, Z: 0.0 })?;
    desk.SetOffset(Vector3 { X: -x * m.w as f32, Y: -y * m.h as f32, Z: 0.0 })
}

/// How much of the bar a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Here,
    /// Only the pill, because it has something to say.
    Pill,
    /// Nothing of it, but there is a panel in the middle of the screen, or something new.
    Panel,
    /// Nothing at all, and the window is gone too.
    Gone,
}

/// What decides about that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// The bar is not wanted right now.
    pub away: bool,
    /// The pointer called it back.
    pub revealed: bool,
    /// Something belonging to the bar is open.
    pub used: bool,
    pub middle: bool,
    pub news: bool,
}
impl Side {
    pub fn of(s: Scene) -> Side {
        match s {
            _ if !s.away || s.revealed || s.used => Side::Here,
            _ if s.news => Side::Pill,
            _ if s.middle => Side::Panel,
            _ => Side::Gone,
        }
    }
    pub fn shows(self, i: Island) -> bool {
        match self {
            Side::Here => true,
            Side::Pill => i == Island::Pill,
            Side::Panel | Side::Gone => false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Shown {
    pub panel: Option<Panel>,
    pub menu: Option<Panel>,
    /// A layered submenu opened from `menu` (e.g. `Win+X` -> `Shut down or sign out`).
    pub submenu: Option<Panel>,
    pub tip: Option<Panel>,
    /// The colour preview outlives hover and the bar itself.
    /// An island that is being dragged: on which screen, and where its middle is. On the others it only changes places.
    pub held: Option<(isize, Island, f32)>,
    pub cargo: Option<Cargo>,
}

/// The layers of a screen, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    SubMenu,
    Menu,
    Note,
    News,
    /// What tells for a moment how loud or bright it is.
    Short,
    Keys,
    Sheet,
    Pop,
    Bar(Island),
}

/// What tells about something new: the pill, or an island of its own.
pub fn teller(st: &State) -> Slot {
    if st.cfg.alerts.in_gap {
        Slot::News
    } else {
        Slot::Bar(Island::Pill)
    }
}

/// How often to ask again for the same strip. Explorer may have its reasons, and asking moves maximised windows.
const STRIP_TRIES: u8 = 5;

/// Whether to ask Explorer for the strip once more. It gets a few tries, and all of them again once the strip has held.
fn ask_again(tries: &mut u8, lost: bool) -> bool {
    *tries = if lost { tries.saturating_add(1) } else { 0 };
    lost && *tries <= STRIP_TRIES
}

/// So much faster one window goes over the others when the last one is not done yet.
const HURRIED: f32 = 1.6;
/// For so long after the bar is gone its glass is ready to be seen again.
const RESTS: Duration = Duration::from_secs(3);

pub struct Overlay {
    pub m: Monitor,
    pub scale: f32,
    pub ctx: Ctx,
    pub show: isize,
    /// How much of the screen `show` covers, from the edge of the bar.
    reach: i32,
    pub edge: Edge,
    /// How far the bar reaches from the edge, in units of the interface.
    depth: f32,
    pub input: isize,
    pub input_bounds: (i32, i32, i32, i32),
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    /// A point of glass above the bar, see `feel`.
    feeler: SpriteVisual,
    /// One piece of glass from side to side, under the islands.
    band: Option<Glass>,
    /// A window fills this screen, up to the bar.
    pub filled: bool,
    /// The thin line where a hidden bar is, and its colour.
    line: Option<(Frame, Color)>,
    /// The islands, and what opens above them.
    bars: ContainerVisual,
    panels: ContainerVisual,
    touch: Touch,
    style: GlassStyle,
    wall: Option<Layer>,
    liquid: Option<LiquidTarget>,
    /// Reusable per-frame buffers for `render_liquid` to avoid allocating on every main-loop tick.
    liquid_shapes: Vec<LiquidShape>,
    liquid_rest: Vec<Rect>,
    /// The windows that Liquid Glass leaves out of what it shows, if it shows any.
    ours: Option<Vec<isize>>,
    /// Whether anybody could see it the last time.
    seen: bool,
    lens: Lens,
    /// The pointer is over the apps.
    near: std::cell::Cell<bool>,
    thumbs: Thumbs,
    thumbs_at: Option<Instant>,
    thumbs_for: Vec<(isize, Rect)>,
    /// How round those of a preview are, in pixels.
    round: f32,
    /// The desktop without its windows, below the view of all of them, and until when that is on its way out.
    stage: Option<Stage>,
    /// The glass over it, under the bar.
    pane: Option<Glass>,
    /// How much all other glass is frosted like that, from 0 to 1: a clear bar over a frosted sheet would be of two materials.
    frost: Animated,
    stage_until: Option<Instant>,
    /// A window that gets in front of the others, and those.
    shuffle: Option<Shuffle>,
    /// To which side the last one went.
    came: f32,
    strip: Option<Strip>,
    strip_tries: u8,
    pub bar: Vec<(Island, Surface)>,
    /// What takes each of them over the edge and back.
    carriers: Vec<(Island, Carrier)>,
    pop: Option<Surface>,
    sheet: Option<Surface>,
    menu: Option<Surface>,
    submenu: Option<Surface>,
    note: Option<Surface>,
    /// Where that is while somebody has it in hand, and until it has come to rest.
    pub hand: Option<Rect>,
    /// The row that is pushed out of the list of notifications, and where it belongs.
    row: Option<(Layer, Rect)>,
    /// What is new, in a gap of the bar, and whether it may show now.
    news: Option<(Surface, Carrier)>,
    pub tells: bool,
    /// The volume or another short message, away from the bar.
    short: Option<(Surface, Carrier)>,
    keys: Option<Surface>,
    keys_carrier: Option<Carrier>,
    tip: Option<Surface>,
    /// The picture under the pointer, and the outline and the shade of the place the window goes to.
    cargo: Option<Surface>,
    target: Option<[Frame; 2]>,
    leaving: Vec<(Surface, Option<Carrier>)>,
    /// Drag previews fading out after a drop, and when to remove them.
    fading_drags: Vec<(ContainerVisual, Instant)>,
    /// Only one screenshot can own the pill. Fading clipboard drags are independent.
    shot_flight: Option<ContainerVisual>,
    /// What is being dragged out of the stash.
    held: Option<Held>,
    region: Vec<(i32, i32, i32, i32, i32)>,
    pub side: Side,
    /// The pill is out without the others, so it takes the middle of the screen.
    alone: bool,
    /// What was out of sight goes to its new place unseen.
    unseen: bool,
    /// The bar has only just come back for what is to be opened.
    hidden: bool,
    /// Something is full screen here, and the edge belongs to it.
    kept_off: bool,
    /// Every click on this screen ends up with us.
    covers: bool,
    /// Pixels at the end of that edge which are left to the buttons of a window.
    spared: i32,
    /// What a tray icon has opened, while this is to stay below it.
    guest: isize,
    hide_at: Option<Instant>,
    /// When the glass stops to follow what is behind it, as nobody has seen it for a while.
    rests: Option<Instant>,
    /// The showing window is gone from the screen.
    out: bool,
}

impl Overlay {
    /// `covered`: something is full screen there, so it starts out of sight. `game`: as after `vanish`.
    pub fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor, covered: bool, game: bool) -> Result<Overlay> {
        let (show, input) = win::pair(m.x, m.y, m.w, m.h)?;
        Self::inside(gfx, st, m, show, input, covered, game).inspect_err(|_| {
            win::destroy(input);
            win::destroy(show);
        })
    }
    fn inside(gfx: &Rc<Gfx>, st: &State, m: &Monitor, show: isize, input: isize, covered: bool, game: bool) -> Result<Overlay> {
        let (scale, edge) = (m.scale * st.cfg.general.size / 100.0, st.cfg.bar.edge);
        let c = &gfx.compositor;
        // Not the topmost layer: live pictures of windows go above it.
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(smooth_platform::util::hwnd(show), false)? };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;
        // Holds everything at its place on the screen, whatever the size of `show`.
        let desk = c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&desk)?;
        pin(&desk, edge, m)?;
        let (bars, panels) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let touch = Touch::new(gfx, edge.turn((760.0 * scale, 180.0 * scale)))?;
        let feeler = c.CreateSpriteVisual()?;
        feeler.SetSize(Vector2 { X: 1.0, Y: 1.0 })?;
        desk.Children()?.InsertAtTop(&feeler)?;
        desk.Children()?.InsertAtTop(&touch.visual)?;
        desk.Children()?.InsertAtTop(&bars)?;
        desk.Children()?.InsertAtTop(&panels)?;
        let o = Overlay {
            ctx: Ctx { apps: 0, monitor: m.id, w: m.w as f32 / scale, h: m.h as f32 / scale },
            m: m.clone(),
            scale,
            show,
            reach: if edge.upright() { m.w } else { m.h },
            edge,
            depth: layout::strip(st),
            input,
            input_bounds: (0, 0, 1, 1),
            gfx: gfx.clone(),
            _target: target,
            feeler,
            band: None,
            line: None,
            filled: false,
            bars,
            panels,
            touch,
            style: GlassStyle::new(gfx, Backdrop::Solid, scale, Self::shadow(st), edge.inward(-1.0))?,
            wall: None,
            liquid: None,
            liquid_shapes: Vec::with_capacity(16),
            liquid_rest: Vec::with_capacity(16),
            ours: None,
            seen: false,
            lens: Lens::new(gfx)?,
            near: Default::default(),
            thumbs: Thumbs::new(show),
            thumbs_at: None,
            thumbs_for: vec![],
            round: 0.0,
            stage: None,
            pane: None,
            frost: Animated::new(0.0),
            stage_until: None,
            shuffle: None,
            came: if st.rtl { 1.0 } else { 0.0 },
            strip: None,
            strip_tries: 0,
            bar: vec![],
            carriers: vec![],
            pop: None,
            sheet: None,
            menu: None,
            submenu: None,
            note: None,
            hand: None,
            row: None,
            news: None,
            tells: !covered,
            short: None,
            keys: None,
            keys_carrier: None,
            tip: None,
            cargo: None,
            target: None,
            leaving: vec![],
            fading_drags: vec![],
            shot_flight: None,
            held: None,
            region: vec![],
            side: if covered { Side::Gone } else { Side::Here },
            alone: false,
            unseen: false,
            hidden: false,
            kept_off: covered,
            covers: false,
            spared: 0,
            guest: 0,
            hide_at: None,
            rests: None,
            out: false,
        };
        if !covered {
            win::visible(show, true);
        }
        if !game {
            win::visible(input, true);
        }
        Ok(o)
    }
    /// Where the icon of an app rests, in pixels of the desktop, also while the bar is hidden.
    pub fn icon(&self, id: &str) -> Option<[i16; 4]> {
        let bar = self.surface(Slot::Bar(Island::Apps)).filter(|_| !self.kept_off)?;
        let r = bar.page.out.sprites.iter().find(|s| s.key == id)?.r.offset(bar.rect.x, bar.rect.y);
        pixels(r, self.scale, (self.m.x, self.m.y))
    }
    /// How strong the shadows are, and how round.
    fn shadow(st: &State) -> (f32, f32) {
        (if st.pal.edge.is_some() { 0.0 } else { st.cfg.look.shadows / 100.0 } * if st.pal.dark { 1.0 } else { 0.55 }, st.cfg.look.corners / 100.0)
    }
    /// The light at the edge of the screen, `at` a part of the way along it. `None` if there is to be none.
    fn glow(&self, st: &State, at: f32) -> Option<Color> {
        let near = || {
            let (b, (x, y)) = (st.desktops.get(&self.m.id)?, self.edge.anchor());
            let (x, y) = if self.edge.upright() { (x, at) } else { (at, y) };
            smooth_core::color::ambient(&b.bgra, (b.w, b.h), (x, y), self.edge.turn((0.1, 0.22)))
        };
        Some(match st.cfg.bar.edge_glow {
            EdgeGlow::Off => return None,
            EdgeGlow::Accent => st.pal.accent.alpha(0.55),
            EdgeGlow::Ambient => near().unwrap_or(st.pal.accent).alpha(0.6),
            EdgeGlow::Inverted => near().unwrap_or(st.pal.accent).opposite().alpha(0.6),
            EdgeGlow::Brighten => Color::WHITE.alpha(0.3),
            EdgeGlow::Darken => Color::BLACK.alpha(0.5),
            EdgeGlow::Own => Color::parse(&st.cfg.bar.glow_colour)?.alpha(0.55),
        })
    }
    /// Pixels of the window as units of the interface.
    pub fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
    /// The keyboard on the screen covers this part of the desktop: everything moves above it.
    pub fn make_room(&mut self, keyboard: Option<(i32, i32, i32, i32)>) {
        let m = &self.m;
        let free = keyboard.map_or(m.h, |r| smooth_core::layout::above_keyboard((m.x, m.y, m.x + m.w, m.y + m.h), r));
        self.ctx.h = free as f32 / self.scale;
    }
    /// The parts of the bar that would lie on these icons of the desktop, along it.
    pub fn icons_below(&self, st: &State, icons: &[[i32; 4]]) -> Vec<(f32, f32)> {
        let place = |[x, y, w, h]: [i32; 4]| {
            let ((x, y), (w, h)) = (self.desktop_point(x, y), self.point(w, h));
            rect(x, y, w, h)
        };
        let deep = (st.cfg.bar.distance, st.cfg.bar.distance + views::bar::PILL_H);
        smooth_core::layout::icons_below(self.edge, (self.ctx.w, self.ctx.h), deep, &icons.iter().copied().map(place).collect::<Vec<_>>())
    }
    fn whole_screen(&self) -> (f32, f32) {
        (self.m.w as f32, self.m.h as f32)
    }
    /// A place on this screen as the bar sees it, in units of the interface.
    pub fn seat(&self, r: Rect) -> Seat {
        self.edge.seat((self.ctx.w, self.ctx.h), r)
    }
    /// Pixels of the desktop as units of the interface on this screen.
    pub fn desktop_point(&self, sx: i32, sy: i32) -> (f32, f32) {
        self.point(sx - self.m.x, sy - self.m.y)
    }
    /// Where along the bar a place on the desktop is.
    pub fn along(&self, (sx, sy): (i32, i32)) -> f32 {
        self.edge.turn(self.desktop_point(sx, sy)).0
    }
    /// How many pixels a place on the desktop is away from the edge of the bar.
    pub fn off_edge(&self, (sx, sy): (i32, i32)) -> i32 {
        self.edge.seat(self.whole_screen(), rect((sx - self.m.x) as f32, (sy - self.m.y) as f32, 0.0, 0.0)).off as i32
    }
    /// The other way round: a point, and the rectangle it is in.
    pub fn on_desktop(&self, at: (f32, f32), r: Rect) -> (i32, i32, RECT) {
        let point = |x: f32, y: f32| (self.m.x + (x * self.scale).round() as i32, self.m.y + (y * self.scale).round() as i32);
        let ((x, y), (left, top), (right, bottom)) = (point(at.0, at.1), point(r.x, r.y), point(r.right(), r.bottom()));
        (x, y, RECT { left, top, right, bottom })
    }
}

/// Inputs for configuring per-screen Liquid Glass in `Overlay::restyle`.
pub struct LiquidSetup<'a> {
    pub engine: &'a Arc<LiquidEngine>,
    /// All of our windows, to show what is behind them. `None` shows only the wallpaper.
    pub ours: Option<&'a [isize]>,
    pub wall: Option<&'a Rc<Bitmap>>,
    pub wake: Wake,
}

impl Overlay {
    /// Release panel-only Liquid Glass blur targets while idle.
    pub fn trim_liquid(&self) {
        if let Some(target) = &self.liquid {
            target.trim();
        }
    }
    /// Whether this monitor's Liquid Glass is currently capturing the live desktop.
    pub fn shows_desktop(&self) -> bool {
        self.liquid.as_ref().is_some_and(|t| t.shows_desktop())
    }
    /// Glass made of a Liquid Glass swapchain, a blurred picture of the wallpaper, live blur, or a plain colour.
    pub fn restyle(&mut self, st: &State, motion: Motion, solid: bool, wall: Option<&Rc<Bitmap>>, liquid: Option<LiquidSetup<'_>>) -> Result<()> {
        let wall_brush: Option<CompositionBrush> = if !solid {
            match wall {
                Some(b) => {
                    let l = self.gfx.layer()?;
                    l.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
                    l.stretch()?;
                    let brush = l.brush().cast()?;
                    self.wall = Some(l);
                    Some(brush)
                }
                None => None,
            }
        } else {
            None
        };
        let mut backdrop = None;
        if !solid {
            if let Some(LiquidSetup { engine, ours, wall: raw_wall, wake }) = liquid {
                if self.liquid.as_ref().is_none_or(|t| !t.same_engine(engine)) {
                    self.liquid = LiquidTarget::new(engine.clone(), &self.gfx.compositor, self.m.id, self.m.w as u32, self.m.h as u32, wake).ok();
                }
                self.ours = ours.map(|o| o.to_vec());
                if let Some(target) = &mut self.liquid {
                    target.set_live(self.ours.as_deref().filter(|_| self.seen));
                    if let Some(w) = raw_wall.filter(|_| ours.is_none() || !target.shows_desktop()) {
                        target.set_wallpaper(w.w, w.h, &w.bgra);
                    }
                    backdrop = Some(Backdrop::Liquid(target.brush()));
                }
            }
        }
        if backdrop.is_none() {
            self.liquid = None;
        }
        let backdrop = backdrop.unwrap_or(match wall_brush {
            _ if solid => Backdrop::Solid,
            Some(brush) => Backdrop::Wallpaper(brush),
            None => Backdrop::Live,
        });
        self.style = GlassStyle::new(&self.gfx, backdrop, self.scale, Self::shadow(st), self.edge.inward(-1.0))?;
        self.feel(st)?;
        let mut done = Ok(());
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };
        for s in self
            .bar
            .iter_mut()
            .map(|b| &mut b.1)
            .chain(self.news.iter_mut().chain(&mut self.short).map(|n| &mut n.0))
            .chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.submenu, &mut self.note, &mut self.keys, &mut self.tip, &mut self.cargo].into_iter().flatten())
        {
            // As in `refresh`, one that fails does not keep the others from it.
            done = done.and(s.redo(&cx, &self.style));
        }
        for g in self.band.iter().chain(&self.pane) {
            g.style(&self.style, &st.pal)?;
        }
        self.target = None;
        if let Some((l, _)) = self.line.take() {
            self.bars.Children()?.Remove(&l.visual)?;
        }
        done
    }

    /// All glass that is there, also what is on its way out.
    fn glass(&self) -> impl Iterator<Item = &Glass> {
        let slots = [&self.pop, &self.sheet, &self.menu, &self.submenu, &self.note, &self.keys, &self.tip, &self.cargo].into_iter().flatten();
        self.bar
            .iter()
            .map(|b| &b.1)
            .chain(slots)
            .chain(self.news.iter().chain(&self.short).map(|n| &n.0))
            .chain(self.leaving.iter().map(|l| &l.0))
            .map(|s| &s.glass)
            .chain(&self.band)
            .chain(&self.pane)
    }
    /// How long what was set in motion just now will move. The compositor does not know about it yet.
    pub fn sets_out(&self, now: Instant) -> Duration {
        self.glass().filter(|g| g.waits()).map(|g| g.left(now)).max().unwrap_or_default()
    }
    /// Now it does.
    pub fn started(&self, now: Instant) {
        self.glass().for_each(|g| g.started(now));
    }

    /// The glass follows what is behind it only while it is `seen`. Returns whether that is news.
    fn look_behind(&mut self, seen: bool) -> bool {
        let news = std::mem::replace(&mut self.seen, seen) != seen;
        if let Some(target) = self.liquid.as_mut().filter(|_| news) {
            target.redraw();
            if seen {
                target.set_live(self.ours.as_deref());
            }
        }
        if news {
            // It may be back in a moment, and what is behind it takes longer than that to come.
            self.rests = (!seen).then(|| Instant::now() + RESTS);
        }
        news
    }
    /// Update the Liquid Glass swapchain for this screen, unless nobody `sees` it. While something moves, it wakes us up for
    /// each picture of the screen, at most `most` times a second.
    pub fn render_liquid(&mut self, st: &State, sees: bool, cursor: Option<(i32, i32)>, most: u32) {
        // On its way out it is seen to the end.
        let seen = sees && !self.out && (self.side != Side::Gone || self.hide_at.is_some());
        let news = self.look_behind(seen);
        if !seen {
            if self.rests.take_if(|t| *t <= Instant::now()).is_some() {
                // What it showed last would be old the next time.
                if let Some(target) = &mut self.liquid {
                    target.set_live(None);
                    target.render(&[], &[], LiquidParams::from_palette(&st.pal, self.scale, None), false, most);
                }
            }
            return;
        }
        if self.liquid.is_none() {
            return;
        }
        // The compositor has moved everything on by the time this can be seen.
        let now = Instant::now() + frames::step();
        let whole = self.whole(st);
        let news_flat = self.news.as_ref().is_some_and(|(s, _)| whole && self.flat(s.rect));
        self.liquid_shapes.clear();
        self.liquid_rest.clear();
        // So wide is the glass that is all clear, and the one that is all frosted (`panel_t` in the shader).
        let frosted = (72.0 + (175.0 - 72.0) * self.frost.value(now).clamp(0.0, 1.0)) * self.scale;
        let mut moves = !self.frost.settled(now);
        let mut expanding = news;
        let (shapes, rest) = (&mut self.liquid_shapes, &mut self.liquid_rest);
        let mut push_glass = |g: &Glass| {
            let (sh, to) = (g.seen(now), g.target().rect);
            moves |= g.moves(now);
            if sh.rect.w > 1.0 && sh.rect.h > 1.0 {
                let grows = [sh.rect.x - to.x, sh.rect.y - to.y, to.right() - sh.rect.right(), to.bottom() - sh.rect.bottom()].into_iter().fold(0.0, f32::max);
                expanding |= grows > 1.0;
                shapes.push(LiquidShape { rect: sh.rect, radius: sh.radius, grows, narrow: to.w.min(to.h).max(frosted), drop: g.holds() });
            }
            rest.push(g.target().rect);
        };
        // Below everything else: the last one counts where two of them meet.
        if let Some(p) = &self.pane {
            push_glass(p);
        }
        if whole {
            if let Some(b) = self.band.as_ref().filter(|b| b.visible() || b.leaving()) {
                push_glass(b);
            }
        }
        // A drop comes from below the island that it leaves.
        let start = self.pop.iter().chain(self.leaving.iter().map(|l| &l.0)).find(|s| s.glass.holds());
        if let Some(s) = start.filter(|s| s.glass.visible() || s.glass.leaving()) {
            push_glass(&s.glass);
        }
        for (i, s) in &self.bar {
            if !self.side.shows(*i) || !(s.glass.visible() || s.glass.leaving()) {
                continue;
            }
            // In unified-bar mode, flat bar islands share the band's glass; expanded panels keep their own.
            let flat = matches!(s.what, What::Island(_)) && self.edge.turn((s.rect.w, s.rect.h)).1 <= views::bar::PILL_H;
            if whole && flat {
                continue;
            }
            push_glass(&s.glass);
        }
        if !whole {
            if let Some(s) = self.keys.as_ref().filter(|s| s.glass.visible() || s.glass.leaving()) {
                push_glass(&s.glass);
            }
        }
        if let Some((s, _)) = self.news.as_ref().filter(|(s, _)| !news_flat && (s.glass.visible() || s.glass.leaving())) {
            push_glass(&s.glass);
        }
        for s in [&self.pop, &self.sheet, &self.note, &self.menu, &self.submenu, &self.tip, &self.cargo].into_iter().flatten().filter(|s| !s.glass.holds()) {
            // There is none of it where the windows have the screen for themselves.
            if (s.glass.visible() || s.glass.leaving()) && !s.glass.is_bare() {
                push_glass(&s.glass);
            }
        }
        for s in self.leaving.iter().map(|l| &l.0).chain(self.short.iter().map(|s| &s.0)).filter(|s| !s.glass.holds()) {
            if (s.glass.visible() || s.glass.leaving()) && !s.glass.is_bare() {
                push_glass(&s.glass);
            }
        }
        let pointer = cursor.filter(|c| smooth_platform::util::monitor_at(c.0, c.1) == self.m.id).map(|c| ((c.0 - self.m.x) as f32, (c.1 - self.m.y) as f32));
        let params = LiquidParams { neck: start.and_then(|s| s.glass.melts(now)), ..LiquidParams::from_palette(&st.pal, self.scale, pointer) };
        if let Some(target) = &mut self.liquid {
            if !target.waits(expanding) {
                target.render(&self.liquid_shapes, &self.liquid_rest, params, moves, most);
            }
        }
    }

    /// Keep maximised windows off the bar.
    pub fn reserve(&mut self, st: &State, on: bool) {
        if !on {
            self.forget_strip();
            return;
        }
        let deep = (layout::strip(st) * self.scale).round() as i32;
        self.strip.get_or_insert_with(|| Strip::new(self.show, win::STRIP)).set(&self.m, self.edge, deep);
    }
    /// Reserve the strip again if Explorer dropped it from this screen's work area. As a new one, since the old one may still
    /// be on Explorer's list without counting.
    pub fn check_strip(&mut self, st: &State) {
        // With several screens Explorer takes seconds for all of them. A strip it has not come to yet is not lost.
        if self.strip.is_none() || !smooth_platform::taskbar::calm(Duration::from_secs(1)) {
            return;
        }
        let deep = (layout::strip(st) * self.scale).round() as i32;
        let Some(work) = smooth_platform::taskbar::work_area(self.m.id) else { return };
        if ask_again(&mut self.strip_tries, smooth_platform::taskbar::strip_uncovered(work, &self.m, self.edge, deep)) {
            self.strip = None;
            self.reserve(st, true);
        }
    }
    /// The part of the monitor the bar needs, down to the edge: `left, top, right, bottom`.
    pub fn area(&self, st: &State) -> (i32, i32, i32, i32) {
        let r = strip_rect(&self.m, self.edge, ((st.cfg.bar.distance + views::bar::PILL_H) * self.scale).round() as i32);
        (r.left, r.top, r.right, r.bottom)
    }
    pub fn forget_strip(&mut self) {
        self.strip = None;
        self.strip_tries = 0;
    }

    /// The bar is one piece now. What is full screen has nothing of the kind next to it.
    fn whole(&self, st: &State) -> bool {
        let wanted = match st.cfg.bar.backing {
            Backing::Off => false,
            Backing::Filled => self.filled,
            Backing::Always => !self.kept_off,
        };
        wanted && self.side == Side::Here
    }
    /// All that is kept free for the bar, in pixels: exactly as deep as `reserve` has it, or a line of the desktop would show.
    /// `over`: so much larger on all sides but the one towards the windows.
    fn band_place(&self, st: &State, over: f32) -> Rect {
        let (all, deep) = (self.whole_screen(), (layout::strip(st) * self.scale).round());
        self.edge.place(all, Seat { at: -over, len: self.edge.turn(all).0 + 2.0 * over, off: -over, deep: deep + over })
    }
    /// Is this point, in units of the interface, on the bar while that is one piece? There may be no island there.
    pub fn on_band(&self, st: &State, x: f32, y: f32) -> bool {
        self.whole(st) && self.band_place(st, 0.0).contains(x * self.scale, y * self.scale)
    }
    /// Does something in that place fit on that strip, so that it needs no glass of its own?
    fn flat(&self, r: Rect) -> bool {
        self.seat(r).far() <= self.depth
    }
    /// Live glass is blurred together with what lies around it, but only as far as there is glass in the same window. The
    /// islands would get brighter or darker whenever something opens above them, so a point of it lies there at all times.
    fn feel(&self, st: &State) -> Result<()> {
        let live = matches!(self.style.backdrop, Backdrop::Live) && self.side == Side::Here;
        if live {
            let (all, off) = (self.whole_screen(), (layout::strip(st) + REACH - 2.0) * self.scale);
            let r = self.edge.place(all, Seat { at: self.edge.turn(all).0 / 2.0, off, ..Default::default() });
            self.feeler.SetOffset(Vector3 { X: r.x.round(), Y: r.y.round(), Z: 0.0 })?;
            if let (Err(_), Ok(b)) = (self.feeler.Brush(), self.gfx.compositor.CreateHostBackdropBrush()) {
                self.feeler.SetBrush(&b)?;
            }
        }
        self.feeler.SetIsVisible(live)
    }
    /// One strip of glass with everything on it, or a piece for each island.
    fn unite(&mut self, st: &State, motion: Motion, held: Option<Island>) -> Result<()> {
        let (whole, time) = (self.whole(st), motion.popover());
        if whole && self.band.is_none() {
            let b = Glass::new(&self.gfx, (self.m.w as f32, self.m.h as f32))?;
            b.style(&self.style, &st.pal)?;
            b.flat()?;
            self.bars.Children()?.InsertAtBottom(&b.root)?;
            self.band = Some(b);
        }
        if let Some(b) = &self.band {
            // Past the edges of the screen, so that its rim only shows towards the windows.
            b.move_to(Shape { rect: self.band_place(st, 4.0), radius: 0.0 }, None)?;
            match (whole, b.visible()) {
                (true, false) => b.fade_in(time)?,
                (false, true) => b.fade_out(time)?,
                _ => {}
            }
        }
        // Islands that are leaving stay as they are.
        if self.side != Side::Gone {
            for (i, s) in &self.bar {
                // A panel, a message that reaches out of the strip and what hangs on the pointer have glass of their own.
                let flat = matches!(s.what, What::Island(_)) && self.edge.turn((s.rect.w, s.rect.h)).1 <= views::bar::PILL_H && held != Some(*i);
                s.glass.bare(whole && flat, time)?;
            }
            if let Some(s) = &self.keys {
                s.glass.bare(whole, time)?;
            }
        }
        Ok(())
    }

    /// Leave a thin line where the bar went, or take it away. The window stays with it.
    fn trace(&mut self, st: &State, motion: Motion) -> Result<()> {
        let (wanted, time) = (st.cfg.bar.line && !self.kept_off, motion.popover());
        if self.side == Side::Gone {
            if !wanted {
                self.hide_at = self.hide_at.or((!self.out).then(|| Instant::now() + time));
            } else if self.out {
                self.wake();
            } else {
                self.hide_at = None;
            }
        }
        if !wanted || self.side == Side::Here {
            return self.line.as_ref().map_or(Ok(()), |l| l.0.hide(time));
        }
        // The island that would turn amber is away, so the line does.
        let color = if st.alerts(self.m.id) { st.pal.warn } else { st.pal.accent.alpha(0.8) };
        if self.line.is_none() {
            let f = Frame::new(&self.gfx, (self.m.w as f32, self.m.h as f32), 0.0, color)?;
            self.bars.Children()?.InsertAtBottom(&f.visual)?;
            self.line = Some((f, color));
        }
        let Some((line, was)) = &mut self.line else { return Ok(()) };
        if std::mem::replace(was, color) != color {
            line.color(&self.gfx, color)?;
        }
        // Where the pill comes out.
        const SIZE: (f32, f32) = (120.0, 3.0);
        let place = Seat { at: layout::alone(st, self.ctx, SIZE.0), len: SIZE.0, off: SIZE.1, deep: SIZE.1 };
        line.go(px(self.edge.place((self.ctx.w, self.ctx.h), place), self.scale), SIZE.1 * self.scale / 2.0, None, time)
    }

    /// Bring everything on this screen in line with the state.
    pub fn refresh(&mut self, st: &State, motion: Motion, shown: &Shown, dirty: u32) -> Result<()> {
        let sh = self.gfx.shared.clone();
        let mine = |p: &Option<Panel>| p.clone().filter(|p| p.monitor == self.m.id);
        // All windows at a glance are on every screen, each with its own.
        let everywhere = shown.panel.clone().filter(|p| st.stays && p.what == What::Switcher).map(|p| Panel { monitor: self.m.id, ..p });
        let (panel, menu, submenu, tip) = (everywhere.or_else(|| mine(&shown.panel)), mine(&shown.menu), mine(&shown.submenu), mine(&shown.tip));
        let card = self.card(st).map(|c| Panel {
            what: What::Note,
            monitor: self.m.id,
            from: self.hand.unwrap_or_else(|| layout::corner(st, self.ctx, c, views::size(st, &sh, self.ctx, &What::Note), self.side != Side::Here)),
            owner: None,
        });
        let grown = panel.as_ref().and_then(|p| Some((self.owner(st, p)?, views::size(st, &sh, self.ctx, &p.what))));
        let edge = self.edge;
        let mut places = arrange(st, &sh, &mut self.ctx, panel.as_ref(), grown);
        // Adding a pin changes the width of the whole bar. Keep the switches under the pointer.
        if let Some(what @ What::Quick(Quick::Tray | Quick::Main)) = panel.as_ref().map(|p| &p.what) {
            if let Some(x) = self.surface(Slot::Bar(Island::Status)).filter(|s| s.what == *what).map(|s| s.rect.x) {
                layout::hold(st, self.ctx, &mut places, Island::Status, x);
            }
        }
        if self.alone {
            if let Some(p) = places.iter_mut().find(|p| p.0 == Island::Pill) {
                p.1 = edge.slide(p.1, layout::alone(st, self.ctx, edge.turn((p.1.w, p.1.h)).0));
            }
        }
        let held = shown.held.filter(|h| h.0 == self.m.id).map(|h| (h.1, h.2));
        if let Some((i, at)) = held {
            if let Some(p) = places.iter_mut().find(|p| p.0 == i) {
                let (len, all) = (edge.turn((p.1.w, p.1.h)).0, edge.turn((self.ctx.w, self.ctx.h)).0);
                p.1 = edge.slide(p.1, (at - len / 2.0).clamp(0.0, (all - len).max(0.0)));
            }
        }
        self.depth = layout::strip(st);
        if self.whole(st) {
            let (x, y) = edge.inward(-layout::sink(st));
            for (_, r) in places.iter_mut().filter(|p| edge.upright() || p.1.h <= views::bar::PILL_H) {
                *r = r.offset(x, y);
            }
        }
        // The point of a place that is closest to the edge.
        let grow = edge.anchor();
        let foot = |r: Rect| (r.x + r.w * grow.0, r.y + r.h * grow.1);
        // Beside an upright bar a panel comes out of its island and goes back into it.
        let (side, scale) = (self.side, self.scale);
        let source = |w: &What, bar: &[(Island, Surface)]| {
            let i = panel_owner(w).filter(|i| edge.upright() && !matches!(w, What::Start | What::Shot) && side.shows(*i))?;
            let r = bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)?;
            Some(Shape { rect: px(r, scale), radius: views::radius(st, &What::Island(i), (r.w, r.h)) * scale })
        };
        let source_was = panel.as_ref().and_then(|p| source(&p.what, &self.bar));
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: st.field.is_none() || st.stays || dirty & views::topic::EDIT == 0 };
        let size = (self.m.w as f32, self.m.h as f32);
        let first = self.bar.is_empty();
        let unseen = std::mem::take(&mut self.unseen);
        let hidden = std::mem::take(&mut self.hidden);

        // One island that cannot be painted must not take the others with it: each one stays known, or it could never be
        // taken away again. The first thing that went wrong is told at the end.
        let mut failed = Ok(());
        let mut note = |r: Result<()>| {
            if failed.is_ok() {
                failed = r;
            }
        };
        let mut shut = false;
        let mut shifted_bar = false;
        let mut old = std::mem::take(&mut self.bar);
        for (i, r) in &places {
            let what = panel.as_ref().map(|p| &p.what).filter(|_| grown.is_some_and(|(owner, _)| owner == *i)).cloned().unwrap_or(What::Island(*i));
            match old.iter().position(|b| b.0 == *i) {
                Some(k) => {
                    let (_, mut s) = old.remove(k);
                    shifted_bar |= *i != Island::Pill && (s.rect.x - r.x).abs() > 0.5;
                    let held = held.is_some_and(|h| h.0 == *i);
                    let opens = matches!(s.what, What::Island(_)) && !matches!(what, What::Island(_));
                    let closes = !matches!(s.what, What::Island(_)) && matches!(what, What::Island(_));
                    shut |= closes;
                    // Growing swings a little, going back does not.
                    let spring = match panel {
                        _ if held || unseen => None,
                        _ if closes => motion.retreat(),
                        None if r.w <= s.rect.w && r.h <= s.rect.h => motion.retreat(),
                        _ => motion.panel(),
                    };
                    let mut update = || -> Result<()> {
                        if opens && what == What::Start && !motion.reduced {
                            s.centre(r.cx(), scale, motion.feedback().filter(|_| !hidden))?;
                        }
                        // It is raised in any case: when painting is tried again, it counts as open already.
                        let painted = s.update(&cx, &what, *r, dirty, spring);
                        if opens || held {
                            s.glass.lift((0.0, 0.0), motion.feedback())?;
                            // Panels lie above the other islands.
                            if let Some((_, c)) = self.carriers.iter().find(|c| c.0 == *i) {
                                self.bars.Children()?.Remove(&c.visual)?;
                                self.bars.Children()?.InsertAtTop(&c.visual)?;
                            }
                        }
                        if *i == Island::Apps {
                            if what == What::Start {
                                self.magnify(None, motion);
                            }
                            s.page.turn(&cx, panel.as_ref().is_some_and(|p| p.what == What::Start))?;
                        }
                        painted
                    };
                    note(update());
                    self.bar.push((*i, s));
                }
                None => {
                    // Over the edge, as when it comes alone, once the others have begun to make room.
                    let slides = *i == Island::Pill && what == What::Island(*i);
                    let make = || -> Result<(Surface, Carrier)> {
                        let s = Surface::new(&cx, &self.style, size, &what, *r, grow)?;
                        let c = Carrier::new(&self.gfx, &s.glass)?;
                        self.bars.Children()?.InsertAtTop(&c.visual)?;
                        Ok((s, c))
                    };
                    let enter = |s: &Surface, c: &Carrier| -> Result<()> {
                        if first || slides || !self.side.shows(*i) {
                            c.stow()?;
                            s.glass.show()?;
                            if !first && self.side.shows(*i) {
                                c.enter(self.away(st, *r, 0.0, 0.5), motion.emerge(0.4), motion.content_out(), motion.content_out())?;
                            }
                            return Ok(());
                        }
                        let from = if *i == Island::Pill { (foot(*r).0 * self.scale, foot(*r).1 * self.scale) } else { px(*r, self.scale).center_point() };
                        s.glass.pop_in(from, motion.popover())
                    };
                    match make() {
                        Ok((s, c)) => {
                            note(enter(&s, &c));
                            self.carriers.push((*i, c));
                            self.bar.push((*i, s));
                        }
                        Err(e) => note(Err(e)),
                    }
                }
            }
        }
        if shut {
            self.freshen();
        }
        for (i, s) in old {
            note(s.glass.pop_out(motion.popover()));
            let c = self.carriers.iter().position(|c| c.0 == i).map(|k| self.carriers.remove(k).1);
            if let (Island::Pill, Some(c)) = (i, &c) {
                note(c.leave(self.away(st, s.rect, 0.0, 0.72), motion.sink(), Duration::ZERO, motion.popover(), None));
            }
            self.leaving.push((s, c));
        }

        self.unite(st, motion, held.map(|h| h.0))?;
        self.trace(st, motion)?;
        self.feel(st)?;
        if first {
            self.carry(st, motion, None, None, |i| self.side.shows(i).then_some(true));
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };

        // What floats: at most one popover, one sheet, one menu, one tooltip.
        let floating =
            |p: &Option<Panel>, sheet: bool| p.clone().filter(|p| grown.is_none() && in_the_middle(&p.what) == sheet).map(|p| Panel { from: layout::anchored(&p.what, p.from, &places), ..p });
        let apps = places.iter().find(|i| i.0 == Island::Apps && st.cfg.bar.magnify).map(|i| i.1);
        let at_bar = st.cfg.switcher.place == SwitcherAt::Bar && !st.stays && panel.as_ref().is_some_and(|p| p.what == What::Switcher);
        let rect_of = |p: &Panel| place_of(st, &sh, cx.ctx, p, apps);
        // Start itself stays in the bar or the popover. Its folder gets the sheet above it.
        let mut sheet = floating(&panel, true);
        let mut folder_icon = None;
        if let Some(p) = panel.as_ref().filter(|p| p.what == What::Start) {
            if let Some(f) = st.start_folder() {
                let from = grown.and_then(|(i, _)| self.island(i)).unwrap_or_else(|| rect_of(p));
                sheet = Some(Panel { what: What::StartFolder(f.id), monitor: p.monitor, from, owner: None });
            }
            // On close, the state no longer carries the id but the retiring sheet still does.
            let change = sheet.as_ref().map(|p| &p.what).xor(self.sheet.as_ref().map(|s| &s.what));
            if let Some(What::StartFolder(id)) = change {
                let parent = self.surface(grown.map_or(Slot::Pop, |(i, _)| Slot::Bar(i)));
                folder_icon = parent.and_then(|s| s.folder_icon(*id, self.scale));
            }
        }
        let popover = floating(&panel, false);
        let grows = if popover.as_ref().is_some_and(|p| centred(st, &p.what)) { (0.5, 0.5) } else { grow };
        let pill_r = places.iter().find(|(i, _)| *i == Island::Pill).map(|(_, r)| *r);
        let visible_places: Vec<(Island, Rect)> = places.iter().copied().filter(|(i, _)| self.side.shows(*i)).collect();
        // Those that are always there stay beside a menu.
        let beside = panel.is_none() && (menu.is_none() || st.cfg.pill.keys_always);
        let keys = (layout::media_keys_active(st, self.m.id) && self.side.shows(Island::Pill) && beside).then(|| layout::media_keys_rect(st, self.ctx, &visible_places)).flatten().map(|from| Panel {
            what: What::MediaKeys,
            monitor: self.m.id,
            from,
            owner: None,
        });
        // The next one does not take the place of the last, it comes in over it.
        if card.is_some() && self.hand.is_none() && self.note.as_ref().is_some_and(|s| s.stale(&cx)) {
            let s = self.note.take().unwrap();
            let time = motion.sinking();
            note(s.glass.pop_out(time).and_then(|_| fade_late(&s.glass.root, 0.0, time, Duration::ZERO)));
            self.leaving.push((s, None));
        }
        let whole = self.whole(st);
        // Out of somebody's hand it is back at once, under what was carried.
        let back = unseen && self.hand.is_none() && self.note.is_some();
        let now = |s: &Option<(Surface, Carrier)>| s.as_ref().map(|s| s.0.rect);
        // Above the bar they lie on each other, the notification lowest.
        let above = st.cfg.alerts.in_gap && st.cfg.alerts.above;
        let stacks = st.cfg.alerts.corner() == Corner::Bar;
        let mut there: Vec<_> = card.iter().map(|c| c.from).collect();
        let news = st.news(self.m.id).filter(|_| self.tells).map(|_| {
            let taken: Vec<_> = places.iter().copied().chain(keys.iter().map(|p| (Island::Pill, p.from))).collect();
            let r = layout::news(st, self.ctx, views::size(st, &sh, self.ctx, &What::News), &taken, now(&self.news), self.side != Side::Here);
            let r = if stacks { layout::past(self.ctx, r, &there) } else { r };
            let ((x, y), bare) = (edge.inward(-layout::sink(st)), whole && self.flat(r));
            (if bare { r.offset(x, y) } else { r }, bare)
        });
        there.extend(news.filter(|_| stacks).map(|n| n.0));
        let short = self.short(st).map(|_| (layout::short(st, self.ctx, views::size(st, &sh, self.ctx, &What::Short), &there, self.side != Side::Here), false));
        let held = st.pulled(self.m.id).is_some();
        // A short message lies above everything, also above what is open.
        for (at, what, want, parent) in [(&mut self.news, What::News, news, &self.bars), (&mut self.short, What::Short, short, &self.panels)] {
            // Over the edge it is next to, as the islands. Above the bar it comes from the side, as a card.
            let from = |r: Rect, scale: f32| {
                if above && what == What::News {
                    return Away { x: (beyond(cx.ctx, r).x - r.x) * cx.scale, y: 0.0, scale: 1.0 };
                }
                let edge = if what == What::News { edge } else { [Edge::Top, Edge::Bottom][(r.cy() > cx.ctx.h / 2.0) as usize] };
                let (x, y) = edge.inward(-(edge.seat((cx.ctx.w, cx.ctx.h), r).far() + 22.0) * cx.scale);
                Away { x, y, scale }
            };
            match (at.as_mut(), want) {
                (Some((s, _)), Some((r, bare))) => {
                    note(s.update(&cx, &what, r, dirty, motion.panel()));
                    note(s.glass.bare(bare, motion.popover()));
                }
                (None, Some((r, bare))) => {
                    let make = || -> Result<(Surface, Carrier)> {
                        let s = Surface::new(&cx, &self.style, size, &what, r, grow)?;
                        s.glass.bare(bare, Duration::ZERO)?;
                        let c = Carrier::new(&self.gfx, &s.glass)?;
                        parent.Children()?.InsertAtTop(&c.visual)?;
                        let slides = !back || what != What::News;
                        if slides {
                            c.stow()?;
                        }
                        s.glass.show()?;
                        if slides {
                            c.enter(from(r, 0.5), motion.emerge(0.4), Duration::ZERO, motion.content_out())?;
                        }
                        Ok((s, c))
                    };
                    match make() {
                        Ok(new) => *at = Some(new),
                        Err(e) => note(Err(e)),
                    }
                }
                (Some(_), None) => {
                    let (s, c) = at.take().unwrap();
                    if held && what == What::News {
                        // It is in somebody's hand now, on other glass.
                        note(parent.Children().and_then(|b| b.Remove(&c.visual)));
                    } else {
                        note(c.leave(from(s.rect, 0.72), motion.sink(), Duration::ZERO, motion.sinking(), None));
                        self.leaving.push((s, Some(c)));
                    }
                }
                (None, None) => {}
            }
        }
        match (self.keys.as_mut(), keys) {
            (Some(s), Some(p)) => {
                let r = rect_of(&p);
                note(s.update(&cx, &p.what, r, dirty, motion.follow()));
                note(s.glass.bare(whole, motion.popover()));
            }
            (None, Some(p)) => {
                let r = rect_of(&p);
                let near = 0.85;
                let pull = pill_r.map_or(0.0, |pill| ((self.seat(pill).middle() - self.seat(r).middle()) * 0.24).clamp(-150.0, 150.0) * self.scale);
                let after = if shifted_bar { motion.content_out() } else { Duration::ZERO };
                let make = || -> Result<(Surface, Carrier)> {
                    let s = Surface::new(&cx, &self.style, size, &p.what, r, grow)?;
                    s.glass.bare(whole, Duration::ZERO)?;
                    let c = Carrier::new(&self.gfx, &s.glass)?;
                    self.bars.Children()?.InsertAtTop(&c.visual)?;
                    c.stow()?;
                    s.glass.show()?;
                    c.enter(self.away(st, r, pull, 0.66 - 0.36 * near), motion.emerge(near), after, motion.content_out())?;
                    Ok((s, c))
                };
                match make() {
                    Ok((s, c)) => {
                        self.keys = Some(s);
                        self.keys_carrier = Some(c);
                    }
                    Err(e) => note(Err(e)),
                }
            }
            (Some(_), None) => {
                let s = self.keys.take().unwrap();
                let c = self.keys_carrier.take();
                let pull = pill_r.map_or(0.0, |pill| ((self.seat(pill).middle() - self.seat(s.rect).middle()) * 0.24).clamp(-150.0, 150.0) * self.scale);
                let run_up = motion.run_up(0.85).filter(|_| !self.alone && !self.kept_off);
                if let Some(c) = &c {
                    note(c.leave(self.away(st, s.rect, pull * 0.6, 0.72), motion.sink(), Duration::ZERO, motion.sinking(), run_up));
                }
                self.leaving.push((s, c));
            }
            (None, None) => {}
        }
        // Start comes out of the apps and goes back to them, or to the pill where there are none.
        let start = popover.as_ref().filter(|p| p.what == What::Start).map(rect_of).or(self.pop.as_ref().filter(|s| s.what == What::Start).map(|s| s.rect));
        let spout = start.filter(|_| !motion.reduced && st.cfg.search.start_at != StartAt::Middle).and_then(|r| self.spout(st, r));
        let slots = [
            (&mut self.pop, popover, grows),
            (&mut self.sheet, sheet, if at_bar { grow } else { (0.5, 0.5) }),
            // It opens to where one reads on.
            (&mut self.menu, menu, (st.rtl as u8 as f32, 0.0)),
            (&mut self.submenu, submenu, (st.rtl as u8 as f32, 0.0)),
            (&mut self.note, card, (0.5, 0.5)),
            (&mut self.tip, tip, grow),
        ];
        for (slot, want, anchor) in slots {
            match (slot.as_mut(), want) {
                (Some(s), Some(p)) => {
                    let r = rect_of(&p);
                    let jump = p.what == What::Switcher || matches!(p.what, What::Menu(_)) && s.what != p.what;
                    // From one app to the next the pointer is waiting for the pictures.
                    let quick = s.what == p.what || matches!((&s.what, &p.what), (What::Windows(_), What::Windows(_)));
                    note(s.update(&cx, &p.what, r, dirty, if jump { None } else { motion.follow().filter(|_| quick).or(motion.panel()) }));
                }
                (None, Some(p)) => {
                    let r = rect_of(&p);
                    if matches!(p.what, What::StartFolder(_)) {
                        let mut make = || -> Result<Surface> {
                            let s = match self.leaving.iter().position(|(s, _)| s.what == p.what) {
                                Some(i) => {
                                    let mut s = self.leaving.remove(i).0;
                                    self.panels.Children()?.Remove(&s.glass.root)?;
                                    s.update(&cx, &p.what, r, views::topic::ALL, motion.panel())?;
                                    s
                                }
                                None => Surface::new(&cx, &self.style, size, &p.what, r, anchor)?,
                            };
                            self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                            s.unfold(&cx, folder_icon)?;
                            Ok(s)
                        };
                        match make() {
                            Ok(s) => *slot = Some(s),
                            Err(e) => note(Err(e)),
                        }
                        continue;
                    }
                    if let Some(out) = spout.as_ref().filter(|_| p.what == What::Start) {
                        let mut make = || -> Result<Surface> {
                            let mut s = match self.leaving.iter().position(|(s, c)| s.what == p.what && c.is_none() && s.glass.leaving()) {
                                Some(i) => {
                                    let mut s = self.leaving.remove(i).0;
                                    s.glass.root.Parent()?.Children()?.Remove(&s.glass.root)?;
                                    s.update(&cx, &p.what, r, views::topic::ALL, motion.panel())?;
                                    s
                                }
                                None => Surface::new(&cx, &self.style, size, &p.what, r, anchor)?,
                            };
                            // From below the icons of the island.
                            self.bars.Parent()?.Children()?.InsertBelow(&s.glass.root, &self.bars)?;
                            s.drip(&cx, out, &self.panels)?;
                            Ok(s)
                        };
                        match make() {
                            Ok(s) => *slot = Some(s),
                            Err(e) => note(Err(e)),
                        }
                        continue;
                    }
                    let make = || -> Result<Surface> {
                        let s = Surface::new(&cx, &self.style, size, &p.what, r, anchor)?;
                        // A notification must not cover what somebody has opened.
                        let all = self.panels.Children()?;
                        if p.what == What::Note {
                            match self.leaving.iter().rev().find(|l| l.0.what == What::Note) {
                                Some((last, _)) => all.InsertAbove(&s.glass.root, &last.glass.root)?,
                                None => all.InsertAtBottom(&s.glass.root)?,
                            }
                        } else {
                            all.InsertAtTop(&s.glass.root)?
                        }
                        Ok(s)
                    };
                    let s = match make() {
                        Ok(s) => s,
                        Err(e) => {
                            note(Err(e));
                            continue;
                        }
                    };
                    if let Some(from) = source_was.filter(|_| panel.as_ref().is_some_and(|open| open.what == p.what)) {
                        note(s.unfold(&cx, Some(from)));
                        *slot = Some(s);
                        continue;
                    }
                    if p.what == What::Note {
                        // Out of the pill it is there already, and a card comes in from the side.
                        note(if self.hand.is_some() { s.glass.show() } else { s.slide_in(&cx, beyond(cx.ctx, r)) });
                        *slot = Some(s);
                        continue;
                    }
                    let at = match &p.what {
                        What::Menu(_) if p.from.w > 0.0 => (r.x.clamp(p.from.x, p.from.right()), p.from.cy()),
                        What::Menu(_) => (p.from.x, p.from.y),
                        _ if anchor == (0.5, 0.5) => (r.cx(), r.cy()),
                        What::Switcher => foot(r),
                        _ => edge.turn((edge.turn(p.from.center_point()).0, edge.turn(foot(r)).1)),
                    };
                    // Alt+Tab should feel instant.
                    let time = if p.what == What::Switcher { Duration::ZERO } else { motion.popover() };
                    if p.what == What::Switcher && st.stays {
                        // The names, while the pictures are on their way.
                        note(s.glass.bare(true, Duration::ZERO).and_then(|_| s.glass.fade_in(motion.content_in())));
                        *slot = Some(s);
                        continue;
                    }
                    note(s.glass.pop_in((at.0 * self.scale, at.1 * self.scale), time));
                    *slot = Some(s);
                }
                (Some(_), None) => {
                    let mut s = slot.take().unwrap();
                    note(match s.what {
                        What::StartFolder(_) => s.fold(motion, folder_icon),
                        What::Switcher => s.glass.fade_out(if self.stage.is_some() { motion.content_out() / 2 } else { Duration::ZERO }),
                        // Not before the pill below says the same again.
                        What::Note if unseen => {
                            let time = motion.content_in();
                            s.glass.fade_out(time * 2).and_then(|_| fade(&s.glass.root, None, 0.0, time, time))
                        }
                        What::Note if st.cfg.alerts.corner() == Corner::Off => s.slide_out(&cx, over(edge, cx.ctx, s.rect)),
                        What::Note => s.slide_out(&cx, beyond(cx.ctx, s.rect)),
                        What::Start if spout.is_some() => s.drain(&cx, spout.as_ref().unwrap()),
                        _ => match source(&s.what, &self.bar) {
                            Some(to) => s.fold(motion, Some(to)),
                            None => s.glass.pop_out(motion.popover().mul_f32(0.8)),
                        },
                    });
                    self.leaving.push((s, None));
                }
                (None, None) => {}
            }
        }
        note(self.haul(st, motion, shown.cargo.as_ref(), dirty));
        if self.cargo.is_none() {
            self.pictures(st, motion);
        }
        self.mask(st);
        failed
    }

    /// Take the settings along with the pointer, without a spring. Returns how far from the middle they are now.
    pub fn move_settings(&mut self, st: &State, motion: Motion, by: (f32, f32)) -> (f32, f32) {
        let Some(s) = self.sheet.as_mut().filter(|s| matches!(s.what, What::Settings(_))) else { return by };
        let (r, by) = layout::aside(self.ctx, (s.rect.w, s.rect.h), by);
        if r != s.rect {
            let what = s.what.clone();
            let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };
            let _ = s.update(&cx, &what, r, 0, None);
            self.mask(st);
        }
        by
    }

    /// Lift a row out of the list of notifications, so that it can move without the list being painted again.
    pub fn take_row(&mut self, st: &State, slot: Slot, row: &NoteRow, r: Rect) -> Result<()> {
        let layer = self.gfx.layer()?;
        layer.paint(r.w, r.h, self.scale, |p| views::note::row(&mut Ui::new(p, st, self.ctx), row, rect(0.0, 0.0, r.w, r.h)))?;
        glide(&layer.visual, (r.x * self.scale).round(), (r.y * self.scale).round(), None)?;
        if let Some(s) = self.surface(slot) {
            s.glass.content.Children()?.InsertAtTop(&layer.visual)?;
        }
        self.row = Some((layer, r));
        Ok(())
    }
    /// A notification is `by` from its place, under the hand of whoever pushes it. `clear`: how much of it is to be seen.
    pub fn push_note(&mut self, st: &State, motion: Motion, home: Rect, by: (f32, f32), clear: f32) -> Result<()> {
        let r = home.offset(by.0, by.1);
        if let Some((row, _)) = &self.row {
            put(&row.visual, h!("Offset.X"), (r.x * self.scale).round())?;
            return fade(&row.visual, None, clear, Duration::ZERO, Duration::ZERO);
        }
        self.hand = Some(r);
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };
        let Some(s) = &mut self.note else { return Ok(()) };
        s.throw(&cx, r, None, (0.0, 0.0))?;
        fade(&s.glass.root, None, clear, Duration::ZERO, Duration::ZERO)
    }
    /// It was let go and flies on, out of sight or back to a place. Returns how long that can be seen.
    pub fn throw_note(&mut self, st: &State, motion: Motion, to: Rect, speed: (f32, f32), away: bool) -> Result<Duration> {
        let (on, time) = (if away { motion.fling() } else { motion.follow() }, motion.sinking());
        let vanish = |v: &ContainerVisual| if away { fade_late(v, 0.0, time, Duration::ZERO) } else { fade(v, None, 1.0, motion.content_in(), Duration::ZERO) };
        if let Some((row, _)) = &self.row {
            go_at(&row.visual, h!("Offset.X"), None, (to.x * self.scale).round(), on, Duration::ZERO, Some(speed.0 * self.scale))?;
            vanish(&row.visual.cast()?)?;
            return Ok(time);
        }
        self.hand = Some(to);
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };
        let Some(s) = &mut self.note else { return Ok(Duration::ZERO) };
        s.throw(&cx, to, on, speed)?;
        vanish(&s.glass.root)?;
        Ok(if away { time } else { s.glass.left(Instant::now()) })
    }
    /// It has arrived. `gone`: out of sight. `pill`: back in there, which has to show it before the one on top of it fades.
    pub fn note_landed(&mut self, gone: bool, pill: bool) -> Result<()> {
        self.hand = None;
        self.unseen |= pill;
        if let Some((row, _)) = self.row.take() {
            return row.visual.Parent()?.Children()?.Remove(&row.visual);
        }
        match self.note.take_if(|_| gone) {
            Some(s) => self.panels.Children()?.Remove(&s.glass.root),
            None => Ok(()),
        }
    }
    /// Where the notification on show belongs while it is not on a card.
    pub fn message_place(&self, st: &State) -> Rect {
        if st.cfg.alerts.in_gap {
            let (mut ctx, sh) = (self.ctx, &self.gfx.shared);
            let places = layout::islands(st, sh, &mut ctx, None);
            return layout::news(st, ctx, views::bar::message_size(st, sh), &places, None, self.side != Side::Here);
        }
        let there = self.resting_island(st, Island::Pill).filter(|_| self.side == Side::Here);
        there.unwrap_or_else(|| {
            let (len, deep) = self.edge.turn(views::size(st, &self.gfx.shared, self.ctx, &What::Island(Island::Pill)));
            self.edge.place((self.ctx.w, self.ctx.h), Seat { at: layout::alone(st, self.ctx, len), len, off: st.cfg.bar.distance, deep })
        })
    }

    /// Whether what lies there is closer to the left side, over which it leaves.
    pub fn leaves_left(&self, slot: Slot) -> Option<bool> {
        self.surface(slot).map(|s| s.rect.cx() < self.ctx.w / 2.0)
    }
    /// The corner of this screen that a notification shows in now, if it has a card.
    pub fn card(&self, st: &State) -> Option<Corner> {
        st.card(self.m.id).filter(|_| !self.kept_off || st.cfg.alerts.over_full)
    }

    /// What this screen tells away from the bar now. Next to something full screen only the volume and the brightness are worth it.
    pub fn short(&self, st: &State) -> Option<Pill> {
        st.alone().filter(|p| !self.kept_off || matches!(p, Pill::Volume | Pill::Light))
    }

    /// The picture of a carried window, if any of it is on this screen.
    fn carried(&self, c: &Cargo) -> Option<Rect> {
        let (x, y) = self.point(c.at.0 - self.m.x, c.at.1 - self.m.y);
        let r = rect(x - c.grip.0, y - c.grip.1, c.size.0, c.size.1);
        (r.right() > 0.0 && r.x < self.ctx.w && r.bottom() > 0.0 && r.y < self.ctx.h).then_some(r)
    }
    pub fn concerns(&self, c: &Cargo) -> bool {
        c.to.is_some_and(|l| l.monitor == self.m.id) || self.carried(c).is_some()
    }
    /// The pointer moves with a window, or without one again. Screens next to each other each show
    /// their part of the picture.
    pub fn haul(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, dirty: u32) -> Result<()> {
        if cargo.is_none() && self.cargo.is_none() && self.target.is_none() {
            return Ok(());
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };
        let size = (self.m.w as f32, self.m.h as f32);
        let card = cargo.and_then(|c| Some((What::Carried(c.win), self.carried(c)?)));
        match (self.cargo.as_mut(), &card) {
            (Some(s), Some((what, r))) => s.update(&cx, what, *r, dirty, None)?,
            (None, Some((what, r))) => {
                // At once: it takes the place of what the pointer was on.
                let s = Surface::new(&cx, &self.style, size, what, *r, (0.0, 0.0))?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                let shown = s.glass.show();
                self.cargo = Some(s);
                shown?;
            }
            (Some(_), None) => {
                let s = self.cargo.take().unwrap();
                let gone = s.glass.pop_out(motion.popover());
                self.leaving.push((s, None));
                self.thumbs.clear();
                self.thumbs_for.clear();
                gone?;
            }
            (None, None) => {}
        }
        if self.cargo.is_some() {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.round = crate::views::shot_radius(st) * self.scale;
            self.thumbs.show(&list, self.round);
        }

        let k = self.scale;
        let to = cargo.and_then(|c| c.to).filter(|l| l.monitor == self.m.id).map(|l| l.seen.offset(-self.m.x as f32, -self.m.y as f32).inset(3.0 * k, 3.0 * k));
        match (to, &self.target) {
            (Some(to), t) => {
                if t.is_none() {
                    let accent = st.pal.accent;
                    let f = [Frame::new(&self.gfx, size, (2.0 * k).round(), accent)?, Frame::new(&self.gfx, size, 0.0, accent.alpha(0.12))?];
                    for f in &f {
                        self.panels.Children()?.InsertAtBottom(&f.visual)?;
                    }
                    self.target = Some(f);
                }
                for f in self.target.iter().flatten() {
                    // It opens out of the picture.
                    if let (None, Some((_, r))) = (f.at(), &card) {
                        f.go(px(*r, k), 15.0 * k, None, motion.popover())?;
                    }
                    f.go(to, 11.0 * k, motion.follow(), motion.popover())?;
                }
            }
            (None, Some(t)) => {
                for f in t {
                    f.hide(motion.popover())?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
    /// The open popover and what is between it and the edge, on the desktop.
    pub fn nest(&self) -> Option<Rect> {
        let s = self.seat(self.pop.as_ref()?.rect);
        let r = self.edge.place((self.ctx.w, self.ctx.h), Seat { off: 0.0, deep: s.far(), ..s });
        Some(px(r, self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    /// Drop the thumbnail composition device after a display or graphics reset and refresh any open preview.
    pub fn recover_thumbs(&mut self) {
        self.thumbs.recover();
        self.thumbs_for.clear();
        let list = self.wanted_pictures();
        if list.is_empty() {
            self.thumbs_at = None;
        } else {
            self.thumbs_for = list;
            self.thumbs_at = Some(Instant::now());
        }
    }
    /// After the screen was off: nothing may be left halfway.
    pub fn settle(&self) {
        for s in self
            .bar
            .iter()
            .map(|b| &b.1)
            .chain(self.news.iter().map(|n| &n.0))
            .chain([&self.pop, &self.sheet, &self.menu, &self.submenu, &self.note, &self.keys, &self.tip, &self.cargo].into_iter().flatten())
        {
            let _ = s.glass.settle();
        }
    }
    /// Rebuild thumbnails only when their composition device has been lost.
    pub fn check_thumbs(&mut self) {
        if !self.thumbs.healthy() {
            self.recover_thumbs();
        }
    }
    /// Live pictures of windows belong to the compositor, not to our glass, so they are placed by hand. They
    /// cannot travel with it: they go when it sets out, and come when it is there.
    fn pictures(&mut self, st: &State, motion: Motion) {
        self.round = crate::views::shot_radius(st) * self.scale;
        let list = self.wanted_pictures();
        if self.staged(st, motion, &list) {
            return;
        }
        if self.sheet.as_ref().is_some_and(|s| s.what == What::Switcher) || self.pop.as_ref().is_some_and(|s| s.what == What::Switcher) {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            if !self.thumbs.shows(&list) {
                self.thumbs.show(&list, 9.0 * self.scale);
            }
            return;
        }
        let now = Instant::now();
        let there = self.pop.as_ref().map_or(Duration::ZERO, |s| s.glass.left(now));
        // They come in together with a panel that opens. One that glides over from the next app has to be almost there.
        let delay = if self.sheet.is_some() { motion.content_out() / 2 } else { there / 2 };
        match plan_thumbs(&list, self.thumbs.shows(&list), self.thumbs_at, &self.thumbs_for, now, delay) {
            ThumbPlan::Clear => {
                self.thumbs.clear();
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Shown => {
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Keep => {}
            ThumbPlan::Wait(at) => {
                if !self.thumbs.any(&list) {
                    // The windows of another app, whose panel this was a moment ago.
                    self.thumbs.clear();
                }
                self.thumbs_for = list;
                self.thumbs_at = Some(at);
            }
        }
    }
    /// All windows at a glance have the screen for themselves. Their pictures set out from where the windows are, and those
    /// are not to be seen meanwhile: below is the desktop without them. In the end everything goes back. Says whether the
    /// pictures are taken care of.
    fn staged(&mut self, st: &State, motion: Motion, list: &[(isize, Rect)]) -> bool {
        let on = st.stays && self.sheet.as_ref().is_some_and(|s| s.what == What::Switcher);
        if !on && (self.stage.is_none() || !list.is_empty()) {
            self.strike();
            // They are over their windows, and go by themselves.
            return list.is_empty() && self.thumbs.leaving();
        }
        let opens = on && (self.stage.is_none() || self.stage_until.take().is_some());
        if on && self.stage.is_none() {
            self.stage = self.set_stage(st).ok();
        }
        let radius = 13.0 * self.scale;
        let was = self.thumbs.list().to_vec();
        if on && !opens {
            // One has gone, or some do not match what was typed: the others move up.
            if !self.thumbs.shows(list) {
                let mut left = was;
                let mut trips = vec![];
                for (source, to) in list {
                    let from = left.iter().position(|l| l.0 == *source).map(|i| left.remove(i).1);
                    trips.push(Trip { source: *source, from, to: Some(*to), round: (radius, radius) });
                }
                trips.extend(left.into_iter().map(|(source, from)| Trip { source, from: Some(from), to: None, round: (radius, radius) }));
                self.thumbs.fly(&trips, list, radius, motion.panel());
            }
            return true;
        }
        if !on && self.stage_until.is_some() {
            return true;
        }
        // From front to back, as they lie on the desktop.
        let depth = |h: isize| st.wins.iter().position(|w| w.hwnd == h).unwrap_or(usize::MAX);
        // The small desktops along the top are not windows, and only appear.
        let there = |h: isize| self.on_screen(h).filter(|_| depth(h) != usize::MAX);
        let round = |h: isize| smooth_platform::wins::corner(h) * self.scale;
        // What was put on the list last lies above.
        let mut trips: Vec<Trip> = match on {
            true => list.iter().rev().map(|(h, to)| Trip { source: *h, from: there(*h), to: Some(*to), round: (round(*h), radius) }).collect(),
            false => was.iter().rev().map(|(h, from)| Trip { source: *h, from: Some(*from), to: there(*h), round: (radius, round(*h)) }).collect(),
        };
        let front = smooth_platform::wins::foreground();
        trips.sort_by_key(|t| (t.source != front, depth(t.source)));
        let spring = if on { motion.panel() } else { motion.retreat() };
        if !on && spring.is_none() {
            // Nothing moves. So the windows have to be there before their pictures go.
            self.strike();
        }
        let flight = self.thumbs.fly(&trips, list, radius, spring);
        if let (Some(s), Some(p)) = (&mut self.stage, &self.pane) {
            // The sheet comes and goes on the spring of the pictures, and sets out like them. Any faster it would seem to jump.
            let (now, to) = (Instant::now(), on as u8 as f32);
            let (from, way) = (self.frost.value(now), to - self.frost.value(now));
            let speed = spring.map(|s| way * s.omega * Motion::KICK);
            match spring.zip(speed) {
                Some((s, v)) => self.frost.throw(now, to, s, v),
                None => self.frost.set(to),
            }
            let _ = p.show().and_then(|_| go_at(&p.root, h!("Opacity"), Some(from), to, spring, Duration::ZERO, speed));
            if on {
                // Only now: the pictures lie over the windows already.
                win::visible(s.win, true);
                s.enter();
            } else {
                self.stage_until = Some(Instant::now() + flight);
            }
        }
        true
    }
    fn set_stage(&mut self, st: &State) -> Result<Stage> {
        self.span(if self.edge.upright() { self.m.w } else { self.m.h });
        let m = &self.m;
        // The windows of the desktop begin where the leftmost and the uppermost screen do.
        let (x, y) = smooth_platform::util::desktop_corner();
        let part = rect((m.x - x) as f32, (m.y - y) as f32, m.w as f32, m.h as f32);
        let pane = Glass::new(&self.gfx, self.whole_screen())?;
        pane.style(&self.style, &st.pal)?;
        pane.flat()?;
        // Its edge is beyond that of the screen.
        let over = 40.0 * self.scale;
        pane.move_to(Shape { rect: rect(0.0, 0.0, part.w, part.h).inset(-over, -over), radius: 0.0 }, None)?;
        // Under the bar, which stays.
        self.bars.Parent()?.Children()?.InsertBelow(&pane.root, &self.bars)?;
        self.pane = Some(pane);
        let desktop = smooth_platform::wins::desktop();
        self.thumbs.keep_to(desktop.clone(), part);
        Ok(Stage::new(win::stage(self.show, m.x, m.y, m.w, m.h)?, &desktop, part))
    }
    /// The desktop is as it was. Pictures that lie over their windows stay a moment longer than what hides those, or for one
    /// frame there would be neither.
    fn strike(&mut self) {
        self.stage_until = None;
        self.frost.set(0.0);
        if let Some(p) = self.pane.take() {
            let _ = p.root.Parent().and_then(|v| v.Children()?.Remove(&p.root));
        }
        if let Some(s) = self.stage.take() {
            win::destroy(s.win);
        }
    }
    /// Let a covered window come out from under the others and over them, before it really gets in front of them: from then on
    /// only their pictures are to be seen for a while. `h` is to be brought forward right after this.
    /// When `reveal` is true (games / fullscreen windows), `h` stays untouched in place while the covering windows smoothly recede.
    pub fn shuffle(&mut self, st: &State, motion: Motion, h: isize, reveal: bool) {
        // Whoever goes on while it still moves is in a hurry: then it goes faster, but it is never left out.
        let pace = if self.shuffle.is_some() { HURRIED } else { 1.0 };
        self.end_shuffle();
        let Some((out, back)) = motion.shuffle().filter(|_| self.stage.is_none()) else { return };
        let springs = (Spring::new(out.omega * pace, out.zeta), Spring::new(back.omega * pace, back.zeta));
        let (m, k) = (self.m.clone(), self.scale);
        let layers = wins::layers((m.x, m.y, m.x + m.w, m.y + m.h));
        let at = |l: &wins::Layer| rect((l.place.0 - m.x) as f32, (l.place.1 - m.y) as f32, (l.place.2 - l.place.0) as f32, (l.place.3 - l.place.1) as f32);
        let Some(i) = layers.iter().position(|l| l.hwnd == h) else { return };
        // What is not on the list of windows, such as the picture of a call, is nobody who gives way.
        let gives = |l: &wins::Layer| l.topmost <= layers[i].topmost && st.wins.iter().any(|w| w.hwnd == l.hwnd);
        let above: Vec<Rect> = layers[..i].iter().filter(|l| gives(l)).map(at).collect();
        let screen = rect(0.0, 0.0, m.w as f32, m.h as f32);
        let Some(way) = shuffle::way(at(&layers[i]), &above, screen, self.came) else { return };
        let (by, comes) = match way {
            Way::Out(by) => (by, false),
            Way::In(by) => (by, true),
        };
        self.came = by;
        let role = |n: usize, l: &wins::Layer| match n.cmp(&i) {
            std::cmp::Ordering::Less if gives(l) => Role::Above,
            std::cmp::Ordering::Equal => Role::Chosen,
            _ => Role::Stays,
        };
        let cards: Vec<Card> = layers.iter().enumerate().map(|(n, l)| Card { source: l.hwnd, at: at(l), round: wins::corner(l.hwnd) * k, role: role(n, l) }).collect();
        let (x, y) = smooth_platform::util::desktop_corner();
        let part = screen.offset((m.x - x) as f32, (m.y - y) as f32);
        let Ok(win) = win::stage(self.show, m.x, m.y, m.w, m.h) else { return };
        let path = Path { by, comes, reveal, give: 22.0 * k, scale: k, springs };
        match Shuffle::new(win, (&wins::desktop(), part), &cards, path) {
            Some(s) => {
                win::visible(win, true);
                s.there();
                self.shuffle = Some(s);
            }
            None => win::destroy(win),
        }
    }
    fn end_shuffle(&mut self) {
        if let Some(s) = self.shuffle.take() {
            win::destroy(s.win);
        }
    }
    /// Which of these windows have a picture of one colour only. Chrome throws its away some time after it was minimised.
    pub fn blank(&self, windows: &[isize]) -> Vec<isize> {
        let plain = |r: &Rect| {
            // Without its round corners.
            let r = r.inset(16.0, 16.0).offset(self.m.x as f32, self.m.y as f32);
            let part = RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 };
            smooth_compose::liquid::snapshot(part).is_some_and(|px| px.as_chunks::<4>().0.iter().step_by(97).all(|p| p.iter().zip(&px[..3]).all(|(a, b)| a.abs_diff(*b) < 4)))
        };
        self.thumbs.list().iter().filter(|(h, r)| windows.contains(h) && plain(r)).map(|l| l.0).collect()
    }
    /// Where a window can be seen on this screen, in pixels of ours.
    fn on_screen(&self, h: isize) -> Option<Rect> {
        let (l, t, r, b) = smooth_platform::wins::place(h)?;
        let r = rect((l - self.m.x) as f32, (t - self.m.y) as f32, (r - l) as f32, (b - t) as f32);
        (r.right() > 0.0 && r.bottom() > 0.0 && r.x < self.m.w as f32 && r.y < self.m.h as f32).then_some(r)
    }
    fn wanted_pictures(&self) -> Vec<(isize, Rect)> {
        let k = self.scale;
        [&self.sheet, &self.pop, &self.cargo].into_iter().flatten().flat_map(|s| s.page.out.thumbs.iter().map(move |(h, r)| (*h, px(r.offset(s.rect.x, s.rect.y), k)))).collect()
    }

    /// How thick the part of a hidden bar is that waits for the pointer.
    fn strip(&self) -> i32 {
        (2.0 * self.scale).round().max(2.0) as i32
    }

    /// Take clicks exactly where there is glass.
    fn mask(&mut self, st: &State) {
        let k = self.scale;
        let mut v: Vec<_> = vec![];
        if self.covers {
            v.push((0, 0, self.m.w, self.m.h, 0));
        }
        if self.side != Side::Here && !self.kept_off {
            // A thread at the edge brings the bar back.
            let r = strip_rect(&Monitor { x: 0, y: 0, ..self.m.clone() }, self.edge, self.strip());
            v.push(match self.edge {
                Edge::Right => (r.left, r.top + self.spared, r.right, r.bottom, 0),
                _ => (r.left, r.top, r.right - self.spared, r.bottom, 0),
            });
        }
        if self.whole(st) {
            let r = self.band_place(st, 0.0);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        let resting: Vec<Rect> = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| self.to_the_edge(st, b.0, b.1.rect)).collect();
        for r in resting {
            let r = px(r, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        if let Some(s) = self.keys.as_ref().filter(|_| !self.edge.upright()) {
            let r = px(self.to_the_edge(st, Island::Pill, s.rect), k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        if let Some(r) = self.news.as_ref().and_then(|n| self.below_news(st, n.0.rect)) {
            let r = px(r, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        for s in self
            .bar
            .iter()
            .filter(|b| self.side.shows(b.0))
            .map(|b| &b.1)
            .chain(self.news.iter().map(|n| &n.0))
            // Over a game it is only to be seen.
            .chain(self.short.iter().filter(|_| !self.kept_off).map(|n| &n.0))
            .chain([&self.pop, &self.sheet, &self.note, &self.keys, &self.menu, &self.submenu].into_iter().flatten())
        {
            let r = px(s.rect, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, (views::radius(st, &s.what, (s.rect.w, s.rect.h)) * k) as i32));
        }
        if let Some(b) = self.keys_bridge() {
            let r = px(b, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        if v != self.region {
            let bounds = smooth_core::layout::input_bounds(&v, self.m.w, self.m.h);
            if bounds != self.input_bounds {
                win::place(self.input, self.m.x + bounds.0, self.m.y + bounds.1, bounds.2, bounds.3);
                self.input_bounds = bounds;
            }
            win::region(self.input, (bounds.0, bounds.1), &v);
            self.region = v;
        }
    }

    /// The part between the middle of an island and the edge of the screen. It belongs to the island
    /// too: the edge is easy to hit, and the pointer is there when it has called the bar. The first and the last one
    /// have all of their corner.
    fn to_the_edge(&self, st: &State, i: Island, r: Rect) -> Rect {
        let (screen, margin) = ((self.ctx.w, self.ctx.h), st.cfg.bar.distance + 1.0);
        let (s, whole) = (self.seat(r), self.edge.turn(screen).0);
        let (mut from, mut to, mut deep) = (s.at, s.end(), s.off + s.deep / 2.0);
        if i == Island::Pill && self.edge.upright() {
            // All of its place in the column, or the pill would lie down and get up again under a pointer that is still.
            let half = views::bar::pill_slot(st, &self.gfx.shared) / 2.0;
            (from, to, deep) = (from.min(s.middle() - half), to.max(s.middle() + half), s.off.min(st.cfg.bar.distance) + views::bar::PILL_H);
        }
        if from < margin {
            from = 0.0;
        }
        if to > whole - margin {
            to = whole;
        }
        self.edge.place(screen, Seat { at: from, len: to - from, off: 0.0, deep })
    }

    /// The same for what is new, if it is on the bar and not above it.
    fn below_news(&self, st: &State, r: Rect) -> Option<Rect> {
        (self.seat(r).off < self.depth).then(|| self.to_the_edge(st, Island::Status, r))
    }

    /// The narrow gap between the music pill and its floating controls pill so moving across never drops hover.
    pub fn keys_bridge(&self) -> Option<Rect> {
        let pill = self.surface(Slot::Bar(Island::Pill)).filter(|s| self.side.shows(Island::Pill) && s.what == What::Island(Island::Pill))?.rect;
        let keys = self.keys.as_ref()?.rect;
        let (l, r) = if keys.x >= pill.right() { (pill.right(), keys.x) } else { (keys.right(), pill.x) };
        (r > l).then(|| rect(l, pill.y.min(keys.y), r - l, pill.bottom().max(keys.bottom()) - pill.y.min(keys.y)))
    }

    /// The places whose list changed under its chrome since anyone asked.
    pub fn swapped(&mut self) -> Vec<Slot> {
        let mut out = vec![];
        for (i, s) in &mut self.bar {
            if std::mem::take(&mut s.swapped) {
                out.push(Slot::Bar(*i));
            }
        }
        for (slot, s) in
            [(Slot::Pop, &mut self.pop), (Slot::Sheet, &mut self.sheet), (Slot::Menu, &mut self.menu), (Slot::SubMenu, &mut self.submenu), (Slot::Note, &mut self.note), (Slot::Keys, &mut self.keys)]
        {
            if let Some(s) = s {
                if std::mem::take(&mut s.swapped) {
                    out.push(slot);
                }
            }
        }
        for s in [&mut self.tip, &mut self.cargo].into_iter().flatten().chain(self.news.iter_mut().chain(&mut self.short).map(|n| &mut n.0)) {
            s.swapped = false;
        }
        out
    }
    pub fn surface(&self, s: Slot) -> Option<&Surface> {
        match s {
            Slot::SubMenu => self.submenu.as_ref(),
            Slot::Menu => self.menu.as_ref(),
            Slot::Note => self.note.as_ref(),
            Slot::News => self.news.as_ref().map(|n| &n.0),
            Slot::Short => self.short.as_ref().map(|n| &n.0),
            Slot::Keys => self.keys.as_ref(),
            Slot::Sheet => self.sheet.as_ref(),
            Slot::Pop => self.pop.as_ref(),
            Slot::Bar(i) => self.bar.iter().find(|b| b.0 == i).map(|b| &b.1),
        }
    }
    /// Do something to a surface that may paint.
    pub fn with<R>(&mut self, st: &State, motion: Motion, s: Slot, f: impl FnOnce(&Cx, &mut Surface) -> R) -> Option<R> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };
        let surface = match s {
            Slot::SubMenu => self.submenu.as_mut(),
            Slot::Menu => self.menu.as_mut(),
            Slot::Note => self.note.as_mut(),
            Slot::News => self.news.as_mut().map(|n| &mut n.0),
            Slot::Short => self.short.as_mut().map(|n| &mut n.0),
            Slot::Keys => self.keys.as_mut(),
            Slot::Sheet => self.sheet.as_mut(),
            Slot::Pop => self.pop.as_mut(),
            Slot::Bar(i) => self.bar.iter_mut().find(|b| b.0 == i).map(|b| &mut b.1),
        }?;
        Some(f(&cx, surface))
    }
    /// Where a tray icon goes that is let go at this point. `pinned`: it was taken from the bar.
    pub fn tray_drop(&self, st: &State, (x, y): (f32, f32), key: &str, pinned: bool) -> TrayDrop {
        // Open panels are not the bar, even where they lie on it.
        let panels = [&self.submenu, &self.menu, &self.sheet, &self.pop].into_iter().flatten().chain(self.bar.iter().map(|b| &b.1).filter(|s| !matches!(s.what, What::Island(_))));
        if let Some(s) = panels.into_iter().find(|s| s.rect.contains(x, y)) {
            let far = |r: Rect| (r.cx() + s.rect.x - x).hypot(r.cy() + s.rect.y - y);
            let icons = s.page.out.spots.iter().filter_map(|p| Some((p.drag.clone()?, far(p.r))));
            return icons.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(TrayDrop::Keep, |i| TrayDrop::Among(i.0));
        }
        let islands = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| b.1.rect);
        let Some(all) = islands.reduce(|a, r| rect(a.x.min(r.x), a.y.min(r.y), a.right().max(r.right()) - a.x.min(r.x), a.bottom().max(r.bottom()) - a.y.min(r.y))) else { return TrayDrop::Keep };
        // All of the bar takes it, and the place is the one closest to the pointer.
        if !all.inset(-12.0, -12.0).contains(x, y) {
            return if pinned { TrayDrop::Out } else { TrayDrop::Keep };
        }
        // The gap for the one on the pointer does not count.
        let along = |p: (f32, f32)| self.edge.turn(p).0 * if layout::mirrored(st) { -1.0 } else { 1.0 };
        let tray = self.surface(Slot::Bar(Island::Tray)).into_iter();
        let pins = tray.flat_map(|t| t.page.out.spots.iter().filter_map(|p| Some((p.drag.as_ref()?, along(p.r.offset(t.rect.x, t.rect.y).center_point())))));
        TrayDrop::onto(pins.filter(|p| p.0 != key), along((x, y)))
    }
    /// What is at a point, from the top layer down.
    pub fn hit(&self, st: &State, x: f32, y: f32) -> Option<(Slot, Option<Place>)> {
        let mut slots = vec![Slot::Short, Slot::SubMenu, Slot::Menu, Slot::Sheet, Slot::Pop, Slot::Keys, Slot::Note, Slot::News];
        // An open panel covers its neighbours.
        let (open, rest): (Vec<_>, Vec<_>) = self.bar.iter().filter(|b| self.side.shows(b.0)).partition(|b| !matches!(b.1.what, What::Island(_)));
        slots.extend(open.into_iter().chain(rest).map(|b| Slot::Bar(b.0)));
        slots.into_iter().find_map(|s| {
            let f = self.surface(s)?;
            // Between the windows there is the desktop, and the bar.
            if s == Slot::Sheet && st.stays && f.what == What::Switcher {
                return Some((s, Some(f.page.hit(x - f.rect.x, y - f.rect.y)?)));
            }
            let below = || {
                let to_edge = match f.what {
                    What::Island(i) => self.to_the_edge(st, i, f.rect),
                    What::MediaKeys if !self.edge.upright() => self.to_the_edge(st, Island::Pill, f.rect),
                    What::News => self.below_news(st, f.rect)?,
                    _ => return None,
                };
                if !to_edge.contains(x, y) {
                    return None;
                }
                // Out in the corner it is the button next to it that is meant.
                let ((at, _), (len, deep)) = (self.edge.turn((x - f.rect.x, y - f.rect.y)), self.edge.turn((f.rect.w, f.rect.h)));
                let inside = if self.edge.upright() { deep.min(views::bar::PILL_H) } else { deep } / 2.0;
                let at = if (0.0..len).contains(&at) { at } else { at.clamp(inside, (len - inside).max(inside)) };
                let r = self.edge.place((f.rect.w, f.rect.h), Seat { at, off: inside, ..Default::default() });
                Some((r.x, r.y))
            };
            let (lx, ly) = f.local(x, y).or_else(below)?;
            Some((s, f.page.hit(lx, ly)))
        })
    }
    pub fn spot(&self, s: Slot, p: Place) -> Option<(&Spot, Rect)> {
        let f = self.surface(s)?;
        Some((f.page.spot(p)?, f.page.place(p)?.offset(f.rect.x, f.rect.y)))
    }
    /// Whether a list can be dragged by its edge there, and how far down the mark that is.
    pub fn edge(&self, s: Slot, x: f32, y: f32) -> Option<f32> {
        let f = self.surface(s)?;
        f.page.edge(x - f.rect.x, y - f.rect.y)
    }
    pub fn island(&self, i: Island) -> Option<Rect> {
        self.bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)
    }
    /// Where an island goes once no panel is open on the bar.
    pub fn resting_island(&self, st: &State, i: Island) -> Option<Rect> {
        let mut ctx = self.ctx;
        layout::islands(st, &self.gfx.shared, &mut ctx, None).into_iter().find(|(k, _)| *k == i).map(|(_, r)| r)
    }

    /// Which island of this screen a panel grows out of. Where that is left out, the panel floats.
    fn owner(&self, st: &State, p: &Panel) -> Option<Island> {
        panel_grows_from(st, p).filter(|o| st.islands_on(self.m.id).any(|i| i == *o))
    }
    /// Where a panel at `r` comes out of the bar, and is held until it has gone most of its way.
    fn spout(&self, st: &State, r: Rect) -> Option<Spout> {
        let i = [Island::Apps, Island::Pill].into_iter().find(|i| self.side.shows(*i) && self.island(*i).is_some())?;
        let (edge, island) = (self.edge, self.island(i)?);
        let low = if self.whole(st) { self.band_place(st, 0.0) } else { px(island, self.scale) };
        let drop = px(layout::drop_in(edge, island, r), self.scale);
        let ((_, near), (_, far)) = (edge.turn((low.x, low.y)), edge.turn((low.right(), low.bottom())));
        let all = px(r, self.scale);
        let ((_, top), (_, end)) = (edge.turn((all.x, all.y)), edge.turn((all.right(), all.bottom())));
        let inward = edge.inward(1.0);
        let (foot, gap) = if inward.0 + inward.1 > 0.0 { (far, top - far) } else { (near, near - end) };
        let mouth = Mouth { foot, inward, most: (gap * 0.85).max(1.0) };
        Some(Spout { drop: Shape { rect: drop, radius: drop.w.max(2.0 * views::radius(st, &What::Start, (r.w, r.h)) * self.scale) }, mouth })
    }
    /// The middle of the edge the bar is at.
    pub fn middle(&self, st: &State) -> Rect {
        let all = (self.ctx.w, self.ctx.h);
        self.edge.place(all, Seat { at: self.edge.turn(all).0 / 2.0, off: st.cfg.bar.distance, ..Default::default() })
    }
    /// Where on the desktop Start would be, and the bar below it.
    pub fn start_area(&self, st: &State) -> (i32, i32, i32, i32) {
        let (edge, all) = (self.edge, (self.ctx.w, self.ctx.h));
        let r = layout::popover(st, self.ctx, self.middle(st), views::size(st, &self.gfx.shared, self.ctx, &What::Start));
        let s = edge.seat(all, r);
        let r = self.on_desktop((0.0, 0.0), edge.place(all, Seat { off: 0.0, deep: s.far(), ..s })).2;
        (r.left, r.top, r.right, r.bottom)
    }
    /// The pill, or its place at the edge while it is not on the bar.
    pub fn anchor(&self, st: &State) -> Rect {
        let nothing = Seat { at: layout::alone(st, self.ctx, 0.0), off: st.cfg.bar.distance, ..Default::default() };
        self.island(Island::Pill).unwrap_or_else(|| self.edge.place((self.ctx.w, self.ctx.h), nothing))
    }

    /// The pointer is over the apps, there on the screen in units of the interface, or no longer.
    pub fn magnify(&self, at: Option<(f32, f32)>, motion: Motion) {
        if let Some(at) = at {
            self.lens_to(at);
        }
        self.near.set(at.is_some());
        self.bend(motion);
    }
    /// Icons that fly to the bar land on those at rest, so none of these grows before.
    fn bend(&self, motion: Motion) {
        let fly = self.surface(Slot::Bar(Island::Apps)).is_some_and(|s| s.page.landing().is_some());
        let _ = self.lens.strength((self.near.get() && !fly) as u8 as f32, motion.popover());
    }
    /// What flew to one of the pages becomes part of it when it is there.
    pub fn land_icons(&mut self, st: &State, motion: Motion, now: Instant) {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };
        let landed = self.bar.iter_mut().fold(false, |any, (_, s)| s.land(&cx, now).unwrap_or(false) | any);
        let _ = self.pop.as_mut().map(|s| s.land(&cx, now));
        if landed {
            self.bend(motion);
        }
    }
    pub fn lens_to(&self, (x, y): (f32, f32)) {
        let r = self.island(Island::Apps).unwrap_or_default();
        let _ = self.lens.follow(self.edge.turn((x - r.x, y - r.y)).0 * self.scale);
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        for (_, s) in &self.bar {
            s.page.levels(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.bar.iter().any(|b| self.side.shows(b.0) && b.1.page.has_wave())
    }

    /// Where an island goes to be over the edge of the screen, `pull` pixels to the side. A pill that lies on an upright bar
    /// is deeper than all others.
    fn away(&self, st: &State, r: Rect, pull: f32, scale: f32) -> Away {
        let far = if self.edge.upright() { r.w.max(views::bar::PILL_H) + 22.0 } else { 68.0 } + st.cfg.bar.distance;
        let ((x, y), (dx, dy)) = (self.edge.inward(-far * self.scale), self.edge.turn((pull, 0.0)));
        Away { x: x + dx, y: y + dy, scale }
    }
    /// Send islands over the edge (`false`) or bring them back (`true`), in a wave that starts at
    /// `from`, a place along the bar, or ends there. What is open, or is to `open`, has nothing to do with the pointer and
    /// comes and goes straight. Returns how long the last one is on its way.
    fn carry(&self, st: &State, motion: Motion, from: Option<f32>, open: Option<Island>, which: impl Fn(Island) -> Option<bool>) -> Duration {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens, soft: true };
        let x = from.unwrap_or(self.edge.turn((self.ctx.w, self.ctx.h)).0 / 2.0);
        // The pill alone comes out from below itself.
        let far = |s: Seat| if self.alone { 0.0 } else { (s.at - x).max(x - s.end()).max(0.0) };
        let list: Vec<_> = self.bar.iter().filter_map(|(i, s)| Some((*i, s, &self.carriers.iter().find(|c| c.0 == *i)?.1, which(*i)?))).collect();
        let (first, last) = list.iter().map(|l| far(self.seat(l.1.rect))).fold((f32::MAX, 0.0f32), |a, f| (a.0.min(f), a.1.max(f)));
        let mut longest = Duration::ZERO;
        for (i, s, c, on) in list {
            let place = self.seat(s.rect);
            let f = far(place);
            // Gathered under the pointer, from where they spread out.
            let straight = open == Some(i) || !matches!(s.what, What::Island(_));
            let pull = if self.alone || straight { 0.0 } else { ((x - place.middle()) * 0.24).clamp(-150.0, 150.0) * self.scale };
            let near = if straight { 0.0 } else { (1.0 - f / 600.0).max(0.0) };
            let _ = if on {
                let after = if straight { Duration::ZERO } else { motion.wave(f - first) };
                if i == Island::Apps {
                    let _ = s.page.emerge(&cx, x - place.at, after);
                }
                // What grows from less swings further, so the place of the pointer stands out.
                c.enter(self.away(st, s.rect, pull, 0.66 - 0.36 * near), motion.emerge(near), after, motion.content_out())
            } else {
                // The furthest go first, the last one is where the pointer was.
                let after = motion.wave((last - f) * 0.4);
                longest = longest.max(after);
                // Not beside something full screen, which is to have the edge at once.
                let run_up = motion.run_up(near).filter(|_| !self.alone && !self.kept_off);
                c.leave(self.away(st, s.rect, pull * 0.6, 0.72), motion.sink(), after, motion.sinking(), run_up)
            };
        }
        longest + motion.sinking()
    }

    /// Step aside, or come back. `from`: where along the bar the pointer is, if it is on this screen. `open`: what is open here.
    pub fn step_aside(&mut self, st: &State, motion: Motion, side: Side, from: Option<f32>, open: Option<&Panel>) {
        let was = std::mem::replace(&mut self.side, side);
        if was == side {
            return;
        }
        if side.shows(Island::Pill) {
            let alone = side == Side::Pill;
            self.unseen |= !was.shows(Island::Pill) && self.alone != alone;
            self.alone = alone;
        }
        let open = open.and_then(|p| self.owner(st, p));
        let away = |i: Island| self.carriers.iter().any(|c| c.0 == i && c.1.until().is_some_and(|t| Instant::now() >= t));
        self.hidden = open.is_some_and(away);
        let time = self.carry(st, motion, from, open, |i| Some(side.shows(i)).filter(|on| *on != was.shows(i)));
        if side == Side::Gone {
            // Gone from the screen altogether, so the system can hand it to the video or the game.
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(60));
            if !self.kept_off {
                self.lift_up(self.input);
            }
        } else if was == Side::Gone {
            self.wake();
            // The first picture takes 10 to 40 ms, and so does painting what comes now.
            self.look_behind(true);
        }
        self.mask(st);
    }
    fn wake(&mut self) {
        self.hide_at = None;
        self.out = false;
        win::visible(self.show, true);
        self.lift_up(self.show);
        self.lift_up(self.input);
    }
    /// Leave the edge to what is full screen: neither the pointer nor clicks end up with us there.
    /// Returns whether that is news.
    pub fn keep_off(&mut self, st: &State, on: bool) -> bool {
        let news = std::mem::replace(&mut self.kept_off, on) != on;
        if news {
            self.mask(st);
        }
        news
    }
    /// Take the clicks of the whole screen, or only those on what is there. At once, and not with the next picture: what
    /// lies below must never be out of reach for longer than there is something to close.
    pub fn cover(&mut self, st: &State, on: bool) {
        if std::mem::replace(&mut self.covers, on) != on {
            if on {
                self.lift_up(self.input);
            }
            self.mask(st);
        }
    }
    /// The part of the strip that lies over the buttons of a window in the upper right corner.
    pub fn corner(&self) -> (i32, i32, i32, i32) {
        let (m, right) = (&self.m, self.m.x + self.m.w);
        match self.edge {
            Edge::Right => (right - self.strip(), m.y, right, m.y + buttons(self.edge, m.scale, m.h)),
            _ => (right - buttons(self.edge, m.scale, m.w), m.y, right, m.y + self.strip()),
        }
    }
    /// Leave that corner to the window there, so its buttons can be pointed at and clicked.
    pub fn spare(&mut self, st: &State, on: bool) {
        let w = if on { buttons(self.edge, self.m.scale, self.m.w.min(self.m.h)) } else { 0 };
        if std::mem::replace(&mut self.spared, w) != w {
            self.mask(st);
        }
    }
    /// Is this point of the desktop in a corner that was left? A bar that is out has all of its edge.
    pub fn spares(&self, (x, y): (i32, i32)) -> bool {
        self.side != Side::Here && if self.edge == Edge::Right { y < self.m.y + self.spared } else { x >= self.m.x + self.m.w - self.spared }
    }
    /// The pointer touches the edge where the bar is hidden: answer at once. `at`: where along the edge.
    pub fn touched(&mut self, st: &State, motion: Motion, at: f32) {
        let time = motion.glow();
        let Some(col) = self.glow(st, at / self.edge.turn((self.ctx.w, self.ctx.h)).0).filter(|_| !time.is_zero()) else { return };
        // With a line there the window is up anyway, and stays.
        if self.side == Side::Gone && (self.out || self.hide_at.is_some()) {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let r = self.edge.place(self.whole_screen(), Seat { at: at * self.scale, ..Default::default() });
        let _ = self.touch.at(r.x, r.y, col, time);
    }
    /// An island rises to meet the pointer.
    pub fn lift(&self, i: Island, up: bool, motion: Motion) {
        let Some(s) = self.surface(Slot::Bar(i)).filter(|s| i != Island::Apps && (!up || matches!(s.what, What::Island(_)))) else { return };
        let by = if up && !motion.reduced { (3.0 * self.scale).round() } else { 0.0 };
        let _ = s.glass.lift(self.edge.inward(by), motion.follow());
    }
    /// Would something of this size show here, with the pointer there on the desktop?
    pub fn touches(&self, (w, h): (f32, f32), at: (i32, i32)) -> bool {
        // As it leans, it takes a little more.
        let (x, y, r) = (at.0 - self.m.x, at.1 - self.m.y, (w.max(h) * self.scale) as i32 + 40);
        x > -r && x < self.m.w + r && y > -r && y < self.m.h + r
    }
    /// Something of the stash hangs on the pointer. Screens next to each other show their part of it.
    pub fn hold(&mut self, motion: Motion, b: &Bitmap, size: (f32, f32), at: (i32, i32), lean: f32) -> Result<()> {
        let k = self.scale;
        if self.held.is_none() {
            if !self.touches(size, at) {
                return Ok(());
            }
            let (w, h) = ((size.0 * k).round(), (size.1 * k).round());
            // By its lower part, so that the place it goes to can be seen.
            let v = Held::new(&self.gfx, b, (w, h), (w / 2.0, h * 0.86), k, motion.follow())?;
            self.panels.Children()?.InsertAtTop(&v.root)?;
            self.held = Some(v);
            // Over windows that stay on top as well.
            self.raise();
        }
        let v = self.held.as_ref().unwrap();
        v.at((at.0 - self.m.x) as f32, (at.1 - self.m.y) as f32)?;
        v.lean(lean, motion.swing())
    }
    /// The button is up. What was held goes into the program below, or is gone at once.
    pub fn let_go(&mut self, motion: Motion, gently: bool) {
        let Some(v) = self.held.take() else { return };
        let time = if gently { motion.popover() } else { Duration::ZERO };
        if !time.is_zero() {
            let _ = v.leave(motion.retreat(), time);
        }
        self.fading_drags.push((v.root, Instant::now() + time));
    }
    pub fn end_flight(&mut self) -> bool {
        let Some(v) = self.shot_flight.take() else { return false };
        let _ = self.panels.Children().and_then(|c| c.Remove(&v));
        true
    }
    /// The picture of a screenshot flies from the pointer to where that is told. Says when it is there; `None`
    /// if it cannot go.
    pub fn fly(&mut self, st: &State, motion: Motion, f: &Flight) -> Option<Duration> {
        let (slot, id) = (teller(st), self.m.id);
        // On an upright bar it is not on the pill while that says little.
        let there = if slot == Slot::News { st.news(id) == Some(Pill::Shot) } else { st.pill(id) == Pill::Shot && (!self.edge.upright() || st.pill_lies(id)) };
        if !there {
            return None;
        }
        let (b, at) = (&f.picture, f.at);
        let time = motion.flight();
        let k = self.scale;
        let pill = self.surface(slot).filter(|s| !time.is_zero() && (slot == Slot::News || self.side.shows(Island::Pill) && matches!(s.what, What::Island(_))))?.rect;
        let place = views::bar::shot_place(st)?;
        let to = px(if st.rtl { place.mirror(pill.w) } else { place }.offset(pill.x, pill.y), k);
        // As large as the pointer can hold, and all of it on the screen.
        let w = (f.width * k).min(self.m.w as f32 / 3.0);
        let h = w * to.h / to.w;
        let on = |at: i32, size: f32, all: i32| (at as f32 - size / 2.0).clamp(12.0 * k, (all as f32 - size - 12.0 * k).max(12.0 * k));
        let from = rect(on(at.0 - self.m.x, w, self.m.w), on(at.1 - self.m.y, h, self.m.h), w, h);
        let v = smooth_compose::play::fly(&self.gfx, b, k, from, to, views::bar::SHOT_ROUND * k, f.fresh, time).ok()?;
        self.panels.Children().and_then(|c| c.InsertAtTop(&v)).ok()?;
        self.shot_flight = Some(v);
        Some(time)
    }
    /// Something has landed in an island: it gives way for a moment.
    pub fn land(&self, slot: Slot, motion: Motion) {
        if let Some(s) = self.surface(slot).filter(|_| !motion.reduced && !matches!(slot, Slot::Bar(i) if !self.side.shows(i))) {
            let _ = s.glass.press(true, None).and_then(|_| s.glass.press(false, motion.bounce()));
        }
    }
    /// For games: not even the thread at the edge stays.
    pub fn vanish(&self, gone: bool) {
        win::visible(self.input, !gone);
    }

    fn span(&mut self, deep: i32) {
        if deep != self.reach {
            self.reach = deep;
            let r = strip_rect(&self.m, self.edge, deep);
            win::place(self.show, r.left, r.top, r.right - r.left, r.bottom - r.top);
        }
    }
    /// Cover no more of the screen than what is drawn needs. Whoever lets you pick a window, like the Snipping Tool,
    /// takes the topmost one under the pointer, and would find nothing but ours. Returns when to look again.
    fn fit(&mut self, now: Instant) -> Option<Instant> {
        let open = [&self.pop, &self.sheet, &self.menu, &self.submenu, &self.note, &self.tip, &self.cargo].into_iter().any(|s| s.is_some())
            || self.short.is_some()
            || self.bar.iter().any(|b| !matches!(b.1.what, What::Island(_)))
            || !self.leaving.is_empty()
            || self.stage.is_some()
            || self.thumbs.leaving()
            || !self.fading_drags.is_empty()
            || self.shot_flight.is_some()
            || self.held.is_some()
            || self.target.iter().flatten().any(|f| f.at().is_some());
        let furthest = self.bar.iter().map(|b| &b.1).chain(&self.keys).chain(self.news.iter().map(|n| &n.0)).map(|s| self.seat(s.rect).far()).fold(self.depth, f32::max);
        let rest = (!open).then(|| ((furthest + REACH) * self.scale).ceil() as i32);
        let full = if self.edge.upright() { self.m.w } else { self.m.h };
        let left = self.bar.iter().map(|b| &b.1).chain(self.news.iter().map(|n| &n.0)).map(|s| s.glass.left(now)).max().unwrap_or_default();
        let h = |still| smooth_core::layout::show_height(self.reach, rest, full, still);
        let (to, then) = (h(left.is_zero()), h(true));
        self.span(to);
        (to != then).then(|| now + left)
    }

    /// What was open is gone, but the blur of the islands may still be the one from before.
    fn freshen(&self) {
        if matches!(self.style.backdrop, Backdrop::Live) {
            for (_, s) in &self.bar {
                let _ = s.glass.freshen();
            }
        }
    }
    /// Finish what was scheduled. Returns when to look again.
    pub fn tick(&mut self, now: Instant, motion: Motion) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut soon = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for s in self
            .bar
            .iter_mut()
            .map(|b| &mut b.1)
            .chain(self.news.iter_mut().chain(&mut self.short).map(|n| &mut n.0))
            .chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.submenu, &mut self.note, &mut self.keys, &mut self.tip, &mut self.cargo].into_iter().flatten())
        {
            soon(s.tick(now));
        }
        soon(self.band.as_ref().and_then(|b| b.tick(now).ok().flatten()));
        let carriers = self.carriers.iter().map(|c| &c.1).chain(self.news.iter().chain(&self.short).map(|n| &n.1)).chain(&self.keys_carrier);
        carriers.for_each(|c| soon(c.tick(now)));
        let mut gone = false;
        self.leaving.retain_mut(|(s, c)| {
            let t = s.tick(now);
            let until = c.as_ref().and_then(|c| c.until().filter(|u| *u > now));
            soon(t);
            soon(until);
            // A surface on its way out lives until its glass or carrier finishes leaving.
            let keep = s.glass.leaving() || until.is_some();
            if !keep {
                // Tips come and go all the time, and are too small for it.
                gone |= !matches!(s.what, What::Tip(_));
                let _ = s.glass.part();
                let _ = match c {
                    Some(c) => c.visual.Parent().and_then(|p| p.Children()).and_then(|k| k.Remove(&c.visual)),
                    None => s.glass.root.Parent().and_then(|p| p.Children()).and_then(|k| k.Remove(&s.glass.root)),
                };
            }
            keep
        });
        if gone {
            self.freshen();
        }
        if self.thumbs_at.is_some_and(|t| now >= t) {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            let trips: Vec<Trip> = list.iter().map(|(h, to)| Trip { source: *h, from: None, to: Some(*to), round: (self.round, self.round) }).collect();
            self.thumbs.fly(&trips, &list, self.round, motion.panel());
        }
        soon(self.thumbs_at);
        soon(self.thumbs.tick(now));
        if self.stage_until.is_some_and(|t| now >= t) {
            self.stage_until = self.stage.as_mut().and_then(|s| s.leave()).map(|time| now + time);
            if self.stage_until.is_none() {
                self.strike();
            }
        }
        soon(self.stage_until);
        let shuffles = self.shuffle.as_mut().and_then(|s| s.tick(now));
        if shuffles.is_none() {
            self.end_shuffle();
        }
        soon(shuffles);
        let panels = &self.panels;
        self.fading_drags.retain(|(v, t)| {
            if now >= *t {
                let _ = panels.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        soon(self.fading_drags.iter().map(|f| f.1).min());
        if self.hide_at.is_some_and(|t| now >= t) {
            self.hide_at = None;
            self.out = true;
            win::visible(self.show, false);
        }
        soon(self.hide_at);
        soon(self.rests.filter(|t| *t > now));
        soon(self.fit(now));
        next
    }
    pub fn raise(&self) {
        if !self.out {
            self.lift_up(self.show);
        }
        if self.side != Side::Gone || !self.kept_off {
            self.lift_up(self.input);
        }
    }
    fn lift_up(&self, h: isize) {
        if self.guest != 0 && smooth_platform::wins::exists(self.guest) {
            win::below(h, self.guest);
        } else {
            win::raise(h);
        }
    }
    /// Stay below this window, or go on top again (0).
    pub fn make_way(&mut self, guest: isize) {
        if std::mem::replace(&mut self.guest, guest) != guest {
            self.raise();
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.liquid = None;
        self.strike();
        self.end_shuffle();
        self.thumbs.clear();
        self.strip = None;
        crate::uia::forget(self.input);
        crate::drop::refuse(self.input);
        win::destroy(self.input);
        win::destroy(self.show);
    }
}

#[derive(Debug, PartialEq)]
enum ThumbPlan {
    Clear,
    Shown,
    Keep,
    Wait(Instant),
}

/// Decide whether live window previews need a new reveal timer. Repeated refreshes while a popover
/// is still opening must keep the first deadline instead of pushing it forward indefinitely.
fn plan_thumbs(list: &[(isize, Rect)], shown: bool, pending_at: Option<Instant>, pending_for: &[(isize, Rect)], now: Instant, delay: Duration) -> ThumbPlan {
    if list.is_empty() {
        return ThumbPlan::Clear;
    }
    if shown {
        return ThumbPlan::Shown;
    }
    if pending_at.is_some() && pending_for == list {
        return ThumbPlan::Keep;
    }
    ThumbPlan::Wait(now + delay)
}

/// A place on a screen as pixels of the desktop, the short numbers Windows wants for it.
fn pixels(r: Rect, scale: f32, (x, y): (i32, i32)) -> Option<[i16; 4]> {
    let at = |from: i32, v: f32| i16::try_from(from + (v * scale).round() as i32).ok();
    Some([at(x, r.x)?, at(y, r.y)?, at(x, r.right())?, at(y, r.bottom())?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::config::Bar;
    #[test]
    fn an_icon_has_a_place_on_the_desktop() {
        let icon = rect(300.0, 20.0, 24.0, 24.0);
        assert_eq!(pixels(icon, 1.25, (-1920, 120)), Some([-1545, 145, -1515, 175]));
        assert_eq!(pixels(icon, 1.5, (0, -1080)), Some([450, -1050, 486, -1014]));
        assert_eq!(pixels(icon, 1.0, (32700, 0)), None, "never at the other end of the desktop");
    }
    #[test]
    fn a_lost_strip_is_asked_for_a_few_times_only() {
        let mut tries = 0;
        assert!(!ask_again(&mut tries, false));
        let asked = (0..600).filter(|_| ask_again(&mut tries, true)).count();
        assert_eq!(asked, STRIP_TRIES as usize);
        // It is back, so the next loss is a new one.
        assert!(!ask_again(&mut tries, false));
        assert!(ask_again(&mut tries, true));
    }
    #[test]
    fn the_buttons_of_a_window_follow_the_scaling_of_its_screen() {
        assert_eq!([1.0, 1.25, 1.5, 2.0].map(|k| buttons(Edge::Top, k, 3840)), [138, 173, 207, 276]);
        assert_eq!(buttons(Edge::Top, 2.0, 200), 200);
        assert_eq!(buttons(Edge::Right, 1.5, 2160), 72, "an upright bar only leaves their height");
    }
    #[test]
    fn refreshes_do_not_starve_pending_window_previews() {
        let t0 = Instant::now();
        let delay = Duration::from_millis(180);
        let a = [(1, rect(10.0, 20.0, 160.0, 90.0))];
        let b = [(2, rect(10.0, 20.0, 160.0, 90.0))];

        assert_eq!(plan_thumbs(&a, false, None, &[], t0, delay), ThumbPlan::Wait(t0 + delay));
        // Another refresh arrives before the reveal deadline: keep the original deadline.
        assert_eq!(plan_thumbs(&a, false, Some(t0 + delay), &a, t0 + Duration::from_millis(80), delay), ThumbPlan::Keep);
        // Once shown on a healthy device, no extra timer is armed.
        assert_eq!(plan_thumbs(&a, true, None, &[], t0 + delay, delay), ThumbPlan::Shown);
        // Switching to another app reschedules for the new target.
        assert_eq!(plan_thumbs(&b, false, Some(t0 + delay), &a, t0 + Duration::from_millis(100), delay), ThumbPlan::Wait(t0 + Duration::from_millis(100) + delay));
        // If the preview device is lost (`shown == false`), a refresh schedules recovery immediately.
        assert_eq!(plan_thumbs(&a, false, None, &[], t0 + Duration::from_secs(5), delay), ThumbPlan::Wait(t0 + Duration::from_secs(5) + delay));
        assert_eq!(plan_thumbs(&[], false, Some(t0 + delay), &a, t0, delay), ThumbPlan::Clear);
    }
    #[test]
    fn floating_panels_leave_their_islands_in_place() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for floating in [false, true, false] {
            st.cfg.bar.floating_panels = floating;
            assert_eq!(grows_from(&st, &What::Start), (!floating).then_some(Island::Apps));
            for what in [What::Home, What::Player, What::Clips, What::Code, What::Shot, What::Update] {
                st.cfg.alerts.in_gap = false;
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Pill));
            }
            for what in [What::Quick(Quick::Main), What::Weather] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Status));
            }
            for i in [Island::Memory, Island::Cpu, Island::Gpu, Island::Disk, Island::Network, Island::Ai, Island::Github, Island::ScreenTime, Island::Wallpaper] {
                assert_eq!(grows_from(&st, &What::Widget(i)), (!floating).then_some(i), "{i:?}");
            }
            st.cfg.alerts.in_gap = true;
            assert_eq!(grows_from(&st, &What::Shot), None, "it is not in the pill");
            assert_eq!([Island::Apps, Island::Tray].map(|i| grows_from(&st, &What::Widget(i))), [None; 2]);
            assert_eq!(grows_from(&st, &What::Windows("app".into())), None);
        }
        // An upright bar is too narrow to grow into a panel.
        for edge in [Edge::Left, Edge::Right] {
            st.cfg.bar.edge = edge;
            assert_eq!([What::Home, What::Quick(Quick::Main), What::Widget(Island::Cpu)].map(|w| grows_from(&st, &w)), [None; 3]);
        }
    }
    #[test]
    fn a_pill_never_lies_on_what_is_open_beside_an_upright_bar() {
        let sh = Gfx::fonts().unwrap();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        for (edge, w, h) in [(Edge::Left, 1920.0, 1080.0), (Edge::Right, 1920.0, 1080.0), (Edge::Left, 1366.0, 768.0), (Edge::Right, 1080.0, 1920.0)] {
            let mut st = State::new(Default::default(), look);
            let mut ctx = Ctx { apps: 0, monitor: 0, w, h };
            (st.cfg.bar.edge, st.cfg.alerts.short) = (edge, smooth_core::config::ShortAt::Pill);
            st.volume_until = Some(Instant::now() + Duration::from_secs(60));
            let place = |all: &[(Island, Rect)], i: Island| all.iter().find(|p| p.0 == i).map(|p| p.1).unwrap();
            let free = arrange(&st, &sh, &mut ctx, None, None);
            assert!(st.pill_lies(0) && place(&free, Island::Pill).w > views::bar::PILL_H, "it has room");
            for (what, i) in [(What::Home, Island::Pill), (What::Start, Island::Pill), (What::Quick(Quick::Main), Island::Status), (What::Weather, Island::Status)] {
                let open = Panel { what, monitor: 0, from: place(&free, i), owner: None };
                let now = arrange(&st, &sh, &mut ctx, Some(&open), None);
                let (a, b) = (place_of(&st, &sh, ctx, &Panel { from: layout::anchored(&open.what, open.from, &now), ..open.clone() }, None), place(&now, Island::Pill));
                assert!(a.x >= b.right() || b.x >= a.right() || a.y >= b.bottom() || b.y >= a.bottom(), "{edge:?} {w}x{h} {:?}: {a:?} {b:?}", open.what);
                // The others do not care what it says.
                assert!(now.iter().zip(&free).all(|(n, f)| n.0 == Island::Pill || n == f));
            }
            // It says everything again when that is closed.
            assert_eq!(arrange(&st, &sh, &mut ctx, None, None), free);
        }
    }
    #[test]
    fn start_comes_out_of_the_middle_wherever_the_pill_is() {
        let sh = Gfx::fonts().unwrap();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let start = Panel { what: What::Start, monitor: 0, from: Rect::default(), owner: None };
        for (pill, apps) in Bar::ZONES.into_iter().flat_map(|p| Bar::ZONES.map(|a| (p, a))) {
            for (keys, rtl, w) in [(false, false, 2560.0), (true, false, 1707.0), (true, true, 1707.0), (false, false, 1366.0)] {
                let mut st = State::new(Default::default(), look);
                st.rtl = rtl;
                (st.cfg.pill.keys_pill, st.cfg.pill.keys_always) = (keys, keys);
                [Island::Memory, Island::Cpu, Island::Gpu, Island::Disk].into_iter().for_each(|i| st.cfg.bar.put(i, Some(Zone::Left)));
                st.cfg.bar.put(Island::Pill, Some(pill));
                st.cfg.bar.put(Island::Apps, Some(apps));
                let mut ctx = Ctx { apps: 0, monitor: 0, w, h: 960.0 };
                let from = panel_grows_from(&st, &start);
                let wanted = if apps == Zone::Middle { Some(Island::Apps) } else { (pill == Zone::Middle).then_some(Island::Pill) };
                assert_eq!(from, wanted, "pill {pill:?}, apps {apps:?}");
                let size = views::size(&st, &sh, ctx, &What::Start);
                let r = match from {
                    Some(i) => arrange(&st, &sh, &mut ctx, Some(&start), Some((i, size))).into_iter().find(|p| p.0 == i).unwrap().1,
                    None => place_of(&st, &sh, ctx, &Panel { from: rect(w / 2.0, 0.0, 0.0, 0.0), ..start.clone() }, None),
                };
                assert!(from == Some(Island::Pill) || (r.cx() - w / 2.0).abs() <= 1.0, "pill {pill:?}, apps {apps:?}, {w}: {r:?}");
            }
        }
    }
    #[test]
    fn start_opens_where_it_is_told_to() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for (floating, edge) in [(false, Edge::Bottom), (true, Edge::Bottom), (true, Edge::Left)] {
            (st.cfg.bar.floating_panels, st.cfg.bar.edge) = (floating && !edge.upright(), edge);
            for at in [StartAt::Pill, StartAt::Middle, StartAt::Button] {
                st.cfg.search.start_at = at;
                assert_eq!(floats(&st, &What::Start), floating || at != StartAt::Pill);
                assert_eq!(floats(&st, &What::Home), floating, "the others do not care");
            }
        }
    }
    #[test]
    fn start_leaves_the_apps_on_the_bar_when_something_is_in_the_way() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.cfg.bar.put(Island::Apps, Some(Zone::Middle));
        assert_eq!(grows_from(&st, &What::Start), Some(Island::Apps));
        st.start_over = true;
        assert_eq!(grows_from(&st, &What::Start), None);
        assert_eq!(grows_from(&st, &What::Home), Some(Island::Pill), "the others do not care");
        // Over the bar, not on it.
        let (sh, ctx) = (Gfx::fonts().unwrap(), Ctx { apps: 0, monitor: 0, w: 1366.0, h: 768.0 });
        let r = place_of(&st, &sh, ctx, &Panel { what: What::Start, monitor: 0, from: rect(683.0, 760.0, 0.0, 0.0), owner: None }, None);
        assert!(r.bottom() < 768.0 - st.cfg.bar.distance - views::bar::H && (r.cx() - 683.0).abs() < 1.0, "{r:?}");
        use smooth_core::config::StartGrows::*;
        assert_eq!([Smart, Always, Never].map(|g| (g.over(false), g.over(true))), [(false, true), (false, false), (true, true)]);
    }
    #[test]
    fn the_bar_leaves_only_when_nobody_needs_it() {
        let away = Scene { away: true, ..Default::default() };
        assert_eq!(Side::of(Scene { news: true, middle: true, ..Default::default() }), Side::Here);
        assert_eq!(Side::of(away), Side::Gone);
        assert_eq!(Side::of(Scene { revealed: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { used: true, news: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { news: true, middle: true, ..away }), Side::Pill);
        assert_eq!(Side::of(Scene { middle: true, ..away }), Side::Panel);
        assert!(Side::Pill.shows(Island::Pill) && !Side::Pill.shows(Island::Apps));
    }
    #[test]
    fn media_keys_pill_opens_to_the_right_and_flips_at_screen_edge() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let st = State::new(Default::default(), look);
        let ctx = Ctx { apps: 4, monitor: 0, w: 1920.0, h: 1080.0 };
        let left_pill = rect(8.0, 1030.0, 220.0, views::bar::PILL_H);
        let right = layout::media_keys_rect(&st, ctx, &[(Island::Pill, left_pill)]).unwrap();
        assert_eq!(right, rect(236.0, 1030.0, views::bar::media_keys_size(&st).0, views::bar::PILL_H));
        let edge_pill = rect(1700.0, 1030.0, 212.0, views::bar::PILL_H);
        let flipped = layout::media_keys_rect(&st, ctx, &[(Island::Pill, edge_pill)]).unwrap();
        assert_eq!(flipped, rect(1700.0 - layout::GAP - views::bar::media_keys_size(&st).0, 1030.0, views::bar::media_keys_size(&st).0, views::bar::PILL_H));
    }
}
