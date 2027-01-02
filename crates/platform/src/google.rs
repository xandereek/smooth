//! Google OAuth 2.0 (PKCE loopback) sign-in, DPAPI-sealed token storage, and 2-way Calendar + Tasks sync.
//! Zero background threads or sockets when disconnected or idle.
use crate::{util, vault, web};
use smooth_core::date::Date;
use smooth_core::google::{self, Callback, GoogleEvent, GoogleToken};
use smooth_core::store::Todo;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};

const TOKEN_FILE: &str = "google.bin";
const API_LIMIT: usize = 4 << 20;

/// Serializes token reads/refreshes so concurrent sync/mutation jobs never race on `google.bin`.
static TOKEN_LOCK: Mutex<()> = Mutex::new(());

/// Combined result of a Google sync cycle.
#[derive(Clone, Debug, Default)]
pub struct SyncData {
    pub email: Option<String>,
    pub events: Option<Vec<GoogleEvent>>,
    pub todos: Option<Vec<Todo>>,
}

fn token_path() -> PathBuf {
    util::data_dir().join(TOKEN_FILE)
}

fn random_bytes(buf: &mut [u8]) -> Result<(), String> {
    unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().map_err(|e| format!("RNG error: {e}"))
}

fn load_token() -> Option<GoogleToken> {
    let bytes = vault::read(token_path()).ok()?;
    let tok = google::decode_token(&bytes)?;
    (!tok.refresh_token.is_empty() && !tok.client_id.is_empty()).then_some(tok)
}

fn save_token(tok: &GoogleToken) -> Result<(), String> {
    let json = google::encode_token(tok)?;
    smooth_core::store::write_atomic(&token_path(), &vault::seal(json)).map_err(|e| format!("Could not save Google token: {e}"))
}

/// Returns the connected Google account email (or `"Google account"`) if a sealed token exists on disk.
/// Does zero network I/O.
pub fn connected_account() -> Option<String> {
    let _guard = TOKEN_LOCK.lock().ok()?;
    let tok = load_token()?;
    Some(if tok.email.is_empty() { "Google account".into() } else { tok.email })
}

/// Removes the sealed Google OAuth token from disk.
pub fn disconnect() {
    let _guard = TOKEN_LOCK.lock();
    let _ = std::fs::remove_file(token_path());
}

fn extract_error(body: &[u8], status: u32) -> String {
    google::parse_api_error(body, status)
}

/// Run an interactive PKCE loopback OAuth 2.0 sign-in in the user's default browser.
/// Opens an ephemeral `127.0.0.1` listener only while waiting for Google's redirect (up to 3 minutes).
pub fn sign_in(client_id: &str, client_secret: &str) -> Result<String, String> {
    let client_id = client_id.trim();
    let client_secret = client_secret.trim();
    if client_id.is_empty() {
        return Err("Enter your Google OAuth Client ID first".into());
    }

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Could not open local callback port: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;

    let mut verifier_raw = [0u8; 32];
    let mut state_raw = [0u8; 16];
    random_bytes(&mut verifier_raw)?;
    random_bytes(&mut state_raw)?;
    let verifier = google::base64url(&verifier_raw);
    let state = google::base64url(&state_raw);
    let challenge = google::pkce_challenge(&verifier);
    let redirect_uri = format!("http://127.0.0.1:{port}");
    let url = google::auth_url(client_id, &redirect_uri, &state, &challenge);

    if !util::open(&url) {
        return Err("Could not open your browser for Google sign-in".into());
    }

    let deadline = Instant::now() + Duration::from_secs(180);
    let code = loop {
        if Instant::now() >= deadline {
            return Err("Google sign-in timed out".into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let Some(cb) = google::parse_callback(&req) else {
                    let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                    continue;
                };
                match cb {
                    Callback::Code { code, state: got_state } if got_state == state => {
                        let html = "<!doctype html><html><body style='font-family:Segoe UI,sans-serif;background:#111;color:#eee;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='text-align:center'><h2>Connected to Smooth</h2><p style='opacity:.75'>You can close this tab and return to Smooth.</p></div></body></html>";
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
                        let _ = stream.write_all(resp.as_bytes());
                        break code;
                    }
                    Callback::Code { .. } => {
                        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nInvalid state");
                        return Err("Google sign-in state mismatch".into());
                    }
                    Callback::Error(e) => {
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nGoogle sign-in was cancelled. You can close this tab.");
                        return Err(format!("Google sign-in cancelled ({e})"));
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("Callback error: {e}")),
        }
    };
    drop(listener);

    let mut pairs = vec![("code", code.as_str()), ("client_id", client_id), ("redirect_uri", redirect_uri.as_str()), ("grant_type", "authorization_code"), ("code_verifier", verifier.as_str())];
    if !client_secret.is_empty() {
        pairs.push(("client_secret", client_secret));
    }
    let body = google::form_body(&pairs);
    let resp = web::request("POST", google::TOKEN_ENDPOINT, &[("Content-Type", "application/x-www-form-urlencoded")], Some(body.as_bytes()), 1 << 20).map_err(|e| e.message())?;
    if resp.status != 200 {
        return Err(extract_error(&resp.body, resp.status));
    }
    let base = GoogleToken { client_id: client_id.to_string(), client_secret: client_secret.to_string(), ..Default::default() };
    let mut tok = google::parse_token_response(&String::from_utf8_lossy(&resp.body), util::now(), &base).ok_or_else(|| "Unexpected token response from Google".to_string())?;
    if tok.refresh_token.is_empty() {
        return Err("Google did not return a refresh token; remove Smooth in your Google account security settings and try again".into());
    }

    // Fetch primary calendar metadata to identify the signed-in email without requiring extra scopes.
    let auth = format!("Bearer {}", tok.access_token);
    if let Ok(r) = web::request("GET", "https://www.googleapis.com/calendar/v3/calendars/primary", &[("Authorization", &auth)], None, 1 << 16) {
        if r.status == 200 {
            if let Some(id) = google::parse_primary_email(&r.body) {
                tok.email = id;
            }
        }
    }

    let email = if tok.email.is_empty() { "Google account".into() } else { tok.email.clone() };
    let _guard = TOKEN_LOCK.lock().map_err(|_| "Token lock poisoned".to_string())?;
    save_token(&tok)?;
    Ok(email)
}

fn refresh_locked(tok: &GoogleToken) -> Result<GoogleToken, String> {
    let mut pairs = vec![("client_id", tok.client_id.as_str()), ("refresh_token", tok.refresh_token.as_str()), ("grant_type", "refresh_token")];
    if !tok.client_secret.is_empty() {
        pairs.push(("client_secret", tok.client_secret.as_str()));
    }
    let body = google::form_body(&pairs);
    let resp = web::request("POST", google::TOKEN_ENDPOINT, &[("Content-Type", "application/x-www-form-urlencoded")], Some(body.as_bytes()), 1 << 20).map_err(|e| e.message())?;
    if resp.status != 200 {
        return Err(extract_error(&resp.body, resp.status));
    }
    let next = google::parse_token_response(&String::from_utf8_lossy(&resp.body), util::now(), tok).ok_or_else(|| "Unexpected token refresh response".to_string())?;
    save_token(&next)?;
    Ok(next)
}

fn access_token(force_refresh: bool) -> Result<GoogleToken, String> {
    let _guard = TOKEN_LOCK.lock().map_err(|_| "Token lock poisoned".to_string())?;
    let tok = load_token().ok_or_else(|| "Google account not connected".to_string())?;
    if !force_refresh && !tok.access_token.is_empty() && util::now() < tok.expires_at - 60 {
        return Ok(tok);
    }
    refresh_locked(&tok)
}

fn authed_request(method: &str, url: &str, body: Option<&[u8]>) -> Result<web::Response, String> {
    let tok = access_token(false)?;
    let auth = format!("Bearer {}", tok.access_token);
    let mut headers = vec![("Authorization", auth.as_str())];
    if body.is_some() {
        headers.push(("Content-Type", "application/json"));
    }
    let resp = web::request(method, url, &headers, body, API_LIMIT).map_err(|e| e.message())?;
    if resp.status != 401 {
        return Ok(resp);
    }
    let tok = access_token(true)?;
    let auth = format!("Bearer {}", tok.access_token);
    let mut headers = vec![("Authorization", auth.as_str())];
    if body.is_some() {
        headers.push(("Content-Type", "application/json"));
    }
    web::request(method, url, &headers, body, API_LIMIT).map_err(|e| e.message())
}

/// Sync Google Calendar events and/or Google Tasks using the sealed OAuth token.
pub fn sync(calendar: bool, tasks: bool) -> Result<SyncData, String> {
    let mut out = SyncData::default();
    let today = Date::of(util::local_now());
    if calendar {
        let min = google::format_rfc3339_utc(util::from_local(today.add(-30).at(0)));
        let max = google::format_rfc3339_utc(util::from_local(today.add(180).at(0)));
        let base = format!("{}?singleEvents=true&orderBy=startTime&maxResults=250&timeMin={}&timeMax={}", google::CALENDAR_API, google::percent_encode(&min), google::percent_encode(&max));
        let mut all_events = Vec::new();
        let mut page_token: Option<String> = None;
        for _ in 0..5 {
            let url = match &page_token {
                Some(tok) => format!("{base}&pageToken={}", google::percent_encode(tok)),
                None => base.clone(),
            };
            let resp = authed_request("GET", &url, None)?;
            if resp.status != 200 {
                return Err(extract_error(&resp.body, resp.status));
            }
            let (events, email, next) = google::parse_events_page(&String::from_utf8_lossy(&resp.body), util::to_local);
            all_events.extend(events);
            if out.email.is_none() {
                out.email = email;
            }
            page_token = next;
            if page_token.is_none() {
                break;
            }
        }
        all_events.sort_by_key(|e| e.event.start);
        out.events = Some(all_events);
    }
    if tasks {
        // Fetch only active tasks (skipping already-completed history) and follow pagination so subtasks are never truncated.
        let base = format!("{}?showCompleted=false&showHidden=false&maxResults=100", google::TASKS_API);
        let mut raw_tasks = Vec::new();
        let mut page_token: Option<String> = None;
        for _ in 0..5 {
            let url = match &page_token {
                Some(tok) => format!("{base}&pageToken={}", google::percent_encode(tok)),
                None => base.clone(),
            };
            let resp = authed_request("GET", &url, None)?;
            if resp.status != 200 {
                return Err(extract_error(&resp.body, resp.status));
            }
            let (page, next) = google::parse_tasks_page(&String::from_utf8_lossy(&resp.body), today);
            raw_tasks.extend(page);
            page_token = next;
            if page_token.is_none() {
                break;
            }
        }
        out.todos = Some(google::order_tasks(raw_tasks));
    }
    Ok(out)
}

/// Create a new event on the user's primary Google Calendar.
pub fn create_event(title: &str, day: Date, minutes: Option<i64>) -> Result<GoogleEvent, String> {
    let payload = google::build_event_json(title, day, minutes, util::from_local);
    let resp = authed_request("POST", google::CALENDAR_API, Some(payload.as_bytes()))?;
    if !(200..300).contains(&resp.status) {
        return Err(extract_error(&resp.body, resp.status));
    }
    google::parse_single_event(&resp.body, util::to_local).ok_or_else(|| "Unexpected calendar response".into())
}

/// Delete an event from the user's primary Google Calendar.
pub fn delete_event(event_id: &str) -> Result<(), String> {
    let url = format!("{}/{}", google::CALENDAR_API, google::percent_encode(event_id));
    let resp = authed_request("DELETE", &url, None)?;
    if (200..300).contains(&resp.status) || resp.status == 404 || resp.status == 410 {
        Ok(())
    } else {
        Err(extract_error(&resp.body, resp.status))
    }
}

/// Create a new task in the user's default Google Tasks list.
pub fn create_task(title: &str, day: Date) -> Result<Todo, String> {
    let payload = google::build_task_json(title, day);
    let resp = authed_request("POST", google::TASKS_API, Some(payload.as_bytes()))?;
    if !(200..300).contains(&resp.status) {
        return Err(extract_error(&resp.body, resp.status));
    }
    google::parse_single_task(&resp.body, day).ok_or_else(|| "Unexpected tasks response".into())
}

/// Update completion status of a Google Task.
pub fn set_task_done(task_id: &str, done: bool) -> Result<(), String> {
    let url = format!("{}/{}", google::TASKS_API, google::percent_encode(task_id));
    let payload = google::build_task_patch_json(done);
    let resp = authed_request("PATCH", &url, Some(payload.as_bytes()))?;
    if (200..300).contains(&resp.status) {
        Ok(())
    } else {
        Err(extract_error(&resp.body, resp.status))
    }
}

/// Delete a task from the user's default Google Tasks list.
pub fn delete_task(task_id: &str) -> Result<(), String> {
    let url = format!("{}/{}", google::TASKS_API, google::percent_encode(task_id));
    let resp = authed_request("DELETE", &url, None)?;
    if (200..300).contains(&resp.status) || resp.status == 404 || resp.status == 410 {
        Ok(())
    } else {
        Err(extract_error(&resp.body, resp.status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_local_inverts_to_local() {
        let utc = 1_784_124_000; // 2026-07-15T14:00:00Z
        let local = util::to_local(utc);
        assert_eq!(util::from_local(local), utc);
    }

    #[test]
    fn random_bytes_produces_non_zero_entropy() {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        random_bytes(&mut a).unwrap();
        random_bytes(&mut b).unwrap();
        assert_ne!(a, [0u8; 32]);
        assert_ne!(a, b);
    }
}
