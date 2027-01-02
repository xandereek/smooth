//! Pure logic for Google OAuth 2.0 (PKCE loopback) and 2-way Google Calendar + Google Tasks sync.
//! Zero network or OS dependencies; everything here is unit-tested.
use crate::date::{Date, DAY};
use crate::ics::{self, Event};
use crate::store::Todo;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Least-privilege OAuth scopes: read/write calendar events and Google Tasks only.
pub const SCOPES: &str = "https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/tasks";
pub const AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
pub const CALENDAR_API: &str = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
pub const TASKS_API: &str = "https://tasks.googleapis.com/tasks/v1/lists/@default/tasks";

/// Sealed credentials and OAuth tokens for a connected Google account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GoogleToken {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    pub access_token: String,
    /// UTC epoch seconds when `access_token` expires.
    pub expires_at: i64,
    /// Primary Google Calendar email address (shown in Settings).
    pub email: String,
}

/// An event synced from Google Calendar, carrying its remote event ID for deletion.
#[derive(Clone, Debug, PartialEq)]
pub struct GoogleEvent {
    pub id: String,
    pub event: Event,
}

/// Result of parsing an OAuth loopback redirect request line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Callback {
    Code { code: String, state: String },
    Error(String),
}

/// Standard RFC 6234 SHA-256 digest (32 bytes), used for PKCE `S256` code challenge.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity((data.len() + 9 + 63) & !63);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (dst, add) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *dst = dst.wrapping_add(add);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// RFC 4648 URL-safe Base64 without padding.
pub fn base64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        }
    }
    out
}

/// Compute PKCE `S256` challenge from a verifier string (`BASE64URL(SHA256(verifier))`).
pub fn pkce_challenge(verifier: &str) -> String {
    base64url(&sha256(verifier.as_bytes()))
}

/// Percent-encode a query or form component per RFC 3986 unreserved characters.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Percent-decode a query parameter (`+` becomes space).
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = |c: u8| match c {
                    b'0'..=b'9' => Some(c - b'0'),
                    b'a'..=b'f' => Some(c - b'a' + 10),
                    b'A'..=b'F' => Some(c - b'A' + 10),
                    _ => None,
                };
                if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Encode `application/x-www-form-urlencoded` body pairs.
pub fn form_body(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v))).collect::<Vec<_>>().join("&")
}

/// Build the Google OAuth 2.0 authorization URL for installed desktop loopback PKCE flow.
pub fn auth_url(client_id: &str, redirect_uri: &str, state: &str, challenge: &str) -> String {
    let query = form_body(&[
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("response_type", "code"),
        ("scope", SCOPES),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "consent"),
    ]);
    format!("{AUTH_ENDPOINT}?{query}")
}

/// Parse the HTTP request line sent to the local OAuth callback listener (`GET /?code=...&state=... HTTP/1.1`).
pub fn parse_callback(request: &str) -> Option<Callback> {
    let line = request.lines().next()?;
    let target = line.split_whitespace().nth(1)?;
    let (_, query) = target.split_once('?')?;
    let (mut code, mut state, mut error) = (None, None, None);
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        match k {
            "code" => code = Some(percent_decode(v)),
            "state" => state = Some(percent_decode(v)),
            "error" => error = Some(percent_decode(v)),
            _ => {}
        }
    }
    if let Some(e) = error {
        return Some(Callback::Error(e));
    }
    Some(Callback::Code { code: code?, state: state.unwrap_or_default() })
}

/// Parse Google's OAuth token exchange / refresh JSON response into an updated `GoogleToken`.
pub fn parse_token_response(json_str: &str, now_utc: i64, base: &GoogleToken) -> Option<GoogleToken> {
    let v: Value = serde_json::from_str(json_str).ok()?;
    let access_token = v.get("access_token")?.as_str()?.to_string();
    if access_token.is_empty() {
        return None;
    }
    let expires_in = v.get("expires_in").and_then(Value::as_i64).unwrap_or(3600).clamp(60, 86_400);
    let refresh_token = v.get("refresh_token").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| base.refresh_token.clone());
    Some(GoogleToken { access_token, refresh_token, expires_at: now_utc + expires_in, ..base.clone() })
}

/// Serialize/deserialize a `GoogleToken` for sealed on-disk storage.
pub fn encode_token(tok: &GoogleToken) -> Result<Vec<u8>, String> {
    serde_json::to_vec(tok).map_err(|e| e.to_string())
}
pub fn decode_token(bytes: &[u8]) -> Option<GoogleToken> {
    serde_json::from_slice(bytes).ok()
}

/// Extract a human-readable error message from a Google OAuth / REST API JSON error body.
pub fn parse_api_error(body: &[u8], status: u32) -> String {
    let text = String::from_utf8_lossy(body);
    if let Ok(v) = serde_json::from_str::<Value>(&text) {
        if let Some(desc) = v.get("error_description").and_then(Value::as_str) {
            return desc.to_string();
        }
        if let Some(msg) = v.get("error").and_then(|e| e.get("message")).and_then(Value::as_str) {
            return msg.to_string();
        }
        if let Some(err) = v.get("error").and_then(Value::as_str) {
            return err.to_string();
        }
    }
    format!("Google returned HTTP {status}")
}

/// Parse the primary calendar's `id` (the user's Google email) from `GET /calendars/primary`.
pub fn parse_primary_email(body: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    v.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Parse a single Google Calendar v3 event response body (`POST /events`).
pub fn parse_single_event(body: &[u8], to_local: impl Fn(i64) -> i64) -> Option<GoogleEvent> {
    let item: Value = serde_json::from_slice(body).ok()?;
    parse_event_item(&item, &to_local)
}

/// Parse a single Google Tasks v1 task response body (`POST /tasks`).
pub fn parse_single_task(body: &[u8], fallback_day: Date) -> Option<Todo> {
    let item: Value = serde_json::from_slice(body).ok()?;
    parse_task_item(&item, fallback_day)
}

/// Parse an RFC 3339 timestamp (`YYYY-MM-DDTHH:MM:SS(.frac)?(Z|[+-]HH:MM)`) into UTC epoch seconds.
pub fn parse_rfc3339_utc(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date_part, rest) = s.split_once(['T', 't', ' '])?;
    let date = Date::parse(date_part)?;
    if rest.len() < 8 {
        return None;
    }
    let hh: i64 = rest.get(0..2)?.parse().ok()?;
    let mm: i64 = rest.get(3..5)?.parse().ok()?;
    let ss: i64 = rest.get(6..8)?.parse().ok()?;
    if rest.as_bytes().get(2) != Some(&b':') || rest.as_bytes().get(5) != Some(&b':') || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    let mut tz = &rest[8..];
    if let Some(after_dot) = tz.strip_prefix('.') {
        let digits = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        tz = &after_dot[digits..];
    }
    let offset = if tz.eq_ignore_ascii_case("Z") {
        0i64
    } else if tz.len() >= 6 && (tz.starts_with('+') || tz.starts_with('-')) && tz.as_bytes()[3] == b':' {
        let sign = if tz.starts_with('-') { -1 } else { 1 };
        let oh: i64 = tz.get(1..3)?.parse().ok()?;
        let om: i64 = tz.get(4..6)?.parse().ok()?;
        if oh > 23 || om > 59 {
            return None;
        }
        sign * (oh * 3600 + om * 60)
    } else {
        return None;
    };
    Some(date.days() * DAY + hh * 3600 + mm * 60 + ss.min(59) - offset)
}

/// Format UTC epoch seconds as RFC 3339 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_rfc3339_utc(utc: i64) -> String {
    let day = Date::of(utc);
    let secs = utc.rem_euclid(DAY);
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    format!("{}T{:02}:{:02}:{:02}Z", day.key(), h, m, s)
}

/// Parse one Google Calendar v3 event JSON object into a `GoogleEvent`.
pub fn parse_event_item(item: &Value, to_local: &impl Fn(i64) -> i64) -> Option<GoogleEvent> {
    if item.get("status").and_then(Value::as_str) == Some("cancelled") {
        return None;
    }
    let id = item.get("id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let title = item.get("summary").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("(No title)").to_string();
    let place = item.get("location").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let start_obj = item.get("start")?;
    let end_obj = item.get("end");
    let (start, end, all_day) = if let Some(dt) = start_obj.get("dateTime").and_then(Value::as_str) {
        let s = to_local(parse_rfc3339_utc(dt)?);
        let e = end_obj.and_then(|o| o.get("dateTime")).and_then(Value::as_str).and_then(parse_rfc3339_utc).map(to_local).unwrap_or(s + 3600);
        (s, e.max(s), false)
    } else {
        let d = start_obj.get("date").and_then(Value::as_str)?;
        let start_day = Date::parse(d)?;
        let end_day = end_obj.and_then(|o| o.get("date")).and_then(Value::as_str).and_then(Date::parse).unwrap_or_else(|| start_day.add(1));
        let s = start_day.at(0);
        let e = end_day.at(0).max(start_day.add(1).at(0));
        (s, e, true)
    };
    let link = item
        .get("hangoutLink")
        .and_then(Value::as_str)
        .filter(|u| u.starts_with("https://"))
        .map(str::to_string)
        .or_else(|| {
            item.get("conferenceData")?.get("entryPoints")?.as_array()?.iter().find_map(|ep| {
                (ep.get("entryPointType").and_then(Value::as_str) == Some("video")).then(|| ep.get("uri").and_then(Value::as_str).filter(|u| u.starts_with("https://")).map(str::to_string)).flatten()
            })
        })
        .or_else(|| item.get("description").and_then(Value::as_str).and_then(ics::meeting).map(str::to_string))
        .or_else(|| ics::meeting(&place).map(str::to_string));
    Some(GoogleEvent { id: id.to_string(), event: Event { title, place, start, end, all_day, link } })
}

/// Parse a Google Calendar v3 `events.list` JSON response.
/// Returns `(events, primary_email_if_present, next_page_token)`.
pub fn parse_events_page(json_str: &str, to_local: impl Fn(i64) -> i64) -> (Vec<GoogleEvent>, Option<String>, Option<String>) {
    let Ok(v) = serde_json::from_str::<Value>(json_str) else { return (vec![], None, None) };
    let email = v.get("summary").and_then(Value::as_str).filter(|s| s.contains('@')).map(str::to_string);
    let next = v.get("nextPageToken").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    let mut out: Vec<GoogleEvent> = v.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(|i| parse_event_item(i, &to_local)).collect();
    out.sort_by_key(|e| e.event.start);
    (out, email, next)
}

/// Parse a Google Calendar v3 `events.list` JSON response. Returns `(events, primary_email_if_present)`.
pub fn parse_events(json_str: &str, to_local: impl Fn(i64) -> i64) -> (Vec<GoogleEvent>, Option<String>) {
    let (events, email, _) = parse_events_page(json_str, to_local);
    (events, email)
}

/// Build the JSON payload for creating a Google Calendar event (`POST /calendars/primary/events`).
pub fn build_event_json(title: &str, day: Date, minutes: Option<i64>, local_to_utc: impl Fn(i64) -> i64) -> String {
    let body = match minutes {
        Some(m) => {
            let start = format_rfc3339_utc(local_to_utc(day.at(m)));
            let end = format_rfc3339_utc(local_to_utc(day.at(m + 60)));
            json!({ "summary": title, "start": { "dateTime": start }, "end": { "dateTime": end } })
        }
        None => {
            json!({ "summary": title, "start": { "date": day.key() }, "end": { "date": day.add(1).key() } })
        }
    };
    body.to_string()
}

/// Raw Google Task item before parent/subtask tree ordering.
#[derive(Clone, Debug, PartialEq)]
pub struct RawTask {
    pub id: String,
    pub parent: Option<String>,
    pub position: String,
    pub todo: Todo,
}

/// Parse one Google Tasks v1 task JSON object into a `Todo`.
pub fn parse_task_item(item: &Value, fallback_day: Date) -> Option<Todo> {
    parse_raw_task(item, fallback_day).map(|r| r.todo)
}

fn parse_raw_task(item: &Value, fallback_day: Date) -> Option<RawTask> {
    if item.get("deleted").and_then(Value::as_bool) == Some(true) || item.get("hidden").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let id = item.get("id")?.as_str()?.trim();
    let text = item.get("title").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() || text.is_empty() {
        return None;
    }
    let done = item.get("status").and_then(Value::as_str) == Some("completed");
    let day = item.get("due").and_then(Value::as_str).and_then(|s| Date::parse(s.get(..10)?)).unwrap_or(fallback_day);
    let parent = item.get("parent").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let position = item.get("position").and_then(Value::as_str).unwrap_or("").to_string();
    Some(RawTask { id: id.to_string(), parent, position, todo: Todo { text: text.to_string(), done, day, google_id: Some(id.to_string()), depth: 0 } })
}

/// Parse one page of a Google Tasks v1 `tasks.list` JSON response.
/// Skips completed tasks so already-finished items do not clutter the active to-do list.
pub fn parse_tasks_page(json_str: &str, fallback_day: Date) -> (Vec<RawTask>, Option<String>) {
    let Ok(v) = serde_json::from_str::<Value>(json_str) else { return (vec![], None) };
    let next = v.get("nextPageToken").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    let items = v.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(|i| parse_raw_task(i, fallback_day)).filter(|r| !r.todo.done).collect();
    (items, next)
}

/// Order raw Google Tasks into a flat display list with subtasks nested directly under their parents.
pub fn order_tasks(mut raw: Vec<RawTask>) -> Vec<Todo> {
    raw.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
    let ids: std::collections::HashSet<&str> = raw.iter().map(|r| r.id.as_str()).collect();
    let mut children: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
    let mut roots = Vec::new();
    for (i, r) in raw.iter().enumerate() {
        match r.parent.as_deref() {
            Some(p) if ids.contains(p) && p != r.id => children.entry(p).or_default().push(i),
            _ => roots.push(i),
        }
    }
    fn walk(idx: usize, depth: u8, raw: &[RawTask], children: &std::collections::HashMap<&str, Vec<usize>>, seen: &mut [bool], out: &mut Vec<Todo>) {
        if seen[idx] {
            return;
        }
        seen[idx] = true;
        let mut todo = raw[idx].todo.clone();
        todo.depth = depth;
        out.push(todo);
        if let Some(kids) = children.get(raw[idx].id.as_str()) {
            for &k in kids {
                walk(k, depth.saturating_add(1), raw, children, seen, out);
            }
        }
    }
    let mut seen = vec![false; raw.len()];
    let mut out = Vec::with_capacity(raw.len());
    for i in roots {
        walk(i, 0, &raw, &children, &mut seen, &mut out);
    }
    for i in 0..raw.len() {
        if !seen[i] {
            walk(i, 0, &raw, &children, &mut seen, &mut out);
        }
    }
    out
}

/// Parse a Google Tasks v1 `tasks.list` JSON response into ordered active tasks + nested subtasks.
pub fn parse_tasks(json_str: &str, fallback_day: Date) -> Vec<Todo> {
    order_tasks(parse_tasks_page(json_str, fallback_day).0)
}

/// Build the JSON payload for creating a Google Task (`POST /lists/@default/tasks`).
pub fn build_task_json(title: &str, day: Date) -> String {
    json!({ "title": title, "due": format!("{}T00:00:00.000Z", day.key()) }).to_string()
}

/// Build the JSON payload for toggling a Google Task's completion state (`PATCH`).
pub fn build_task_patch_json(done: bool) -> String {
    if done {
        json!({ "status": "completed" }).to_string()
    } else {
        json!({ "status": "needsAction", "completed": Value::Null }).to_string()
    }
}

/// Merge remote Google Tasks with local and in-flight todos: keeps every local-only todo (`google_id.is_none()`)
/// and any optimistic `pending:` task whose creation request is still in flight, while replacing synced Google todos.
pub fn merge_todos(existing: &[Todo], remote: Vec<Todo>) -> Vec<Todo> {
    let mut merged: Vec<Todo> = existing.iter().filter(|t| t.google_id.as_deref().is_none_or(|id| id.starts_with("pending:"))).cloned().collect();
    merged.extend(remote);
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_and_pkce_match_rfc_vectors() {
        // RFC 7636 Appendix B test vector for PKCE S256
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(pkce_challenge(verifier), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        // Empty input SHA-256
        let empty = sha256(b"");
        let hex: String = empty.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }

    #[test]
    fn oauth_callback_parses_code_state_and_errors() {
        let req = "GET /?state=abc%20123&code=4%2F0AQlEd8&scope=x HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        assert_eq!(parse_callback(req), Some(Callback::Code { code: "4/0AQlEd8".into(), state: "abc 123".into() }));
        let denied = "GET /?error=access_denied&state=xyz HTTP/1.1\r\n\r\n";
        assert_eq!(parse_callback(denied), Some(Callback::Error("access_denied".into())));
        assert_eq!(parse_callback("GET /favicon.ico HTTP/1.1\r\n"), None);
    }

    #[test]
    fn rfc3339_round_trips_with_offsets() {
        let utc = parse_rfc3339_utc("2026-07-15T14:30:00Z").unwrap();
        assert_eq!(format_rfc3339_utc(utc), "2026-07-15T14:30:00Z");
        assert_eq!(parse_rfc3339_utc("2026-07-15T08:30:00-06:00"), Some(utc));
        assert_eq!(parse_rfc3339_utc("2026-07-15T16:30:00.123+02:00"), Some(utc));
        assert_eq!(parse_rfc3339_utc("not-a-date"), None);
    }

    #[test]
    fn parses_google_calendar_events_and_meeting_links() {
        let json = r#"{
            "summary": "user@gmail.com",
            "items": [
                {
                    "id": "ev1",
                    "summary": "Standup",
                    "location": "Room 2",
                    "hangoutLink": "https://meet.google.com/abc-defg-hij",
                    "start": { "dateTime": "2026-07-15T15:00:00Z" },
                    "end": { "dateTime": "2026-07-15T15:30:00Z" }
                },
                {
                    "id": "ev2",
                    "summary": "Holiday",
                    "start": { "date": "2026-07-16" },
                    "end": { "date": "2026-07-17" }
                },
                {
                    "id": "ev3",
                    "status": "cancelled",
                    "summary": "Canceled",
                    "start": { "date": "2026-07-16" }
                }
            ]
        }"#;
        let (events, email) = parse_events(json, |u| u);
        assert_eq!(email.as_deref(), Some("user@gmail.com"));
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].id, "ev1");
        assert_eq!(events[0].event.title, "Standup");
        assert_eq!(events[0].event.place, "Room 2");
        assert!(!events[0].event.all_day);
        assert_eq!(events[0].event.link.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert_eq!(events[1].id, "ev2");
        assert!(events[1].event.all_day);
    }

    #[test]
    fn builds_timed_and_all_day_event_payloads() {
        let day = Date::new(2026, 7, 15);
        let timed: Value = serde_json::from_str(&build_event_json("Lunch", day, Some(13 * 60), |l| l)).unwrap();
        assert_eq!(timed["summary"], "Lunch");
        assert_eq!(timed["start"]["dateTime"], "2026-07-15T13:00:00Z");
        assert_eq!(timed["end"]["dateTime"], "2026-07-15T14:00:00Z");

        let allday: Value = serde_json::from_str(&build_event_json("Trip", day, None, |l| l)).unwrap();
        assert_eq!(allday["start"]["date"], "2026-07-15");
        assert_eq!(allday["end"]["date"], "2026-07-16");
    }

    #[test]
    fn parses_and_merges_google_tasks_preserving_local_todos() {
        let today = Date::new(2026, 7, 15);
        let json = r#"{
            "items": [
                { "id": "sub2", "parent": "t1", "position": "002", "title": "Oat milk", "status": "needsAction" },
                { "id": "t2", "position": "002", "title": "Done item", "status": "completed" },
                { "id": "t1", "position": "001", "title": "Buy groceries", "status": "needsAction", "due": "2026-07-16T00:00:00.000Z" },
                { "id": "sub1", "parent": "t1", "position": "001", "title": "Eggs", "status": "needsAction" },
                { "id": "t3", "position": "003", "title": "Removed", "deleted": true }
            ]
        }"#;
        let remote = parse_tasks(json, today);
        assert_eq!(remote.len(), 3);
        assert_eq!(remote[0], Todo { text: "Buy groceries".into(), done: false, day: Date::new(2026, 7, 16), google_id: Some("t1".into()), depth: 0 });
        assert_eq!(remote[1], Todo { text: "Eggs".into(), done: false, day: today, google_id: Some("sub1".into()), depth: 1 });
        assert_eq!(remote[2], Todo { text: "Oat milk".into(), done: false, day: today, google_id: Some("sub2".into()), depth: 1 });

        let local = vec![
            Todo { text: "Local note".into(), done: false, day: today, google_id: None, depth: 0 },
            Todo { text: "Creating now".into(), done: false, day: today, google_id: Some("pending:1".into()), depth: 0 },
            Todo { text: "Old synced".into(), done: false, day: today, google_id: Some("old".into()), depth: 0 },
        ];
        let merged = merge_todos(&local, remote);
        assert_eq!(merged.len(), 5);
        assert_eq!(merged[0].text, "Local note");
        assert_eq!(merged[1].google_id.as_deref(), Some("pending:1"));
        assert_eq!(merged[2].google_id.as_deref(), Some("t1"));
        assert_eq!((merged[3].text.as_str(), merged[3].depth), ("Eggs", 1));
        assert_eq!((merged[4].text.as_str(), merged[4].depth), ("Oat milk", 1));
    }
}
