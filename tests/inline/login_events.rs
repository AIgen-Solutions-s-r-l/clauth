use super::*;

use std::io::Cursor;

/// A recognisable code a test pastes, so it can assert the bytes land nowhere.
const MARKER: &str = "PASTED-CODE-MARKER-7f3a";

fn links() -> LoginLinks {
    LoginLinks {
        browser_url: "http://localhost:1/callback?state=st4te".to_string(),
        hosted_url: "https://claude.com/cai/oauth/authorize?state=st4te".to_string(),
        state: "st4te".to_string(),
    }
}

/// A stream into a shared buffer, and the buffer: one entry per line.
fn memory() -> (LoginEvents, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let events = LoginEvents::to(move |line| sink.lock().unwrap().push(line.to_string()));
    (events, lines)
}

fn taken(lines: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    lines.lock().unwrap().clone()
}

// ── each event's exact JSON ─────────────────────────────────────────────────

#[test]
fn started_is_its_exact_json() {
    assert_eq!(
        LoginEvent::Started {
            profile: "alice",
            reauth: true
        }
        .to_line(),
        r#"{"event":"started","schema":1,"profile":"alice","reauth":true}"#
    );
    assert_eq!(
        LoginEvent::Started {
            profile: "bob",
            reauth: false
        }
        .to_line(),
        r#"{"event":"started","schema":1,"profile":"bob","reauth":false}"#
    );
}

#[test]
fn link_is_its_exact_json() {
    assert_eq!(
        LoginEvent::Link {
            url: "https://claude.com/cai/oauth/authorize?a=1&state=s",
            state: "s"
        }
        .to_line(),
        r#"{"event":"link","url":"https://claude.com/cai/oauth/authorize?a=1&state=s","state":"s"}"#
    );
}

#[test]
fn waiting_for_code_is_its_exact_json() {
    assert_eq!(
        LoginEvent::WaitingForCode.to_line(),
        r#"{"event":"waiting_for_code"}"#
    );
}

#[test]
fn code_rejected_is_its_exact_json_for_every_case() {
    let cases = [
        (ManualCodeError::Empty, "empty", "no code entered"),
        (
            ManualCodeError::TooLong,
            "too_long",
            "that is far longer than a login code; paste only the code the page shows",
        ),
        (
            ManualCodeError::Shape,
            "missing_state",
            "invalid code; paste the code again including the #",
        ),
        (
            ManualCodeError::StateMismatch,
            "state_mismatch",
            "state mismatch: code came from a different login",
        ),
    ];
    for (e, reason, message) in cases {
        assert_eq!(reject_reason(e), reason);
        assert_eq!(
            LoginEvent::CodeRejected(e).to_line(),
            format!(r#"{{"event":"code_rejected","reason":"{reason}","message":"{message}"}}"#),
            "{e:?}"
        );
    }
}

#[test]
fn done_is_its_exact_json_with_and_without_a_plan() {
    assert_eq!(
        LoginEvent::Done {
            profile: "alice",
            reauth: true,
            plan: Some("Max")
        }
        .to_line(),
        r#"{"event":"done","profile":"alice","reauth":true,"plan":"Max"}"#
    );
    assert_eq!(
        LoginEvent::Done {
            profile: "alice",
            reauth: false,
            plan: None
        }
        .to_line(),
        r#"{"event":"done","profile":"alice","reauth":false,"plan":null}"#
    );
}

#[test]
fn failed_is_its_exact_json_for_every_reason() {
    let reasons = [
        (FailReason::NoCode, "no_code"),
        (FailReason::ExchangeRefused, "exchange_refused"),
        (FailReason::Canceled, "canceled"),
        (FailReason::Refused, "refused"),
        (FailReason::Error, "error"),
    ];
    for (reason, code) in reasons {
        assert_eq!(
            LoginEvent::Failed {
                reason,
                message: "it \"broke\""
            }
            .to_line(),
            format!(r#"{{"event":"failed","reason":"{code}","message":"it \"broke\""}}"#)
        );
    }
}

/// One object per line: a message carrying a newline is escaped, never split.
#[test]
fn an_event_is_always_one_line() {
    let line = LoginEvent::Failed {
        reason: FailReason::Error,
        message: "first\nsecond",
    }
    .to_line();
    assert!(!line.contains('\n'), "{line}");
    let back: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(back["message"], "first\nsecond");
}

// ── reason mapping ──────────────────────────────────────────────────────────

#[test]
fn login_errors_map_to_their_reasons() {
    use crate::oauth::TokenFailure;
    assert_eq!(
        login_error_reason(&LoginError::Exchange(TokenFailure::Status(400))),
        FailReason::ExchangeRefused
    );
    assert_eq!(
        login_error_reason(&LoginError::Exchange(TokenFailure::Transport)),
        FailReason::Error,
        "a code that never reached the endpoint was not refused by it"
    );
    assert_eq!(
        login_error_reason(&LoginError::Local(anyhow::anyhow!(
            "{}",
            crate::oauth_login::AuthorizeRejection::Declined.user_message()
        ))),
        FailReason::Canceled
    );
    assert_eq!(
        login_error_reason(&LoginError::Local(anyhow::anyhow!(
            "OAuth state mismatch (possible CSRF); login aborted"
        ))),
        FailReason::Error
    );
}

#[test]
fn a_tagged_error_keeps_its_reason_and_message() {
    let e = tagged(
        FailReason::Refused,
        anyhow::anyhow!("inner cause").context("outer"),
    );
    assert_eq!(e.to_string(), "outer: inner cause");
    assert_eq!(
        failure_of(&e),
        (FailReason::Refused, "outer: inner cause".to_string())
    );
    assert_eq!(
        failure_of(&anyhow::anyhow!("plain")),
        (FailReason::Error, "plain".to_string()),
        "an untagged error is `error`"
    );
}

// ── the stream ──────────────────────────────────────────────────────────────

/// Nothing lands after `done` or `failed`, so the terminal event is last even
/// when the stdin reader races a rejection in after it.
#[test]
fn nothing_is_written_after_the_terminal_event() {
    let (events, lines) = memory();
    events.emit(&LoginEvent::WaitingForCode);
    events.emit(&LoginEvent::Failed {
        reason: FailReason::NoCode,
        message: "m",
    });
    events.emit(&LoginEvent::CodeRejected(ManualCodeError::Shape));
    events.emit(&LoginEvent::Done {
        profile: "a",
        reauth: false,
        plan: None,
    });
    assert_eq!(
        taken(&lines),
        vec![
            r#"{"event":"waiting_for_code"}"#.to_string(),
            r#"{"event":"failed","reason":"no_code","message":"m"}"#.to_string(),
        ]
    );
}

// ── the stdin loop ──────────────────────────────────────────────────────────

/// Several refused lines, then a good one: each refusal is reported and the
/// door stays open until the good line, which is the code delivered.
#[test]
fn rejected_lines_then_an_accepted_one() {
    let (events, lines) = memory();
    let input = format!("\nnohash\n{MARKER}#other-state\n#st4te\r\n{MARKER}#st4te\nnever-read\n");
    let end = read_pasted_codes(Cursor::new(input), &links(), &events);
    let PasteEnd::Accepted(code) = end else {
        panic!("the good line is accepted, got {end:?}");
    };
    assert_eq!(code.as_str(), MARKER);
    assert_eq!(
        taken(&lines),
        vec![
            LoginEvent::CodeRejected(ManualCodeError::Empty).to_line(),
            LoginEvent::CodeRejected(ManualCodeError::Shape).to_line(),
            LoginEvent::CodeRejected(ManualCodeError::StateMismatch).to_line(),
            LoginEvent::CodeRejected(ManualCodeError::Shape).to_line(),
        ]
    );
}

/// EOF with nothing accepted is `Eof`, after reporting what was refused; an
/// empty stdin reports nothing.
#[test]
fn eof_with_no_accepted_code() {
    let (events, lines) = memory();
    let end = read_pasted_codes(Cursor::new(MARKER.to_string()), &links(), &events);
    assert!(matches!(end, PasteEnd::Eof), "{end:?}");
    assert_eq!(
        taken(&lines),
        vec![LoginEvent::CodeRejected(ManualCodeError::Shape).to_line()],
        "a last line with no newline is still judged"
    );

    let (events, lines) = memory();
    let end = read_pasted_codes(Cursor::new(""), &links(), &events);
    assert!(matches!(end, PasteEnd::Eof), "{end:?}");
    assert!(taken(&lines).is_empty());
}

/// An over-long line is refused as `too_long` and the next line still reads
/// from its own start, so a good code after it is accepted.
#[test]
fn an_over_long_line_is_refused_and_the_next_line_still_reads() {
    let (events, lines) = memory();
    let long = format!("{}#st4te", "x".repeat(MANUAL_CODE_MAX * 3));
    let input = format!("{long}\n{MARKER}#st4te\n");
    // A one-byte buffer drives the chunked discard across many fills.
    let reader = std::io::BufReader::with_capacity(1, Cursor::new(input));
    let end = read_pasted_codes(reader, &links(), &events);
    let PasteEnd::Accepted(code) = end else {
        panic!("the line after the long one is accepted, got {end:?}");
    };
    assert_eq!(code.as_str(), MARKER);
    assert_eq!(
        taken(&lines),
        vec![LoginEvent::CodeRejected(ManualCodeError::TooLong).to_line()]
    );
}

/// The cap is judged on the line minus its terminator, as the prose reader
/// judges it: exactly the cap passes, one byte over does not.
#[test]
fn the_line_cap_is_the_manual_code_cap() {
    let at_cap = "a".repeat(MANUAL_CODE_MAX);
    let mut r = Cursor::new(format!("{at_cap}\r\n"));
    assert_eq!(
        read_capped_line(&mut r, MANUAL_CODE_MAX).unwrap(),
        Some(CappedLine::Line(at_cap.into_bytes()))
    );
    let over = "a".repeat(MANUAL_CODE_MAX + 1);
    let mut r = Cursor::new(format!("{over}\nnext"));
    assert_eq!(
        read_capped_line(&mut r, MANUAL_CODE_MAX).unwrap(),
        Some(CappedLine::TooLong)
    );
    assert_eq!(
        read_capped_line(&mut r, MANUAL_CODE_MAX).unwrap(),
        Some(CappedLine::Line(b"next".to_vec()))
    );
    assert_eq!(read_capped_line(&mut r, MANUAL_CODE_MAX).unwrap(), None);
}

/// A line that is not UTF-8 cannot be a `code#state` pair.
#[test]
fn a_non_utf8_line_is_refused_as_a_malformed_code() {
    let (events, lines) = memory();
    let mut input = vec![0xff, 0xfe, b'#'];
    input.extend_from_slice(b"st4te\n");
    let end = read_pasted_codes(Cursor::new(input), &links(), &events);
    assert!(matches!(end, PasteEnd::Eof), "{end:?}");
    assert_eq!(
        taken(&lines),
        vec![LoginEvent::CodeRejected(ManualCodeError::Shape).to_line()]
    );
}

/// The pasted input never reaches the stream: every refusal case, fed the
/// marker, writes canned text only, and the accepted code's `Debug` is
/// redacted, so a `{:?}` of the reader's end carries nothing either.
#[test]
fn no_event_carries_the_pasted_input() {
    let (events, lines) = memory();
    let input = format!(
        "{MARKER}\n{MARKER}#\n#{MARKER}\n{MARKER}#{MARKER}\n{}{MARKER}\n{MARKER}#st4te\n",
        "y".repeat(MANUAL_CODE_MAX)
    );
    let end = read_pasted_codes(Cursor::new(input), &links(), &events);
    assert!(matches!(end, PasteEnd::Accepted(_)));
    assert!(!format!("{end:?}").contains(MARKER), "{end:?}");
    events.emit(&LoginEvent::Failed {
        reason: FailReason::ExchangeRefused,
        message: "the login code was refused",
    });
    let out = taken(&lines);
    assert_eq!(out.len(), 6, "five refusals and the end: {out:?}");
    for line in &out {
        assert!(!line.contains(MARKER), "{line}");
        assert!(!line.contains("PASTED"), "{line}");
    }
}
