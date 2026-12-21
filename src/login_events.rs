//! `clauth login --json`: the browser login as newline-delimited JSON events,
//! for a program that keeps accounts logged in on a machine with nobody at it.
//!
//! Stdout carries one [`LoginEvent`] object per line and nothing else, flushed
//! as each is written. The flow itself is the one [`crate::oauth_login`]
//! runs for the prose login (one PKCE pair, one `state`, two doors); this
//! module only decides how it talks to its caller: the event shapes, the
//! stable `reason` codes, and the stdin loop that keeps the paste door open
//! after a rejected line.
//!
//! Secrecy is the point of the review here. No event carries the pasted
//! input, the PKCE verifier, a token, or any hash or prefix of one: a
//! `code_rejected` message is [`ManualCodeError::message`]'s canned text, a
//! `failed` message is the error line the prose path prints, which the login
//! already keeps free of those (see [`crate::oauth_login::LoginError`]). The
//! `state` in `link` is not a secret: it travels in the URL beside it, and a
//! driver needs it to tell its own login's code from another one.

use std::io::BufRead;
use std::sync::{Arc, Mutex};

use crate::oauth_login::{LoginError, LoginLinks, MANUAL_CODE_MAX, ManualCode, ManualCodeError};

/// The event stream's schema version, sent in `started`. Bumped only for a
/// change a driver written against the old stream would misread.
pub(crate) const SCHEMA: u32 = 1;

/// What `--no-browser` ends a login with when stdin closes before any code
/// was accepted, `--json` or not.
pub(crate) const NO_CODE_MESSAGE: &str =
    "stdin ended before a code was accepted; with --no-browser the pasted code is the only way in";

/// One line of `clauth login --json`'s stdout.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LoginEvent<'a> {
    /// The profile name is validated and the route is known.
    Started { profile: &'a str, reauth: bool },
    /// The hosted link a person opens on any device, and this login's `state`.
    Link { url: &'a str, state: &'a str },
    /// The process is ready to read a `code#state` line on stdin.
    WaitingForCode,
    /// A pasted line was refused locally; the paste door stays open.
    CodeRejected(ManualCodeError),
    /// The login landed and the profile is written.
    Done {
        profile: &'a str,
        reauth: bool,
        plan: Option<&'a str>,
    },
    /// The login did not land.
    Failed {
        reason: FailReason,
        message: &'a str,
    },
}

impl LoginEvent<'_> {
    /// The event as one JSON object, no trailing newline. Keys are written in
    /// the documented order (`serde_json`'s `preserve_order`).
    pub(crate) fn to_line(&self) -> String {
        use serde_json::json;
        let value = match self {
            Self::Started { profile, reauth } => json!({
                "event": "started",
                "schema": SCHEMA,
                "profile": profile,
                "reauth": reauth,
            }),
            Self::Link { url, state } => json!({
                "event": "link",
                "url": url,
                "state": state,
            }),
            Self::WaitingForCode => json!({ "event": "waiting_for_code" }),
            Self::CodeRejected(e) => json!({
                "event": "code_rejected",
                "reason": reject_reason(*e),
                "message": e.message(),
            }),
            Self::Done {
                profile,
                reauth,
                plan,
            } => json!({
                "event": "done",
                "profile": profile,
                "reauth": reauth,
                "plan": plan,
            }),
            Self::Failed { reason, message } => json!({
                "event": "failed",
                "reason": reason.as_str(),
                "message": message,
            }),
        };
        value.to_string()
    }

    /// `done` and `failed` end the stream: nothing is written after either.
    fn is_terminal(&self) -> bool {
        matches!(self, Self::Done { .. } | Self::Failed { .. })
    }
}

/// `code_rejected`'s `reason`: one stable code per [`ManualCodeError`] case.
/// Exhaustive, so a new case cannot reach a driver without a code of its own.
pub(crate) fn reject_reason(e: ManualCodeError) -> &'static str {
    match e {
        ManualCodeError::Empty => "empty",
        ManualCodeError::TooLong => "too_long",
        // No `#`, or an empty half on either side of it: the line is not a
        // `code#state` pair at all.
        ManualCodeError::Shape => "missing_state",
        ManualCodeError::StateMismatch => "state_mismatch",
    }
}

/// `failed`'s `reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailReason {
    /// Stdin ended with no accepted code under `--no-browser`.
    NoCode,
    /// The token endpoint refused the code.
    ExchangeRefused,
    /// The login was stopped: the consent screen declined, or SIGINT/SIGTERM.
    Canceled,
    /// Refused before the flow started: a proxy account, an invalid profile
    /// name, a profile whose login is not the browser one.
    Refused,
    /// Anything else.
    Error,
}

impl FailReason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::NoCode => "no_code",
            Self::ExchangeRefused => "exchange_refused",
            Self::Canceled => "canceled",
            Self::Refused => "refused",
            Self::Error => "error",
        }
    }
}

/// The `reason` a failed browser login carries. Only a status the token
/// endpoint answered is a refusal; a transport failure never reached it.
pub(crate) fn login_error_reason(e: &LoginError) -> FailReason {
    use crate::oauth::TokenFailure;
    match e {
        LoginError::Exchange(TokenFailure::Status(_) | TokenFailure::Body { .. }) => {
            FailReason::ExchangeRefused
        }
        LoginError::Exchange(TokenFailure::Transport) => FailReason::Error,
        LoginError::Local(e)
            if e.to_string() == crate::oauth_login::AuthorizeRejection::Declined.user_message() =>
        {
            FailReason::Canceled
        }
        LoginError::Local(_) => FailReason::Error,
    }
}

/// An error the `--json` flow has already classified. Its `Display` is the
/// message alone, so the prose rendering of the same failure is unchanged.
#[derive(Debug)]
pub(crate) struct LoginFailed {
    pub(crate) reason: FailReason,
    pub(crate) message: String,
}

impl std::fmt::Display for LoginFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LoginFailed {}

/// Classify `e` as `reason`, keeping its whole message chain.
pub(crate) fn tagged(reason: FailReason, e: anyhow::Error) -> anyhow::Error {
    anyhow::Error::new(LoginFailed {
        reason,
        message: format!("{e:#}"),
    })
}

/// The `reason` and `message` of the `failed` event `e` ends the stream with:
/// its tag, or `error` for one nothing classified.
pub(crate) fn failure_of(e: &anyhow::Error) -> (FailReason, String) {
    match e.downcast_ref::<LoginFailed>() {
        Some(f) => (f.reason, f.message.clone()),
        None => (FailReason::Error, format!("{e:#}")),
    }
}

// ── the stream ───────────────────────────────────────────────────────────────

struct StreamState {
    sink: Box<dyn FnMut(&str) + Send>,
    finished: bool,
}

/// The event stream, shared by the thread reading stdin and the one waiting
/// on the login. One lock around each whole line, so lines never interleave,
/// and nothing lands after `done` or `failed`: a rejection the stdin reader
/// raced in after the end is dropped, so the terminal event is always last.
#[derive(Clone)]
pub(crate) struct LoginEvents(Arc<Mutex<StreamState>>);

impl LoginEvents {
    /// Events on stdout through [`crate::out::outln!`]: one line per event,
    /// flushed at its newline (stdout is line-buffered), and a reader that
    /// left ends the run the way every other stdout write does.
    pub(crate) fn stdout() -> Self {
        Self::to(|line| crate::out::outln!("{line}"))
    }

    /// Events into `sink`, one call per line without its newline.
    pub(crate) fn to(sink: impl FnMut(&str) + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(StreamState {
            sink: Box::new(sink),
            finished: false,
        })))
    }

    pub(crate) fn emit(&self, event: &LoginEvent<'_>) {
        let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if state.finished {
            return;
        }
        state.finished = event.is_terminal();
        let line = event.to_line();
        (state.sink)(&line);
    }
}

// ── the paste door ───────────────────────────────────────────────────────────

/// One line off the paste door's reader.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CappedLine {
    /// The line's bytes, its `\n` (and a `\r` before it) stripped.
    Line(Vec<u8>),
    /// Longer than [`MANUAL_CODE_MAX`]; its bytes were read and discarded.
    TooLong,
}

/// Read one line, holding at most `cap + 1` bytes of it (the cap and a `\r`):
/// the rest of a longer line is consumed and dropped as it arrives, so the
/// next line still reads from its own start. A line ended by EOF counts like
/// one ended by `\n`. `Ok(None)` is EOF before any byte.
pub(crate) fn read_capped_line(
    reader: &mut impl BufRead,
    cap: usize,
) -> std::io::Result<Option<CappedLine>> {
    let mut line = Vec::new();
    let mut over = false;
    let mut any = false;
    loop {
        let (used, ended) = {
            let buf = match reader.fill_buf() {
                Ok(buf) => buf,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if buf.is_empty() {
                break;
            }
            any = true;
            let (chunk, used, ended) = match buf.iter().position(|&b| b == b'\n') {
                Some(i) => (&buf[..i], i + 1, true),
                None => (buf, buf.len(), false),
            };
            if !over {
                if line.len() + chunk.len() > cap + 1 {
                    over = true;
                    line.clear();
                } else {
                    line.extend_from_slice(chunk);
                }
            }
            (used, ended)
        };
        reader.consume(used);
        if ended {
            break;
        }
    }
    if !any {
        return Ok(None);
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    if over || line.len() > cap {
        line.clear();
        return Ok(Some(CappedLine::TooLong));
    }
    Ok(Some(CappedLine::Line(line)))
}

/// How the paste door's reader ended.
#[derive(Debug)]
pub(crate) enum PasteEnd {
    /// A line passed [`LoginLinks::parse`].
    Accepted(ManualCode),
    /// Stdin ended with no accepted line.
    Eof,
    /// Stdin failed. The error is the reader's own, never the bytes read.
    Failed(std::io::Error),
}

/// Read `code#state` lines until one is accepted or `reader` ends, emitting a
/// `code_rejected` for each refused one. The door stays open after a refusal,
/// unlike the prose login's one-line piped reader. A line that is not UTF-8
/// cannot be a `code#state` pair and is refused as one.
pub(crate) fn read_pasted_codes(
    mut reader: impl BufRead,
    links: &LoginLinks,
    events: &LoginEvents,
) -> PasteEnd {
    loop {
        let line = match read_capped_line(&mut reader, MANUAL_CODE_MAX) {
            Ok(None) => return PasteEnd::Eof,
            Ok(Some(CappedLine::TooLong)) => {
                events.emit(&LoginEvent::CodeRejected(ManualCodeError::TooLong));
                continue;
            }
            Ok(Some(CappedLine::Line(bytes))) => bytes,
            Err(e) => return PasteEnd::Failed(e),
        };
        let Ok(text) = String::from_utf8(line) else {
            events.emit(&LoginEvent::CodeRejected(ManualCodeError::Shape));
            continue;
        };
        match links.parse(&text) {
            Ok(code) => return PasteEnd::Accepted(code),
            Err(e) => events.emit(&LoginEvent::CodeRejected(e)),
        }
    }
}

#[cfg(test)]
#[path = "../tests/inline/login_events.rs"]
mod tests;
