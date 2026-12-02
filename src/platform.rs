//! src/platform.rs — native integration surface for Ivrit (Rune app).
//!
//! Wraps the Objective-C bridge in `native/macos.m` (compiled into this crate
//! by `build.rs` via the `cc` crate, linked against Cocoa + UserNotifications).
//!
//! Contract with the host main thread (no bridge-owned threads exist):
//!   * call [`initialize`] before or at startup,
//!   * call [`poll_action`] once a second from the main thread; it also drains
//!     deferred dock/menu maintenance; winit owns AppKit event dispatch,
//!   * dispatch the returned [`Action`]:
//!       - Read / Review → order front (native side already does) THEN focus(true),
//!       - Sessions → the native side orders the main window front, but stays
//!         out of focus mode,
//!       - Pause(minutes) → schedule; Resume cancels; Quit exits.
//!   * suppress the automatic review panel unless [`notifications_authorized`]
//!     (or a [`notify`] probe) says notifications can actually be delivered —
//!     the warning dialog must always come first,
//!   * [`request_notifications`] only on explicit user action,
//!   * [`begin_choose_decks`] starts a non-modal panel, and
//!     [`poll_chosen_decks`] retrieves selected paths or cancellation.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};

/// Action produced by the native dock menu, polled once a second. Numeric
/// codes 1..8 must stay in sync with the `IVRIT_ACTION_*` enum in native/macos.m.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Read,
    Review,
    Sessions,
    /// Pause the session for N minutes (30/60/90 from the native menu).
    Pause(u32),
    Resume,
    Quit,
    FocusDismissed,
}

const ACTION_READ: c_int = 1;
const ACTION_REVIEW: c_int = 2;
const ACTION_SESSIONS: c_int = 3;
const ACTION_PAUSE30: c_int = 4;
const ACTION_PAUSE60: c_int = 5;
const ACTION_PAUSE90: c_int = 6;
const ACTION_RESUME: c_int = 7;
const ACTION_QUIT: c_int = 8;

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn ivrit_init() -> c_int;
    fn ivrit_available() -> c_int;
    fn ivrit_poll_action() -> c_int;
    fn ivrit_focus(on: c_int);
    fn ivrit_hide_main();
    fn ivrit_compact(on: c_int);
    fn ivrit_notifications_authorized() -> c_int;
    fn ivrit_notification_status() -> c_int;
    fn ivrit_notify(title: *const c_char, body: *const c_char) -> c_int;
    fn ivrit_request_notifications() -> c_int;
    /// Returns a malloc'd UTF-8 JSON array of chosen paths, or NULL on failure
    /// (e.g. called off the main thread). Free with `ivrit_free_string`.
    fn ivrit_begin_choose_decks() -> c_int;
    fn ivrit_poll_choose_decks() -> *mut c_char;
    fn ivrit_free_string(pointer: *mut c_char);
}

fn action_from_code(code: c_int) -> Option<Action> {
    match code {
        ACTION_READ => Some(Action::Read),
        ACTION_REVIEW => Some(Action::Review),
        ACTION_SESSIONS => Some(Action::Sessions),
        ACTION_PAUSE30 => Some(Action::Pause(30)),
        ACTION_PAUSE60 => Some(Action::Pause(60)),
        ACTION_PAUSE90 => Some(Action::Pause(90)),
        ACTION_RESUME => Some(Action::Resume),
        ACTION_QUIT => Some(Action::Quit),
        9 => Some(Action::FocusDismissed),
        _ => None,
    }
}

/// Register intent with the native bridge and warm up the notification
/// authorization cache. Must be called on the main thread. Idempotent.
pub fn initialize() {
    #[cfg(target_os = "macos")]
    {
        unsafe {
            let _ = ivrit_init();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Non-macOS: no native integration available.
    }
}

/// True once the native dock/menu bridge is live on macOS.
pub fn available() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe { ivrit_available() == 1 }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Poll the native action queue; call from the main thread once a second.
/// `None` means no action pending. Also drives dock placement, hover menu and
/// focus-backdrop maintenance on macOS.
pub fn poll_action() -> Option<Action> {
    #[cfg(target_os = "macos")]
    {
        let code = unsafe { ivrit_poll_action() };
        action_from_code(code)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Enter/exit focus mode: per-display native dark blur backdrop behind the
/// main window (raised a level above the panels), previous frontmost app is
/// restored on exit. Only `Action::Read` / `Action::Review` should start this.
pub fn focus(on: bool) {
    #[cfg(target_os = "macos")]
    {
        unsafe {
            ivrit_focus(on as c_int);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = on;
    }
}

/// Hide the main Rune window; dismisses an active backdrop first.
pub fn hide_main() {
    #[cfg(target_os = "macos")]
    {
        unsafe {
            ivrit_hide_main();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {}
}

pub fn compact(on: bool) {
    #[cfg(target_os = "macos")]
    unsafe { ivrit_compact(on as c_int); }
    #[cfg(not(target_os = "macos"))]
    let _ = on;
}

/// Cached notification authorization (macOS). The main thread uses this to
/// decide whether the automatic review panel may run at all, so the
/// "warning dialog first" invariant holds.
pub fn notifications_authorized() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe { ivrit_notifications_authorized() == 1 }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Submit a local notification request when cached authorization is granted.
/// A true result means submission was initiated, not that macOS accepted or
/// displayed it. Check [`notification_status`] for the asynchronous result.
/// Authorization is refreshed asynchronously.
pub fn notify(title: &str, body: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let title = match CString::new(title) {
            Ok(value) => value,
            Err(_) => return false,
        };
        let body = match CString::new(body) {
            Ok(value) => value,
            Err(_) => return false,
        };
        unsafe { ivrit_notify(title.as_ptr(), body.as_ptr()) == 1 }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (title, body);
        false
    }
}

/// Latest initiated notification request: 0 means pending or no request,
/// 1 means accepted by the notification center, and -1 means submission failed.
/// Acceptance does not guarantee that the OS displayed the notification.
/// A new initiated request resets this status; older completions are ignored.
pub fn notification_status() -> i32 {
    #[cfg(target_os = "macos")]
    {
        unsafe { ivrit_notification_status() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

/// Ask for notification permission. Only call this on explicit user action
/// (menu click / settings toggle), never automatically at startup.
pub fn request_notifications() {
    #[cfg(target_os = "macos")]
    {
        unsafe {
            let _ = ivrit_request_notifications();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {}
}

/// Legacy entry point: starts the non-modal chooser. Poll its result separately.
pub fn choose_decks() -> Vec<String> {
    begin_choose_decks();
    Vec::new()
}

/// Start a non-modal chooser. Returns false if one is pending or awaiting pickup.
pub fn begin_choose_decks() -> bool {
    #[cfg(target_os = "macos")]
    { unsafe { ivrit_begin_choose_decks() == 1 } }
    #[cfg(not(target_os = "macos"))]
    { false }
}

/// None while pending; Some(empty) on cancel; Some(paths) on selection.
pub fn poll_chosen_decks() -> Option<Vec<String>> {
    #[cfg(target_os = "macos")]
    unsafe {
        let pointer = ivrit_poll_choose_decks();
        if pointer.is_null() {
            return None;
        }
        let json = CStr::from_ptr(pointer).to_string_lossy().into_owned();
        ivrit_free_string(pointer);
        Some(parse_json_string_array(&json))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

// ---------------------------------------------------------------------------
// Minimal JSON parser: a flat array of strings, no dependency assumptions
// (Cargo.toml is owned by the main agent, so no serde).
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn parse_json_string_array(json: &str) -> Vec<String> {
    let bytes = json.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() && bytes[i] != b'[' {
        i += 1;
    }
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let (value, next) = parse_json_string(bytes, i);
                out.push(value);
                i = next;
            }
            b']' => break,
            _ => i += 1,
        }
    }
    out
}

/// Parse one JSON string starting at `start` (which must point at `"`).
/// Returns (unescaped string, index just past the closing quote).
#[cfg(target_os = "macos")]
fn parse_json_string(bytes: &[u8], start: usize) -> (String, usize) {
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'"' {
            return (out, i + 1);
        }
        if byte != b'\\' {
            // Copy one UTF-8 scalar (paths are valid UTF-8 from the panel).
            let len = utf8_seq_len(byte);
            if let Ok(chunk) = std::str::from_utf8(&bytes[i..i + len]) {
                out.push_str(chunk);
            }
            i += len;
            continue;
        }
        i += 1;
        if i >= bytes.len() {
            break;
        }
        let escape = bytes[i];
        i += 1;
        match escape {
            b'"' => out.push('"'),
            b'\\' => out.push('\\'),
            b'/' => out.push('/'),
            b'n' => out.push('\n'),
            b't' => out.push('\t'),
            b'r' => out.push('\r'),
            b'b' => out.push('\u{0008}'),
            b'f' => out.push('\u{000C}'),
            b'u' => {
                let (code, next) = parse_hex4(bytes, i);
                i = next;
                let scalar = if (0xD800..0xDC00).contains(&code) {
                    // High surrogate: expect \uXXXX low surrogate next.
                    let (low, next2) = if bytes.get(i..i + 2) == Some(b"\\u") {
                        parse_hex4(bytes, i + 2)
                    } else {
                        (0, i)
                    };
                    i = next2;
                    if (0xDC00..0xE000).contains(&low) {
                        0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00)
                    } else {
                        0xFFFD
                    }
                } else if (0xDC00..0xE000).contains(&code) {
                    0xFFFD // stray low surrogate
                } else {
                    code
                };
                if let Some(ch) = char::from_u32(scalar) {
                    out.push(ch);
                }
            }
            _ => {}
        }
    }
    (out, i)
}

/// Parse exactly 4 hex digits after `\u` at `start`; returns (codepoint, next).
#[cfg(target_os = "macos")]
fn parse_hex4(bytes: &[u8], start: usize) -> (u32, usize) {
    let mut code: u32 = 0;
    let mut i = start;
    for _ in 0..4 {
        if i >= bytes.len() {
            break;
        }
        let digit = match bytes[i] {
            b'0'..=b'9' => bytes[i] - b'0',
            b'a'..=b'f' => bytes[i] - b'a' + 10,
            b'A'..=b'F' => bytes[i] - b'A' + 10,
            _ => break,
        };
        code = code * 16 + u32::from(digit);
        i += 1;
    }
    (code, i)
}

#[cfg(target_os = "macos")]
fn utf8_seq_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_codes_decode() {
        assert_eq!(action_from_code(1), Some(Action::Read));
        assert_eq!(action_from_code(3), Some(Action::Sessions));
        assert_eq!(action_from_code(4), Some(Action::Pause(30)));
        assert_eq!(action_from_code(6), Some(Action::Pause(90)));
        assert_eq!(action_from_code(8), Some(Action::Quit));
        assert_eq!(action_from_code(0), None);
        assert_eq!(action_from_code(9), Some(Action::FocusDismissed));
        assert_eq!(action_from_code(10), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn json_array_parses_with_escapes() {
        let json = r#"["/Users/a/decks/my deck.apkg","/x/y\"quote\u00e9\\\\/b.colpkg"]"#;
        let paths = parse_json_string_array(json);
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], "/Users/a/decks/my deck.apkg");
        assert_eq!(paths[1], "/x/y\"quote\u{00e9}\\\\/b.colpkg");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn json_empty_and_garbage() {
        assert!(parse_json_string_array("[]").is_empty());
        assert!(parse_json_string_array("").is_empty());
        assert!(parse_json_string_array(r#""only""#).is_empty());
        assert!(parse_json_string_array(r#"["a", 42, "b"]"#).len() == 2);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn json_surrogate_pair() {
        assert_eq!(parse_json_string_array(r#"["/deck\ud83d\ude00.apkg"]"#),
                   vec!["/deck😀.apkg"]);
    }
}
