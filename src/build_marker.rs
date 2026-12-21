//! The fork's build marker, shared by `build.rs` (which stamps it into the
//! binary through `CLAUTH_BUILD` and `CLAUTH_VERSION_STRING`) and the crate
//! (which tests it). `build.rs` includes this file by path, so it stays
//! dependency-free.

#![allow(dead_code)]

/// `aigen <short-sha>`, or plain `aigen` when the build has no git commit.
pub(crate) fn marker(short_sha: Option<&str>) -> String {
    match short_sha {
        Some(sha) => format!("aigen {sha}"),
        None => "aigen".to_string(),
    }
}

/// The text `clauth --version` prints after the program name:
/// `0.18.2 (aigen <short-sha>)` or `0.18.2 (aigen)`.
pub(crate) fn version_string(version: &str, short_sha: Option<&str>) -> String {
    format!("{version} ({})", marker(short_sha))
}

#[cfg(test)]
#[path = "../tests/inline/build_marker.rs"]
mod tests;
