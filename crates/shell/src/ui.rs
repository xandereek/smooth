//! The controls. A view is a function that draws itself and says what can be clicked;
//! anything that has to move is declared here and carried out by the compositor.
use crate::state::*;
use smooth_compose::parts::{Arc, Plate, KNOB};

/// The knob of a thin line.
const THIN: (f32, f32) = (20.0, 14.0);
/// How much larger a knob is while it is held.
const HELD: f32 = 1.6;
use smooth_compose::reading::starts_rtl;
use smooth_compose::{Align, Bitmap, Painter, TextStyle};
use smooth_core::color::{Color, Palette};
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub mod g {
    //! Glyphs of Segoe Fluent Icons.
    pub const SETTINGS: char = '\u{E713}';
    pub const SEARCH: char = '\u{E721}';
    pub const REFRESH: char = '\u{E72C}';
    pub const WIFI: [char; 5] = ['\u{EB5E}', '\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'];
    pub const ETHERNET: char = '\u{E839}';
    pub const OFFLINE: char = '\u{F384}';
    pub const BLUETOOTH: char = '\u{E702}';
    pub const VOLUME: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
    pub const MUTE: char = '\u{E74F}';
    pub const POWER: char = '\u{E7E8}';
    pub const LOCK: char = '\u{E72E}';
    pub const MOON: char = '\u{E708}';
    pub const HIBERNATE: char = '\u{E917}';
    pub const RESTART: char = '\u{E777}';
    pub const SIGN_OUT: char = '\u{F3B1}';
    pub const PLAY: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{F8AE}';
    pub const NEXT: char = '\u{F8AD}';
    pub const PREV: char = '\u{F8AC}';
    pub const BELL: char = '\u{EA8F}';
    pub const CALENDAR: char = '\u{E787}';
    pub const ADD: char = '\u{E710}';
    pub const DOWNLOAD: char = '\u{E896}';
    pub const DELETE: char = '\u{E74D}';
    pub const PIN: char = '\u{E718}';
    pub const UNPIN: char = '\u{E77A}';
    pub const CLOSE: char = '\u{E711}';
    pub const CHECK: char = '\u{E73E}';
    pub const RIGHT: char = '\u{E76C}';
    pub const LEFT: char = '\u{E76B}';
    pub const DOWN: char = '\u{E70D}';
    pub const UP: char = '\u{E70E}';
    pub const BACK: char = LEFT;
    pub const FOLDER: char = '\u{E8B7}';
    pub const FILE: char = '\u{E8A5}';
    pub const GLOBE: char = '\u{E774}';
    pub const CALC: char = '\u{E8EF}';
    pub const COPY: char = '\u{E8C8}';
    pub const PASTE: char = '\u{E77F}';
    pub const CAMERA: char = '\u{E722}';
    pub const MIC: char = '\u{E720}';
    pub const MIC_OFF: char = '\u{EC54}';
    pub const SUN: char = '\u{E706}';
    pub const NIGHT: char = '\u{F08C}';
    pub const TIMER: char = '\u{E916}';
    pub const CLOCK: char = '\u{E823}';
    pub const CPU: char = '\u{E950}';
    pub const MEMORY: char = '\u{EEA0}';
    pub const DISK: char = '\u{EDA2}';
    pub const USB: char = '\u{E88E}';
    pub const NETWORK: char = '\u{E968}';
    pub const HOTSPOT: char = '\u{E88A}';
    pub const VPN: char = '\u{E705}';
    pub const AIRPLANE: char = '\u{E709}';
    pub const CONTRAST: char = '\u{E793}';
    pub const SLIDERS: char = '\u{E9E9}';
    pub const HEADPHONES: char = '\u{E7F6}';
    pub const SPEAKER: char = '\u{E7F5}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const MOUSE: char = '\u{E962}';
    pub const GAMEPAD: char = '\u{E7FC}';
    pub const PHONE: char = '\u{E8EA}';
    pub const PERSON: char = '\u{E77B}';
    pub const BRUSH: char = '\u{E771}';
    pub const APPS: char = '\u{E71D}';
    pub const TASK_VIEW: char = '\u{E7C4}';
    pub const BAR: char = '\u{E90E}';
    pub const ISLANDS: char = '\u{F246}';
    pub const INFO: char = '\u{E946}';
    pub const LINK: char = '\u{E71B}';
    pub const SHIELD: char = '\u{EA18}';
    pub const PICTURE: char = '\u{E8B9}';
    pub const TEXT: char = '\u{E8D2}';
    pub const MORE: char = '\u{E712}';
    pub const LEAF: char = '\u{EC0A}';
    pub const SPEED: char = '\u{EC4A}';
    pub const CODE: char = '\u{E943}';
    pub const HOME: char = '\u{E80F}';
    pub const SEE: char = '\u{E7B3}';
    pub const HIDE: char = '\u{ED1A}';
    pub const WINDOW: char = '\u{E8A7}';
    pub const FOCUS: char = '\u{F272}';
    pub const TODO: char = '\u{E9D5}';
    pub const STASH: char = '\u{F0E3}';
    pub const BOLT: char = '\u{E945}';
    pub const SCREEN: char = '\u{E7F4}';
    pub const PLACE: char = '\u{E707}';
    pub const CAST: char = '\u{EC15}';
    pub const PICKER: char = '\u{EF3C}';
    pub const ACCESS: char = '\u{E776}';
    pub const EDIT: char = '\u{E70F}';
    pub const QR: char = '\u{ED14}';
    pub const KEY: char = '\u{E8D7}';
    pub const STOP: char = '\u{E71A}';
    // Filled, for where a sign has to be as heavy as a word.
    pub const MOON_FULL: char = '\u{F1DB}';
    pub const PLANE: char = '\u{EB4C}';
    pub const MIC_FULL: char = '\u{F8B1}';
    pub const GEAR: char = '\u{F8B0}';
    pub const HALF: char = '\u{E7A1}';
    pub const SHOT: char = '\u{F19D}';
}

/// How round a card is. The panel around it is rounder by the room between their edges, so both turn around the same point.
pub const CARD: f32 = 18.0;
/// The same for a larger piece of glass on a panel, such as a group of tiles or a notification.
pub const MODULE: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Toggle(bool),
    Radio(bool),
    Slider,
    /// Work that goes on by itself.
    Progress,
    Field,
}

#[derive(Clone)]
pub struct Spot {
    pub r: Rect,
    /// How far beyond that, sideways and up and down, the pointer still means it: gaps between keys belong to the nearer one.
    pub reach: (f32, f32),
    pub act: Act,
    /// Right click.
    pub alt: Act,
    /// For screen readers.
    pub label: String,
    /// What it shows at the moment, also for them; may change while the button is held.
    pub detail: String,
    pub role: Role,
    /// Corner radius of the hover highlight; `None`: no highlight.
    pub glow: Option<f32>,
    /// A slider's value.
    pub value: f32,
    /// Shown in a bubble while hovering.
    pub tip: Option<String>,
    /// Can be dragged along the bar.
    pub drag: Option<String>,
    /// Something of the stash that can be dragged into other programs.
    pub take: Option<u64>,
    /// The sprite that gives way when this is pressed.
    pub pic: Option<String>,
    /// The picture in it that rises when it is pointed at, and where that is painted.
    pub icon: Option<(Rect, IconRef)>,
}

impl Spot {
    pub fn takes(&self, x: f32, y: f32) -> bool {
        self.r.inset(-self.reach.0, -self.reach.1).contains(x, y)
    }
}

/// A picture that keeps its identity between redraws, so it can glide to its new place.
#[derive(Clone)]
pub struct Sprite {
    pub key: String,
    pub r: Rect,
    pub draw: Drawn,
    /// On its upper right corner.
    pub badge: Option<Badge>,
    /// Grows when the pointer comes near.
    pub magnify: bool,
}
/// What an app wants to say on its icon.
#[derive(Clone)]
pub enum Badge {
    /// Painted by the program.
    Picture(Rc<Bitmap>),
    /// To be painted by us; empty for a plain dot.
    Number(String),
}
impl PartialEq for Badge {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Badge::Picture(a), Badge::Picture(b)) => Rc::ptr_eq(a, b),
            (Badge::Number(a), Badge::Number(b)) => a == b,
            _ => false,
        }
    }
}
impl Badge {
    /// Where it goes on an icon: over the upper right corner and a little beyond, large enough to read a number, small
    /// enough to leave the icon recognisable.
    pub fn place(&self, icon: Rect) -> Rect {
        let n = (icon.w * 0.62).round();
        let (w, h) = match self {
            Badge::Number(t) if t.is_empty() => (n * 0.65, n * 0.65),
            Badge::Number(t) => (n * [1.0, 1.0, 1.25, 1.6][t.len().min(3)], n),
            Badge::Picture(_) => (n, n),
        };
        rect((icon.right() + icon.w * 0.2 - w).round(), (icon.y - icon.w * 0.16).round(), w.round(), h.round())
    }
    pub fn draw(&self, p: &Painter, r: Rect) {
        match self {
            Badge::Picture(b) => p.image_fit(b, r, 1.0),
            Badge::Number(t) => {
                p.fill(r, r.h / 2.0, BADGE);
                p.text(t, r, Ui::style(r.h * 0.68, 700, Color::WHITE, Align::Center));
            }
        }
    }
}
/// The red that programs use for theirs, dark enough for white letters.
const BADGE: Color = smooth_core::color::rgb(0xd92d3a);

#[derive(Clone)]
pub enum Drawn {
    Icon(Rc<Bitmap>, f32),
    /// Name to take a letter from while there is no icon.
    Letter(String),
    Dot(Color),
    /// The mark of Start.
    Mark,
    /// The same as four plain squares.
    Squares,
}
impl Drawn {
    /// Whether it is the sign of Start, which turns while that is open.
    pub fn turns(&self) -> bool {
        matches!(self, Drawn::Mark | Drawn::Squares)
    }
}
impl PartialEq for Drawn {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Drawn::Icon(a, x), Drawn::Icon(b, y)) => Rc::ptr_eq(a, b) && x == y,
            (Drawn::Letter(a), Drawn::Letter(b)) => a == b,
            (Drawn::Dot(a), Drawn::Dot(b)) => a == b,
            (Drawn::Mark, Drawn::Mark) | (Drawn::Squares, Drawn::Squares) => true,
            _ => false,
        }
    }
}

/// Something about the song that plays. When another one takes its place it is not painted over: the next comes in from the
/// side as the old one leaves.
#[derive(Clone)]
pub struct Moving {
    pub key: &'static str,
    pub r: Rect,
    pub look: Look,
}
#[derive(Clone)]
pub enum Look {
    /// With its corner radius. It is a little smaller while nothing plays.
    Cover { picture: Rc<Bitmap>, radius: f32, playing: bool },
    /// `runs`: too long for its place, so it passes by.
    Line { text: String, style: TextStyle, runs: bool },
    /// The sign on a button, its size and colour. `way`: where it points, if it is one that skips.
    Sign { glyph: char, size: f32, color: Color, way: f32 },
}
impl PartialEq for Look {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Look::Cover { picture: a, radius: b, .. }, Look::Cover { picture: x, radius: y, .. }) => Rc::ptr_eq(a, x) && b == y,
            (Look::Line { text: a, style: b, runs: c }, Look::Line { text: x, style: y, runs: z }) => (a, b, c) == (x, y, z),
            (Look::Sign { glyph: a, size: b, color: c, .. }, Look::Sign { glyph: x, size: y, color: z, .. }) => (a, b, c) == (x, y, z),
            _ => false,
        }
    }
}
impl Look {
    /// How large a cover is while the music rests.
    pub const RESTING: f32 = 0.86;
    pub fn draw(&self, p: &Painter, r: Rect) {
        match self {
            Look::Cover { picture, radius, .. } => p.image(picture, r, *radius, 1.0),
            Look::Line { text, style, .. } => p.text(text, r, *style),
            Look::Sign { glyph, size, color, .. } => p.icon(*glyph, r, *size, *color),
        }
    }
    /// Whether it stands for something else now, and does not merely look different.
    pub fn news(&self, was: &Look) -> bool {
        match (self, was) {
            (Look::Cover { picture: a, .. }, Look::Cover { picture: b, .. }) => !Rc::ptr_eq(a, b),
            (Look::Line { text: a, .. }, Look::Line { text: b, .. }) => a != b,
            (Look::Sign { glyph: a, .. }, Look::Sign { glyph: b, .. }) => a != b,
            _ => false,
        }
    }
}

/// Something that glides when it is elsewhere the next time, such as what lies behind a choice or the knob of a slider.
#[derive(Clone)]
pub struct Glide {
    /// It is the same one for as long as it is called that.
    pub key: String,
    /// All of its room.
    pub r: Rect,
    pub plates: Vec<Plate>,
    pub arc: Option<Arc>,
    /// It also glides when only its place on the page is another one, as the keys beside it do.
    pub goes_along: bool,
    /// What is on the plates.
    pub ink: Option<Ink>,
    pub grows: Grows,
}
pub type Ink = Rc<dyn Fn(&mut Painter)>;
/// How something comes to its value when its page opens.
#[derive(Clone, PartialEq)]
pub enum Grows {
    /// It is there.
    No,
    /// From these plates, and an arc from twelve o'clock.
    From(Vec<Plate>),
    /// What is painted comes to light the way one reads.
    Across,
}
impl Glide {
    /// As it is before it grows.
    pub fn start(&self) -> Glide {
        let plates = if let Grows::From(p) = &self.grows { p.clone() } else { self.plates.clone() };
        Glide { plates, arc: self.arc.map(|a| Arc { value: 0.0, ..a }), ..self.clone() }
    }
}

/// Everything a view declares besides what it paints.
#[derive(Default, Clone)]
pub struct Out {
    pub spots: Vec<Spot>,
    /// Full cells, including the spaces between shortcuts and the end of the last row.
    pub pin_cells: Vec<Rect>,
    /// Where the scrolled part goes and how tall it is.
    pub body: Option<(Rect, f32)>,
    /// The same for the list of the day.
    pub day: Option<(Rect, f32)>,
    /// Where the wheel turns the leaves of the calendar.
    pub leaves: Option<Rect>,
    pub caret: Option<Rect>,
    /// The selection frame; it glides between places.
    pub ring: Option<(Rect, f32)>,
    /// It is a plate behind what is chosen, and no outline around it.
    pub plate: bool,
    pub sprites: Vec<Sprite>,
    pub wave: Option<(Rect, Color)>,
    pub thumbs: Vec<(isize, Rect)>,
    /// Text too long for its place: it scrolls by.
    pub marquee: Option<(Rect, String, TextStyle)>,
    /// A line that changes now and then, as the words of a song do: each gives way to the next.
    pub verse: Option<(Rect, String, TextStyle)>,
    pub moving: Vec<Moving>,
    pub glides: Vec<Glide>,
    /// The rows of a list where some come and go: what each is called, where it begins and how high it is.
    pub rows: Vec<(String, f32, f32)>,
    /// What belongs in the middle of the scrolled part.
    pub centre: Option<Rect>,
    /// Text fields: where the text starts, how wide it is, its size.
    pub edits: Vec<(Field, Rect, f32)>,
}
impl Out {
    /// What is on the page: what it is called and where it is.
    pub fn places(&self) -> Vec<(&str, Rect)> {
        let spots = self.spots.iter().map(|s| (s.label.as_str(), s.r));
        let glides = self.glides.iter().map(|g| (g.key.as_str(), g.r));
        let lists = self.body.iter().map(|b| ("body", b.0)).chain(self.day.iter().map(|b| ("day", b.0)));
        spots.chain(glides).chain(lists).collect()
    }
    /// The same on a page of width `w` that is laid out from right to left.
    fn mirror(&mut self, w: f32) {
        let flip = |r: &mut Rect| *r = r.mirror(w);
        self.spots.iter_mut().for_each(|s| {
            flip(&mut s.r);
            s.icon.iter_mut().for_each(|i| flip(&mut i.0));
        });
        self.sprites.iter_mut().for_each(|s| flip(&mut s.r));
        self.thumbs.iter_mut().for_each(|t| flip(&mut t.1));
        self.moving.iter_mut().for_each(|m| flip(&mut m.r));
        self.glides.iter_mut().for_each(|g| {
            flip(&mut g.r);
            let from = if let Grows::From(p) = &mut g.grows { p.as_mut_slice() } else { &mut [] };
            g.plates.iter_mut().chain(from).for_each(|p| flip(&mut p.r));
            g.arc.iter_mut().for_each(|a| a.at.0 = w - a.at.0);
        });
        self.edits.iter_mut().for_each(|e| flip(&mut e.1));
        self.pin_cells.iter_mut().chain(&mut self.leaves).chain(&mut self.caret).chain(&mut self.centre).for_each(flip);
        self.body.iter_mut().chain(&mut self.day).chain(&mut self.ring).for_each(|b| flip(&mut b.0));
        self.wave.iter_mut().for_each(|w| flip(&mut w.0));
        self.marquee.iter_mut().chain(&mut self.verse).for_each(|t| flip(&mut t.0));
    }
}

pub struct Ui<'a, 'p> {
    pub p: &'a mut Painter<'p>,
    pub st: &'a State,
    pub c: Palette,
    pub out: Out,
    pub ctx: Ctx,
    /// What glides has a layer of its own, and is not to be painted.
    pub gliding: Vec<String>,
    /// The page opens: what grows is left out from the first.
    pub opens: bool,
    /// The pictures that have risen or still fly here, and where they really belong. They are not to be painted either.
    pub risen: Vec<(Rect, IconRef)>,
}

/// What depends on the screen the view is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ctx {
    /// How many app buttons fit in the bar.
    pub apps: usize,
    pub monitor: isize,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Normal,
    Quiet,
}

impl<'a, 'p> Ui<'a, 'p> {
    pub fn new(p: &'a mut Painter<'p>, st: &'a State, ctx: Ctx) -> Self {
        p.mirror(st.rtl);
        Ui { p, st, c: st.pal, out: Out::default(), ctx, gliding: vec![], opens: false, risen: vec![] }
    }
    /// What the view declared, where it really is on the page. Until then all places count from the side where one begins to
    /// read; whoever paints afterwards means the real ones too.
    pub fn done(self) -> Out {
        let mut out = self.out;
        if self.p.mirrored() {
            out.mirror(self.p.size.0);
            self.p.mirror(false);
        }
        out
    }
    /// A place inside of `all` that is the same in every language: the digits of a code, the keys of a player.
    pub fn fixed(&self, r: Rect, all: Rect) -> Rect {
        if self.p.mirrored() {
            rect(all.x + all.right() - r.right(), r.y, r.w, r.h)
        } else {
            r
        }
    }
    pub fn style(size: f32, weight: u16, color: Color, align: Align) -> TextStyle {
        TextStyle { size, weight, align, color, wrap: false }
    }
    pub fn text(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Left));
    }
    pub fn center(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Center));
    }
    pub fn right(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Right));
    }
    /// Wrapped text. Returns its height.
    pub fn para(&self, s: &str, r: Rect, size: f32, color: Color) -> f32 {
        let h = self.p.shared().measure(s, size, 400, Some(r.w)).1;
        self.p.text(s, rect(r.x, r.y, r.w, h.min(r.h) + 1.0), TextStyle { size, weight: 400, align: Align::Left, color, wrap: true });
        h
    }
    /// What belongs together, on a part of the panel that is a little lighter.
    pub fn card(&self, r: Rect) {
        self.flat(r, CARD, self.c.card);
    }
    /// A faint fill without an edge of its own: what things lie on or in. Only what can be pressed is a piece of glass.
    pub fn flat(&self, r: Rect, radius: f32, col: Color) {
        flat(self.p, &self.c, r, radius, col);
    }
    /// A piece of glass on the glass: a button, a tile, what is chosen.
    pub fn plate(&self, r: Rect, radius: f32, col: Color) {
        plate(self.p, &self.c, r, radius, col);
    }
    /// Glass in the accent colour, for what is on and for the key that matters.
    pub fn tinted(&self, r: Rect, radius: f32) {
        let a = self.c.accent;
        self.p.fill_gradient(r, radius, &[(0.0, a.mix(Color::WHITE, 0.12)), (1.0, a)], false);
        if self.c.edge.is_none() {
            self.p.rim(r, radius, Color::WHITE.alpha(0.28));
        }
    }
    /// The same for the one that is on.
    pub fn chosen(&self, r: Rect, radius: f32, strength: f32) {
        match self.c.edge {
            Some(_) => self.p.stroke(r.inset(1.0, 1.0), radius - 1.0, 2.0, self.c.accent),
            None => {
                self.p.fill(r, radius, self.c.accent.alpha(strength));
                self.p.rim(r, radius, glint(&self.c));
            }
        }
    }
    pub fn moving(&mut self, key: &'static str, r: Rect, look: Look) {
        self.out.moving.push(Moving { key, r, look });
    }
    pub fn glide(&mut self, key: &str, r: Rect, plates: Vec<Plate>, ink: impl Fn(&mut Painter) + 'static) {
        self.moves(Glide { key: key.into(), r, plates, goes_along: false, arc: None, ink: Some(Rc::new(ink)), grows: Grows::No });
    }
    fn moves(&mut self, mut g: Glide) {
        // Two of a page may have the same name.
        let again = self.out.glides.iter().filter(|o| o.key.trim_end_matches('\'') == g.key).count();
        g.key += &"'".repeat(again);
        if !self.gliding.contains(&g.key) && !(self.opens && g.grows != Grows::No) {
            for q in &g.plates {
                self.p.fill(q.r, q.radius, q.color);
                self.p.rim(q.r, q.radius, q.rim);
            }
            if let Some(a) = g.arc {
                self.p.arc(a.at.0, a.at.1, a.radius, a.width, 0.0, a.value, a.color);
            }
            if let Some(ink) = &g.ink {
                ink(self.p);
            }
        }
        self.out.glides.push(g);
    }
    /// Plates that show a value. They grow from `from` when the page opens, and glide to the next value.
    pub fn grow(&mut self, key: &str, r: Rect, plates: Vec<Plate>, from: Vec<Plate>, ink: Option<Ink>) {
        self.moves(Glide { key: key.into(), r, plates, goes_along: false, arc: None, ink, grows: Grows::From(from) });
    }
    /// A graph. It draws itself the way one reads when the page opens. `r`: all of its room.
    pub fn graph(&mut self, key: &str, r: Rect, ink: impl Fn(&mut Painter) + 'static) {
        self.moves(Glide { key: key.into(), r, plates: vec![], goes_along: false, arc: None, ink: Some(Rc::new(ink)), grows: Grows::Across });
    }
    /// A bar that is filled as far as `v`.
    pub fn level(&mut self, key: &str, bar: Rect, v: f32, col: Color, track: Color) {
        self.p.fill(bar, bar.h / 2.0, track);
        if v > 0.0 {
            let full = |v: f32| vec![bare(rect(bar.x, bar.y, (bar.w * v.min(1.0)).max(bar.h), bar.h), col)];
            self.grow(key, bar, full(v), full(0.0), None);
        }
    }
    /// A ring that is filled as far as `v`, around the middle of `r`.
    #[allow(clippy::too_many_arguments)]
    pub fn ring(&mut self, key: &str, r: Rect, radius: f32, width: f32, v: f32, col: Color, track: Color) {
        let (x, y) = (r.cx(), r.cy());
        self.p.arc(x, y, radius, width, 0.0, 1.0, track);
        let arc = Arc { at: (x, y), radius, width, value: v.clamp(0.0, 1.0), color: col };
        let side = radius * 2.0 + width + 2.0;
        self.moves(Glide { key: key.into(), r: r.center(side, side), plates: vec![], goes_along: false, arc: Some(arc), ink: None, grows: Grows::From(vec![]) });
    }
    /// A key of the music. Its sign moves when it is pressed, or turns into another one.
    pub fn song_key(&mut self, key: &'static str, r: Rect, glyph: char, way: f32, label: &str, act: Act) {
        self.moving(key, r, Look::Sign { glyph, size: 15.0, color: self.c.dim, way });
        let s = self.spot(r, label, r.h / 2.0, act);
        s.tip = Some(label.into());
    }
    /// Make an area clickable.
    pub fn spot(&mut self, r: Rect, label: &str, glow: f32, act: Act) -> &mut Spot {
        self.out.spots.push(Spot {
            r,
            reach: (0.0, 0.0),
            act,
            alt: Act::None,
            label: label.into(),
            detail: String::new(),
            role: Role::Button,
            glow: Some(glow),
            value: 0.0,
            tip: None,
            drag: None,
            take: None,
            pic: None,
            icon: None,
        });
        self.out.spots.last_mut().unwrap()
    }
    /// The last `n` spots mean a little more than what is seen of them.
    pub fn reach(&mut self, n: usize, by: (f32, f32)) {
        self.out.spots.iter_mut().rev().take(n).for_each(|s| s.reach = by);
    }
    pub fn icon_button(&mut self, r: Rect, glyph: char, label: &str, act: Act) -> &mut Spot {
        // An arrow and a cross are nothing but lines, and look larger than they are.
        let size = if matches!(glyph, g::CLOSE | g::LEFT | g::RIGHT | g::UP | g::DOWN) { 12.0 } else { 16.0 };
        self.p.icon(glyph, r, size, self.c.dim);
        let s = self.spot(r, label, r.h / 2.0, act);
        // Without words on it, it says them when pointed at.
        s.tip = Some(label.into());
        s
    }
    pub fn button(&mut self, r: Rect, glyph: Option<char>, label: &str, kind: Kind, act: Act) -> &mut Spot {
        let (bg, fg) = match kind {
            Kind::Primary => (self.c.accent, self.c.on_accent),
            Kind::Normal => (self.c.track, self.c.text),
            Kind::Quiet => (Color::BLACK.alpha(0.0), self.c.dim),
        };
        let q = r.h / 2.0;
        match kind {
            Kind::Normal => self.plate(r, q, bg),
            Kind::Primary => self.tinted(r, q),
            Kind::Quiet => {}
        }
        match glyph {
            Some(gl) if label.is_empty() => self.p.icon(gl, r, 14.0, fg),
            Some(gl) => {
                let w = self.p.measure(label, 13.0, 600) + 22.0;
                let mut row = r.center(w.min(r.w - 12.0), r.h);
                self.p.icon(gl, row.cut_left(16.0), 14.0, fg);
                row.cut_left(6.0);
                self.text(label, row, 13.0, 600, fg);
            }
            None => self.center(label, r.inset(8.0, 0.0), 13.0, 600, fg),
        }
        self.spot(r, label, q, act)
    }
    /// The whole row is interactive. Padding positions only the switch itself.
    pub fn toggle(&mut self, r: Rect, pad: f32, radius: f32, on: bool, label: &str, act: Act) {
        let t = rect(r.right() - pad - 48.0, r.cy() - 13.0, 48.0, 26.0);
        if on {
            self.p.fill(t, 13.0, self.c.accent);
        } else {
            self.flat(t, 13.0, self.c.track);
        }
        let (w, h) = KNOB;
        let knob = rect(if on { t.right() - 3.0 - w } else { t.x + 3.0 }, t.cy() - h / 2.0, w, h);
        self.glide(label, t, vec![bare(knob, self.knob(on))], |_| {});
        self.spot(r, label, radius, act).role = Role::Toggle(on);
    }
    /// White on either side, as it is what the finger moves. In a contrast theme it has to stand out from the track.
    pub fn knob(&self, on: bool) -> Color {
        match self.c.edge {
            Some(_) if on => self.c.on_accent,
            Some(_) => self.c.dim,
            None => Color::WHITE,
        }
    }
    /// The knob of a slider, from the lowest plate up. While somebody holds it, it is a large drop of clear glass: the line runs
    /// through below it, its edge shines, and light falls on it from above.
    fn grip(&self, r: Rect, held: bool) -> [Plate; 3] {
        let c = self.c;
        let solid = if c.edge.is_some() { c.text } else { Color::WHITE };
        let held = held && c.edge.is_none();
        let big = if held { r.center(r.w * HELD, r.h * HELD) } else { r };
        let shine = rect(big.x + big.h * 0.32, big.y + 1.5, big.w - big.h * 0.64, big.h * 0.16);
        [
            bare(big.offset(0.0, if held { 2.5 } else { 1.0 }), Color::BLACK.alpha(if held { 0.10 } else { 0.18 })),
            Plate { rim: Color::WHITE, ..bare(big, if held { Color::WHITE.alpha(0.16) } else { solid }) },
            bare(shine, Color::WHITE.alpha(if held { 0.38 } else { 0.0 })),
        ]
    }
    fn holds(&self, slide: &Slide) -> bool {
        self.st.sliding && self.st.hot.as_ref() == Some(slide)
    }
    /// All the room of a line with a knob of this size, also of one that is held, and with its shade.
    fn room_of(line: Rect, (w, h): (f32, f32)) -> Rect {
        line.center(line.w + w * (HELD - 1.0) + 2.0, h * HELD + 4.0)
    }
    /// A line that is filled as far as `v`, with a knob where that is.
    fn line(&mut self, key: &str, line: Rect, v: f32, (w, h): (f32, f32), held: bool) {
        let x = line.x + w / 2.0 + (line.w - w) * v.clamp(0.0, 1.0);
        self.flat(line, line.h / 2.0, self.c.track);
        let accent = self.c.accent;
        let plates = |x: f32| {
            let knob = rect(x - w / 2.0, line.cy() - h / 2.0, w, h);
            let mut all = vec![bare(rect(line.x, line.y, x - line.x, line.h), accent)];
            all.extend(self.grip(knob, held));
            all
        };
        let (now, from) = (plates(x), plates(line.x + w / 2.0));
        self.grow(key, Self::room_of(line, (w, h)), now, from, None);
    }
    /// A thin line that is filled as far as `v`. A knob comes out of it while it is pointed at or dragged. `fixed`: from the
    /// left in every language.
    pub fn thin(&mut self, key: &str, line: Rect, v: f32, fixed: bool, slide: Option<&Slide>) {
        let (c, (w, h)) = (self.c, THIN);
        let hot = slide.is_some() && self.st.hot.as_ref() == slide;
        let long = if v > 0.0 { (line.w * v).clamp(line.h, line.w) } else { 0.0 };
        let knob =
            if hot { rect(line.x + (line.w * v).clamp(w / 2.0, line.w - w / 2.0) - w / 2.0, line.cy() - h / 2.0, w, h) } else { rect(line.x + (long - line.h).max(0.0), line.y, line.h, line.h) };
        let place = |r: Rect| if fixed { self.fixed(r, line) } else { r };
        let seen = |c: Color| if hot { c } else { c.alpha(0.0) };
        let held = slide.is_some_and(|s| self.holds(s));
        let plates = |long: f32, knob: Rect| {
            let mut all = vec![bare(line, c.text.alpha(0.2)), bare(place(rect(line.x, line.y, long, line.h)), c.text.alpha(0.88))];
            let drop = self.grip(place(knob), held && hot);
            all.extend(drop.map(|p| Plate { color: seen(p.color), rim: seen(if c.dark || held { p.rim } else { Color::WHITE.alpha(0.0) }), ..p }));
            all
        };
        let (now, from) = (plates(long, knob), plates(0.0, rect(line.x, line.y, line.h, line.h)));
        self.grow(key, Self::room_of(line, THIN), now, from, None);
        self.out.glides.last_mut().unwrap().goes_along = true;
    }
    /// A thin line with a knob, among rows of text.
    pub fn slider(&mut self, r: Rect, value: f32, label: &str, slide: Slide) -> &mut Spot {
        let v = value.clamp(0.0, 1.0);
        let held = self.holds(&slide);
        self.line(label, r.center(r.w, 6.0), v, KNOB, held);
        let s = self.spot(r, label, r.h / 2.0, Act::Slide(slide));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
        s
    }
    pub fn segments(&mut self, r: Rect, items: &[(String, bool, Act)]) {
        self.flat(r, r.h / 2.0, self.c.well);
        let (back, ink) = if self.c.edge.is_some() { (self.c.accent, self.c.on_accent) } else { (self.c.raised, self.c.text) };
        // Equal parts, unless one of the texts needs more. Then the others give of what they have to spare.
        let mut left = r.inset(3.0, 3.0);
        let need: Vec<f32> = items.iter().map(|i| self.p.measure(&i.0, 12.5, 600) + 10.0).collect();
        let n = items.len() as f32;
        let even = (left.w - 3.0 * (n - 1.0)) / n;
        let spare = even - need.iter().sum::<f32>() / n;
        let fair = spare < 0.0 || need.iter().all(|w| *w <= even);
        let (mut plates, mut names) = (vec![], vec![]);
        for ((label, on, act), need) in items.iter().zip(need) {
            let cell = left.cut_left(if fair { even } else { need + spare });
            left.cut_left(3.0);
            if *on {
                plates.push(Plate { r: cell, radius: cell.h / 2.0, color: back, rim: if self.c.edge.is_some() { back } else { glint(&self.c) } });
            }
            names.push((label.clone(), cell.inset(4.0, 0.0), Self::style(12.5, if *on { 600 } else { 400 }, if *on { ink } else { self.c.dim }, Align::Center)));
            let s = self.spot(cell, label, cell.h / 2.0, act.clone());
            s.role = Role::Radio(*on);
        }
        // How many there are of something may be part of a name.
        let key: String = items.iter().flat_map(|i| i.0.chars()).filter(|c| c.is_alphabetic()).collect();
        self.glide(&key, r, plates, move |p| names.iter().for_each(|(name, r, style)| p.text(name, *r, *style)));
    }
    /// How large the sign in front of the text is at most, and its room.
    pub const FIELD_SIGN: f32 = 17.0;
    pub fn field_sign(r: Rect) -> Rect {
        rect(r.x + 14.0, r.cy() - 9.0, 18.0, 18.0)
    }
    pub fn field(&mut self, r: Rect, f: Field, placeholder: &str, glyph: Option<char>, size: f32) {
        let on = self.st.field == Some(f);
        let q = r.h / 2.0;
        self.flat(r, q, if on { self.c.track } else { self.c.well });
        if on && self.c.edge.is_some() {
            self.chosen(r, q, 0.0);
        }
        let mut a = r.inset(14.0, 0.0);
        if let Some(gl) = glyph {
            // As large as the text next to it.
            a.cut_left(18.0);
            let at = Self::field_sign(r);
            if !self.has_risen(&IconRef::Glyph(gl), at) {
                self.p.icon(gl, at, (size + 1.0).min(Self::FIELD_SIGN), self.c.dim);
            }
            a.cut_left(8.0);
        }
        let s = self.spot(r, placeholder, q, Act::Field(f));
        s.role = Role::Field;
        s.glow = None;
        // A plus adds what was typed, like Enter. An input method has to finish its word first.
        if glyph == Some(g::ADD) && self.st.drafts.get(&f).is_some_and(|t| !t.text.trim().is_empty() && !t.composing()) {
            let side = r.h - 8.0;
            self.spot(rect(r.x + 23.0, r.cy(), 0.0, 0.0).center(side, side), placeholder, side / 2.0, Act::Submit(f));
        }
        self.edit(a, f, placeholder, size);
    }
    /// The text of a field, its selection, inline IME composition and caret.
    pub fn edit(&mut self, mut a: Rect, f: Field, placeholder: &str, size: f32) {
        let empty = Default::default();
        let t = self.st.drafts.get(&f).unwrap_or(&empty);
        let on = self.st.field == Some(f);
        let secret = self.st.masked(f);
        let mask = |s: String| if secret { "•".repeat(s.chars().count()) } else { s };
        let shown = mask(if on { t.display_text() } else { t.text.clone() });
        // Keep the folder title centred during edits, including selection and IME text.
        let (sh, rtl) = (self.p.shared(), starts_rtl(&shown));
        let wide = sh.typed(&shown, size, 400, rtl);
        if f == Field::FolderName {
            let pad = ((a.w - if shown.is_empty() { self.p.measure(placeholder, size, 400) } else { wide }) / 2.0).max(0.0);
            a.cut_left(pad);
        }
        if shown.is_empty() {
            self.text(placeholder, a, size, 400, self.c.faint);
        }
        // From where the text begins in the field, which is its right edge in a mirrored layout.
        let mirrored = self.p.mirrored();
        let left = sh.caret_at(&shown, size, 400, if on { t.display_caret() } else { t.caret }, rtl);
        let caret = if mirrored { wide - left } else { left };
        let pieces = |range| {
            let all = sh.pieces(&shown, size, 400, range, rtl).into_iter();
            all.map(|(l, r)| if mirrored { (wide - r, wide - l) } else { (l, r) }).collect::<Vec<_>>()
        };
        let preedit = on.then(|| t.preedit_range()).flatten();
        let marked = if on && preedit.is_none() { pieces(t.selection()) } else { vec![] };
        // Keep the caret in view.
        let shift = (caret - a.w + 4.0).max(0.0);
        self.out.edits.push((f, rect(a.x - shift, a.y, a.w + shift, a.h), size));
        self.p.clip(a.inset(-1.0, 0.0));
        for (l, r) in marked {
            self.p.fill(rect(a.x + l - shift, a.cy() - size * 0.75, r - l, size * 1.5), 4.0, self.c.accent.alpha(0.35));
        }
        if !shown.is_empty() {
            self.p.typed(&shown, rect(a.x - shift, a.y, wide, a.h), size, 400, self.c.text, rtl);
        }
        for (l, r) in preedit.map(pieces).unwrap_or_default() {
            let y = a.cy() + size * 0.65;
            self.p.fill(rect(a.x + l - shift, y, (r - l).max(2.0), 1.5), 0.75, self.c.accent.alpha(0.85));
        }
        self.p.unclip();
        if on {
            self.out.caret = Some(rect(a.x + caret - shift, a.cy() - size * 0.7, 1.6, size * 1.4));
        }
    }
    /// The picture of the place that was declared last comes up from there when it is pointed at.
    pub fn rises(&mut self, r: Rect, i: IconRef) {
        if let Some(s) = self.out.spots.last_mut() {
            s.icon = Some((r, i));
        }
    }
    pub fn has_risen(&self, i: &IconRef, r: Rect) -> bool {
        let at = if self.p.mirrored() { r.mirror(self.p.size.0) } else { r };
        self.risen.iter().any(|(was, icon)| *was == at && icon == i)
    }
    /// Draw an app or file picture, or its first letter until it arrives.
    pub fn picture(&self, i: &IconRef, r: Rect) {
        // Out of sight there is no need to load anything either.
        if !self.p.sees(r) || self.has_risen(i, r) {
            return;
        }
        let (k, b) = match i {
            IconRef::Glyph(gl) => return self.p.icon(*gl, r, r.h * 0.56, self.c.text),
            IconRef::App(k) => (k, self.st.app_icon(k)),
            IconRef::File(k) => (k, self.st.icon(k)),
            IconRef::Folder(id) => return crate::views::start::folder_picture(self, *id, r),
        };
        match b {
            Some(b) => self.p.image_fit(&b, r, 1.0),
            None => letter(self.p, &self.c, &self.st.app_name(k), r),
        }
    }
    /// The title of a notification, and the website it comes from. A website writes the title itself, but not its address, so
    /// a long title never pushes that out.
    pub fn headline(&self, title: &str, site: Option<&str>, r: Rect, size: f32) {
        let Some(site) = site else { return self.text(title, r, size, 600, self.c.text) };
        let wide = |s: &str| self.p.measure(s, 11.5, 400).ceil() + 2.0;
        let w = wide(site).min(r.w * 0.5);
        let mut site = site.to_string();
        // The end of an address tells whose it is.
        while wide(&site) > w && !site.contains(' ') && site.chars().count() > 2 {
            site = format!("…{}", site.chars().skip(2).collect::<String>());
        }
        let t = (self.p.measure(title, size, 600).ceil() + 2.0).min(r.w - w - 8.0);
        self.text(title, rect(r.x, r.y, t, r.h), size, 600, self.c.text);
        self.text(&site, rect(r.x + t + 8.0, r.y + 1.0, w, r.h), 11.5, 400, self.c.dim);
    }
    /// Who a notification is from: their picture with the app in the corner, or just the app.
    pub fn sender(&self, n: &smooth_platform::notify::Note, r: Rect) {
        let app = if n.aumid.is_empty() { IconRef::Glyph(g::BELL) } else { IconRef::App(self.st.sender(n)) };
        match n.face.as_ref().filter(|_| self.p.sees(r)).and_then(|f| Some((self.st.icon(&format!("{}{}", crate::icons::FACE, f.path))?, f.round))) {
            Some((b, round)) => {
                self.p.image(&b, r, if round { r.h / 2.0 } else { r.h * 0.26 }, 1.0);
                if !n.aumid.is_empty() {
                    let s = (r.h * 0.5).round();
                    self.picture(&app, rect(r.right() - s + 3.0, r.bottom() - s + 3.0, s, s));
                }
            }
            None => self.picture(&app, r),
        }
    }
    pub fn empty(&self, r: Rect, glyph: char, title: &str, sub: &str) {
        let a = r.center(r.w - 40.0, 92.0);
        self.p.icon(glyph, rect(a.x, a.y, a.w, 34.0), 32.0, self.c.faint);
        self.center(title, rect(a.x, a.y + 44.0, a.w, 22.0), 14.5, 600, self.c.text);
        self.center(sub, rect(a.x, a.y + 68.0, a.w, 18.0), 12.5, 400, self.c.dim);
    }
    /// A sign on a small coloured tile, as the icon of a part of the settings.
    pub fn badge(&self, glyph: char, r: Rect, col: Color) {
        if self.c.edge.is_some() {
            return self.p.icon(glyph, r, r.h * 0.68, self.c.text);
        }
        self.p.fill_gradient(r, r.h * 0.29, &[(0.0, col.mix(Color::WHITE, 0.16)), (1.0, col)], false);
        self.p.icon(glyph, r, r.h * 0.58, Color::WHITE);
    }
}

/// In a contrast theme the outline shows the shape, and the fill is the background text is meant for.
fn flat(p: &Painter, c: &Palette, r: Rect, radius: f32, col: Color) {
    p.fill(r, radius, if c.edge.is_some() { c.solid } else { col });
    if let Some(e) = c.edge {
        p.stroke(r, radius, 1.0, e);
    }
}
fn plate(p: &Painter, c: &Palette, r: Rect, radius: f32, col: Color) {
    if c.edge.is_some() {
        return flat(p, c, r, radius, col);
    }
    let lift = col.mix(Color::WHITE, if c.dark { 0.06 } else { 0.22 }).alpha((col.a * 1.18).min(1.0));
    p.fill_gradient(r, radius, &[(0.0, lift), (1.0, col)], false);
    p.rim(r, radius, glint(c));
}
/// Without light on its edge, and round at its ends.
pub fn bare(r: Rect, color: Color) -> Plate {
    Plate { r, radius: r.h / 2.0, color, rim: color.alpha(0.0) }
}
/// The light on the edge of what lies on the glass and is made of it too.
fn glint(c: &Palette) -> Color {
    Color::WHITE.alpha(if c.dark { 0.14 } else { 0.55 })
}

pub fn letter(p: &Painter, c: &Palette, name: &str, r: Rect) {
    flat(p, c, r, r.h * 0.26, c.track);
    let l: String = name.chars().next().unwrap_or('?').to_uppercase().collect();
    p.text(&l, r, Ui::style(r.h * 0.5, 600, c.dim, Align::Center));
}

pub fn draw_sprite(p: &Painter, c: &Palette, d: &Drawn, r: Rect) {
    match d {
        Drawn::Icon(b, o) => p.image_fit(b, r, *o),
        Drawn::Letter(n) => letter(p, c, n, r),
        Drawn::Dot(col) => p.fill(r, r.h / 2.0, *col),
        // Four drops around a point, or four squares; the same in every language.
        Drawn::Mark | Drawn::Squares => {
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let s = r.h * 0.285;
                let q = rect(r.cx() + if dx < 0.0 { -s - 1.0 } else { 1.0 }, r.cy() + if dy < 0.0 { -s - 1.0 } else { 1.0 }, s, s);
                let (round, colour) = match d {
                    Drawn::Squares => (0.0, c.text),
                    _ => (s * 0.38, if (dx * dy > 0.0) != p.mirrored() { c.accent } else { c.accent.mix(c.text, 0.55) }),
                };
                p.fill(q, round, colour);
            }
        }
    }
}

/// `1,5 GB` style, short.
pub fn bytes(n: u64) -> String {
    let n = n as f64;
    let (v, u) = match n {
        n if n >= 1e12 => (n / 1099511627776.0, "TB"),
        n if n >= 1e9 => (n / 1073741824.0, "GB"),
        n if n >= 1e6 => (n / 1048576.0, "MB"),
        _ => (n / 1024.0, "KB"),
    };
    let s = if v >= 100.0 || u == "KB" { format!("{v:.0}") } else { tenths(v) };
    format!("{s} {}", smooth_core::i18n::tr(u))
}
/// With a digit after the point, unless that is a zero: `1.5`, but `80`.
pub fn tenths(v: f64) -> String {
    let s = format!("{v:.1}");
    match s.strip_suffix(".0") {
        Some(whole) => whole.into(),
        None if smooth_core::i18n::decimal_comma() => s.replace('.', ","),
        None => s,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use smooth_core::edit::{Preedit, TextBox};
    use windows::System::DispatcherQueueController;
    use windows::Win32::System::WinRT::*;

    /// Draws views out of sight, to see what they record.
    pub struct Easel {
        gfx: Rc<smooth_compose::Gfx>,
        _queue: DispatcherQueueController,
    }
    impl Easel {
        pub fn new() -> Self {
            // Every test has a thread of its own. When the last one that draws ends, Windows unloads the compositor, although some of its
            // own threads are still in it, and a test that takes longer dies with them. Somebody using COM all the time keeps it.
            static STAYS: std::sync::Once = std::sync::Once::new();
            STAYS.call_once(|| {
                let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
            });
            // The compositor wants a queue on its thread.
            let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
            Self { gfx: smooth_compose::Gfx::new().unwrap(), _queue }
        }
        pub fn draw(&self, st: &State, ctx: Ctx, (w, h): (f32, f32), view: impl FnOnce(&mut Ui)) -> Out {
            let mut out = Out::default();
            let paint = |p: &mut Painter| {
                p.inner(rect(0.0, 0.0, w, h), |p| {
                    let mut ui = Ui::new(p, st, ctx);
                    view(&mut ui);
                    out = ui.done();
                })
            };
            self.gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1.0, paint).unwrap();
            out
        }
    }
    pub fn state() -> State {
        State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None })
    }
    pub fn screen(h: f32) -> Ctx {
        Ctx { apps: 0, monitor: 0, w: 1920.0, h }
    }

    #[test]
    fn the_plus_adds_what_was_typed() {
        let easel = Easel::new();
        let mut st = state();
        // Whether a click on the sign adds, and one on the text beside it.
        let adds = |st: &State, glyph| {
            let out = easel.draw(st, screen(1080.0), (300.0, 40.0), |ui| ui.field(rect(0.0, 0.0, 300.0, 40.0), Field::Agenda, "Add", Some(glyph), 13.0));
            [23.0, 60.0].map(|x| out.spots.iter().rfind(|s| s.r.contains(x, 20.0)).is_some_and(|s| matches!(s.act, Act::Submit(Field::Agenda))))
        };
        assert_eq!(adds(&st, g::ADD), [false, false], "nothing to add yet");
        st.drafts.insert(Field::Agenda, TextBox::new("  "));
        assert_eq!(adds(&st, g::ADD), [false, false]);
        st.drafts.insert(Field::Agenda, TextBox::new("lunch 13:00"));
        assert_eq!(adds(&st, g::ADD), [true, false]);
        assert_eq!(adds(&st, g::SEARCH), [false, false], "only a plus adds");
        // An input method is not done with the word.
        st.drafts.get_mut(&Field::Agenda).unwrap().preedit = Some(Preedit { text: "に".into(), cursor: 1 });
        assert_eq!(adds(&st, g::ADD), [false, false]);
    }
    #[test]
    fn from_right_to_left_all_is_where_it_is_seen() {
        let easel = Easel::new();
        let mut st = state();
        let all = rect(0.0, 0.0, 300.0, 40.0);
        let view = |ui: &mut Ui| {
            let mut a = all;
            ui.spot(a.cut_left(50.0), "first", 8.0, Act::Focus);
            let song = a.cut_right(100.0);
            ui.spot(ui.fixed(rect(song.x, 0.0, 10.0, 40.0), song), "begins", 0.0, Act::Focus);
            ui.out.body = Some((a, 80.0));
        };
        let places = |st: &State| {
            let out = easel.draw(st, screen(1080.0), (300.0, 40.0), view);
            (out.spots[0].r.x, out.spots[1].r.x, out.body.unwrap().0.x)
        };
        assert_eq!(places(&st), (0.0, 200.0, 50.0));
        st.rtl = true;
        assert_eq!(places(&st), (250.0, 0.0, 100.0), "a song still begins on the left of its place");
    }
    #[test]
    fn a_picture_that_has_risen_is_left_out_where_it_was() {
        let easel = Easel::new();
        let mut st = state();
        let (at, icon) = (rect(12.0, 6.0, 28.0, 28.0), IconRef::App("a".into()));
        for rtl in [false, true] {
            st.rtl = rtl;
            let out = easel.draw(&st, screen(1080.0), (300.0, 40.0), |ui| {
                ui.spot(rect(0.0, 0.0, 100.0, 40.0), "a", 8.0, Act::Focus);
                ui.rises(at, icon.clone());
            });
            let risen = out.spots[0].icon.clone().unwrap();
            assert_eq!(risen.0.x, if rtl { 260.0 } else { 12.0 }, "where it is seen");
            easel.draw(&st, screen(1080.0), (300.0, 40.0), |ui| {
                assert!(!ui.has_risen(&icon, at));
                ui.risen = vec![risen];
                assert!(ui.has_risen(&icon, at));
                assert!(!ui.has_risen(&IconRef::App("b".into()), at), "another one has come to its place");
            });
        }
    }
    #[test]
    fn the_caret_goes_the_way_the_text_is_read() {
        let easel = Easel::new();
        let mut st = state();
        st.field = Some(Field::Agenda);
        let mut caret = |rtl: bool, text: &str, at: usize| {
            let mut t = TextBox::new(text);
            t.place(at, false);
            st.rtl = rtl;
            st.drafts.insert(Field::Agenda, t);
            easel.draw(&st, screen(1080.0), (300.0, 40.0), |ui| ui.edit(rect(0.0, 0.0, 300.0, 40.0), Field::Agenda, "", 13.0)).caret.unwrap()
        };
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.1, "{a} is not {b}");
        for (text, rtl) in [("lunch 13:00", false), ("غداء 13:00", true)] {
            let (n, wide) = (text.chars().count(), sh.typed(text, 13.0, 400, rtl));
            // The first letter is on one side, the end on the other.
            let ends = if rtl { [wide, 0.0] } else { [0.0, wide] };
            near(caret(false, text, 0).x, ends[0]);
            near(caret(false, text, n).x, ends[1]);
            // In a mirrored layout the text stands at the right edge, but is itself what it was.
            near(caret(true, text, 0).right(), 300.0 - wide + ends[0]);
            near(caret(true, text, n).right(), 300.0 - wide + ends[1]);
        }
        // A click puts it back where it stood.
        for (text, rtl) in [("lunch 13:00", false), ("سلام بر همه", true), ("مرحبا", true)] {
            for i in 0..=text.chars().count() {
                assert_eq!(sh.char_at(text, 13.0, 400, sh.caret_at(text, 13.0, 400, i, rtl), rtl), i, "{text}");
            }
            assert_eq!(sh.pieces(text, 13.0, 400, (0, 3), rtl).len(), 1);
        }
        // A name in Latin letters is marked in a piece of its own.
        assert!(sh.pieces("هذا Smooth هنا", 13.0, 400, (2, 6), true).len() > 1);
        assert_eq!(sh.pieces("Smooth", 13.0, 400, (2, 2), false), []);
    }
}
