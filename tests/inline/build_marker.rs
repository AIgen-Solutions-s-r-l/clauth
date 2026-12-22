//! Unit tests for `src/build_marker.rs` and the version string the binary
//! carries.

use super::*;

#[test]
fn the_marker_names_the_fork_and_the_commit() {
    assert_eq!(marker(Some("0123abcd")), "aigen 0123abcd");
}

#[test]
fn the_marker_without_git_is_the_bare_fork_name() {
    assert_eq!(marker(None), "aigen");
}

#[test]
fn the_version_string_has_the_marker_in_both_forms() {
    assert_eq!(
        version_string("0.18.2", Some("0123abcd")),
        "0.18.2 (aigen 0123abcd)"
    );
    assert_eq!(version_string("0.18.2", None), "0.18.2 (aigen)");
}

/// What `build.rs` stamped into this binary: the crate version, then the
/// marker in parentheses, with an 8-hex-digit sha when git could say.
#[test]
fn the_built_in_version_string_carries_the_marker() {
    let built = env!("CLAUTH_VERSION_STRING");
    let prefix = format!("{} (aigen", env!("CARGO_PKG_VERSION"));
    let rest = built
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("{built:?} must start with {prefix:?}"));
    match rest.strip_prefix(' ') {
        Some(sha) => {
            let sha = sha.strip_suffix(')').expect("closing paren");
            assert_eq!(sha.len(), 8, "{built:?}");
            assert!(sha.bytes().all(|b| b.is_ascii_hexdigit()), "{built:?}");
            assert_eq!(env!("CLAUTH_BUILD"), format!("aigen {sha}"));
        }
        None => {
            assert_eq!(rest, ")");
            assert_eq!(env!("CLAUTH_BUILD"), "aigen");
        }
    }
}

#[test]
fn clap_prints_the_marked_version_for_both_flags() {
    use clap::CommandFactory as _;
    let cmd = crate::cli::Cli::command();
    assert_eq!(
        cmd.render_version().trim(),
        format!("clauth {}", env!("CLAUTH_VERSION_STRING"))
    );
    for flag in ["-V", "--version"] {
        use clap::Parser as _;
        let err = crate::cli::Cli::try_parse_from(["clauth", flag])
            .expect_err("version is an early exit");
        assert_eq!(err.kind(), clap::error::ErrorKind::DisplayVersion);
        assert_eq!(
            err.to_string().trim(),
            format!("clauth {}", env!("CLAUTH_VERSION_STRING"))
        );
    }
}
