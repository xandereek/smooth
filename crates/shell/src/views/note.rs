//! A notification on a card of its own, in a corner of the screen.
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::{Align, TextStyle};
use smooth_core::color::Color;
use smooth_core::i18n::{pair, tr};
use smooth_core::{rect, Rect};

const W: f32 = 360.0;
/// Where the words begin, and how wide they may be.
const X: f32 = 66.0;
const WORDS: f32 = W - X - 18.0;
const TOP: f32 = 54.0;
/// Four lines.
const MOST: f32 = 68.0;

/// What it says, and where a click on it leads.
pub fn whole(t: &Toast) -> (String, Act) {
    let act = match &t.to {
        To::Sender | To::Flash | To::Timer(_) | To::Event(_) => Act::NoteOpen(t.note.id),
        To::Thread(id) => Act::Agent(id.clone()),
        To::File(p) if smooth_core::downloads::starts_something(p) => Act::Reveal(p.clone()),
        To::File(p) => Act::Url(p.clone()),
        To::Update => Act::Open(What::Update),
    };
    (pair(t.note.whole_sender(), format!("{}. {}", t.note.title, t.note.body)), act)
}
/// A right click on it leads to a menu about whoever sent it, if that is not us.
pub fn about(st: &State, n: &smooth_platform::notify::Note, flash: bool) -> Option<Act> {
    (!n.aumid.is_empty()).then(|| Act::Open(What::Menu(Menu::Sender(st.sender(n), flash))))
}
/// What else can be done about it: the words on the button, what they mean, and how wide it is.
pub fn extra(sh: &Shared, t: &Toast) -> Option<(String, &'static str, Act, f32)> {
    let (label, name, act) = match &t.to {
        To::Timer(_) => (format!("+5 {}", tr("min")), tr("Five more minutes"), Act::Snooze),
        To::Event(Some(link)) => (tr("Join").into(), tr("Join"), Act::Join(link.clone())),
        _ => return None,
    };
    let w = sh.measure(&label, 13.0, 600, None).0.ceil() + 24.0;
    Some((label, name, act, w))
}
/// Who it is from, or the file or the colour it is about.
pub fn face(ui: &mut Ui, t: &Toast, r: Rect) {
    let n = &t.note;
    if let To::File(p) = &t.to {
        return ui.picture(&IconRef::File(p.clone()), r.center(32.0, 32.0));
    }
    match Color::parse(&n.body) {
        _ if !n.aumid.is_empty() || n.face.is_some() => ui.sender(n, r.center(34.0, 34.0)),
        Some(picked) => ui.p.fill(r.center(30.0, 30.0), 9.0, picked),
        None if n.app == smooth_core::APP => super::welcome::mark(ui, r.center(26.0, 26.0)),
        None => ui.p.icon(g::BELL, r, 20.0, ui.c.dim),
    }
}

pub fn size(st: &State, sh: &Shared, monitor: isize) -> (f32, f32) {
    if st.pulled(monitor).is_some() {
        return super::bar::message_size(st, sh);
    }
    card_size(st, sh)
}
pub fn card_size(st: &State, sh: &Shared) -> (f32, f32) {
    let body = st.toast.as_ref().map_or("", |t| &t.note.body);
    let h = if body.is_empty() { 0.0 } else { sh.measure(body, 12.5, 400, Some(WORDS)).1.min(MOST).ceil() + 1.0 };
    (W, TOP + h + 14.0)
}
pub fn draw(ui: &mut Ui) {
    let (st, c, a) = (ui.st, ui.c, ui.p.area());
    let Some(t) = &st.toast else { return };
    let n = &t.note;
    let (label, act) = whole(t);
    let s = ui.spot(a, &label, super::radius(st, &What::Note, (a.w, a.h)), act);
    s.take = super::bar::offered(st);
    s.alt = about(st, n, t.to == To::Flash).unwrap_or(Act::None);
    // Out of the pill it is still the same one.
    if st.pulled(ui.ctx.monitor).is_some() {
        return super::bar::draw_message(ui);
    }
    face(ui, t, rect(16.0, 16.0, 36.0, 36.0));
    ui.text(&n.app, rect(X, 13.0, WORDS - 58.0, 17.0), 11.5, 600, c.dim);
    ui.headline(if n.title.is_empty() { &n.app } else { &n.title }, n.source.as_deref(), rect(X, 31.0, WORDS, 20.0), 13.5);
    ui.p.text(&n.body, rect(X, TOP, WORDS, a.h - TOP - 14.0), TextStyle { size: 12.5, weight: 400, align: Align::Left, color: c.dim, wrap: true });
    if let Some((label, name, act, w)) = extra(ui.p.shared(), t) {
        ui.button(rect(a.w - w - 14.0, a.h - 42.0, w, 28.0), None, &label, Kind::Normal, act).label = name.into();
    }
    ui.icon_button(rect(a.w - 38.0, 8.0, 28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
    if let To::File(p) = &t.to {
        ui.icon_button(rect(a.w - 68.0, 8.0, 28.0, 28.0), g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone()));
    }
}

/// A card in the list, the gap to the next, and how far those behind it look out below.
const CARD: f32 = 68.0;
pub const BETWEEN: f32 = 8.0;
const EDGE: f32 = 6.0;
pub const ROW: f32 = CARD + BETWEEN;
pub fn row_height(row: &NoteRow) -> f32 {
    ROW + if stacked(row) { EDGE } else { 0.0 }
}
fn stacked(row: &NoteRow) -> bool {
    !row.open && !row.behind.is_empty()
}
/// One of them in the list, or the newest of a sender on top of the others.
pub fn row(ui: &mut Ui, row: &NoteRow, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let n = &st.notes[row.i];
    let card = rect(r.x, r.y, r.w, CARD);
    if stacked(row) && r.h > ROW {
        ui.p.clip(rect(card.x, card.bottom(), card.w, EDGE + 1.0));
        ui.plate(rect(card.x + 14.0, card.y, card.w - 28.0, CARD + EDGE), MODULE - 4.0, c.card);
        ui.p.unclip();
    }
    ui.plate(card, MODULE, c.card);
    ui.spot(card, &pair(n.whole_sender(), format!("{}. {}", n.title, n.body)), MODULE, Act::NoteOpen(n.id)).alt = about(st, n, false).unwrap_or(Act::None);
    let mut r = card.inset(14.0, 0.0);
    ui.sender(n, r.cut_left(38.0).center(36.0, 36.0));
    r.cut_left(12.0);
    // The cross comes with the pointer and takes the place of the time.
    let close = rect(card.right() - 36.0, card.y + 6.0, 28.0, 28.0);
    let label = if stacked(row) { tr("Dismiss all") } else { tr("Dismiss") };
    if st.pointed_note == Some(n.id) {
        ui.p.circle(close.cx(), close.cy(), 12.0, c.track);
        ui.p.icon(g::CLOSE, close, 10.0, c.text);
    } else {
        ui.right(&super::home::ago(st, n.at), rect(r.right() - 64.0, card.y + 11.0, 64.0, 18.0), 11.5, 400, c.dim);
    }
    ui.spot(close, label, 14.0, row.dismiss(n.id)).tip = Some(label.into());
    let body = if n.body.is_empty() { n.app.clone() } else { n.body.replace('\n', " ") };
    let mut words = rect(r.x, card.y + 29.0, r.w - 4.0, 32.0);
    if let Some(from) = &row.group {
        let b = words.cut_right(44.0);
        let b = rect(card.right() - 48.0, b.y + 5.0, 40.0, 26.0);
        let (label, says) = if row.open { (tr("Only the newest"), "–".to_string()) } else { (tr("Show all of them"), format!("+{}", row.behind.len())) };
        ui.center(&says, b, 11.5, 600, c.dim);
        let s = ui.spot(b, label, 13.0, Act::Unfold(from.clone()));
        (s.detail, s.tip) = (n.app.clone(), Some(label.into()));
    }
    // With a single line both are in the middle.
    let low = if ui.p.measure(&body, 12.0, 400) <= words.w { 7.0 } else { 0.0 };
    ui.headline(&n.title, n.source.as_deref(), rect(r.x, card.y + 10.0 + low, r.w - 70.0, 20.0), 13.0);
    ui.p.text(&body, words.offset(0.0, low), TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
}
