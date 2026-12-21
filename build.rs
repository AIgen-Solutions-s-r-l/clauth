//! agentgear's version guard: `plugins/.claude-plugin/plugin.json` must carry
//! the crate version, or the build fails (CC keys its plugin cache on that
//! version, so a mismatch would ship a silent no-op). Also tracks the tree for
//! rebuilds and emits the marker the `#[derive(PluginHost)]` expansion checks
//! for, so a build without this file is a compile error. The tree lives in
//! `plugins/` rather than the default `plugin/`, so the derive's `tree` attr and
//! this call name it twice. The tree dir is read at runtime, never baked with
//! `env!`: build-script binaries are compiled once into the shared target dir
//! and reused across worktrees, so a baked path from a reaped worktree would
//! panic the next build of an unrelated tree.
//!
//! It also stamps the fork marker: `CLAUTH_BUILD` is `aigen <short-sha>` (the
//! 8-character commit the binary was built from) or plain `aigen` when git
//! cannot say (no `git`, a source tarball, a checkout of some other repo), and
//! `CLAUTH_VERSION_STRING` is the `--version` text built from it. Neither ever
//! fails the build.

use std::path::Path;
use std::process::Command;

#[path = "src/build_marker.rs"]
mod build_marker;

/// Run `git <args>` in `dir`; the trimmed stdout, or `None` on any failure.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Ask cargo to rerun when `git_path` (as `git rev-parse --git-path` prints
/// it, relative to `dir`) exists. A missing file is skipped: cargo treats a
/// missing watched file as always changed, which would rebuild every time.
fn watch(dir: &Path, git_path: &str) {
    if dir.join(git_path).exists() {
        println!("cargo:rerun-if-changed={git_path}");
    }
}

/// The 8-character HEAD commit of the repository rooted at `dir`, with the
/// rerun lines that keep it from going stale. `None` when `dir` is not itself
/// the top of a git checkout (a tarball unpacked inside someone else's repo
/// must not report that repo's commit).
fn short_sha(dir: &Path) -> Option<String> {
    // `--show-prefix` prints nothing exactly at the top of a checkout, and a
    // path inside one otherwise.
    let prefix = Command::new("git")
        .args(["rev-parse", "--show-prefix"])
        .current_dir(dir)
        .output()
        .ok()?;
    if !prefix.status.success() || !prefix.stdout.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    if let Some(head) = git(dir, &["rev-parse", "--git-path", "HEAD"]) {
        watch(dir, &head);
    }
    if let Some(reference) = git(dir, &["symbolic-ref", "-q", "HEAD"]) {
        if let Some(path) = git(dir, &["rev-parse", "--git-path", &reference]) {
            watch(dir, &path);
        }
        if let Some(path) = git(dir, &["rev-parse", "--git-path", "packed-refs"]) {
            watch(dir, &path);
        }
    }
    let sha = git(dir, &["rev-parse", "--short=8", "HEAD"])?;
    (sha.len() == 8 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha)
}

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
        .unwrap_or_else(|_| panic!("cargo sets CARGO_MANIFEST_DIR"));
    agentgear::build::assert_plugin_version_at(Path::new(&manifest_dir).join("plugins"));

    let sha = short_sha(Path::new(&manifest_dir));
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    println!(
        "cargo:rustc-env=CLAUTH_BUILD={}",
        build_marker::marker(sha.as_deref())
    );
    println!(
        "cargo:rustc-env=CLAUTH_VERSION_STRING={}",
        build_marker::version_string(&version, sha.as_deref())
    );
    println!("cargo:rerun-if-changed=build.rs");
}
