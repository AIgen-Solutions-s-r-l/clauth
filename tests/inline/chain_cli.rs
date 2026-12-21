#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `clauth chain`: the edit actions in `crate::actions` and the renderers here.
//! Every test holds a [`HomeSandbox`], so `profiles.toml` and the profile
//! directories land in a tempdir; nothing reaches the real `~/.clauth`.

use super::*;
use crate::actions::{chain_add, chain_listing, chain_order, chain_remove, chain_walk_order};
use crate::profile::{AppState, load_app_state, load_profile, save_app_state, save_profile};
use crate::testutil::{HomeSandbox, stored_profile};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

/// Four stored profiles, the chain `alpha, beta`, saved to disk.
fn seed(chain: &[&str]) {
    for name in ["alpha", "beta", "gamma", "delta"] {
        stored_profile(name);
    }
    save_app_state(&AppState {
        active_profile: Some("alpha".into()),
        profiles: ["alpha", "beta", "gamma", "delta"]
            .into_iter()
            .map(Into::into)
            .collect(),
        fallback_chain: chain.iter().map(|n| (*n).into()).collect(),
        ..Default::default()
    })
    .expect("save state");
}

fn chain_on_disk() -> Vec<String> {
    load_app_state()
        .unwrap()
        .fallback_chain
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn member_names(listing: &ChainListing) -> Vec<String> {
    listing.members.iter().map(|(n, _)| n.to_string()).collect()
}

fn state_path() -> std::path::PathBuf {
    crate::profile::clauth_dir().unwrap().join("profiles.toml")
}

fn refusal_text(err: &anyhow::Error) -> String {
    err.downcast_ref::<crate::actions::ChainEditRefusal>()
        .unwrap_or_else(|| panic!("a chain refusal, got: {err:?}"))
        .to_string()
}

#[test]
fn add_appends_in_the_order_given() {
    let _home = HomeSandbox::new();
    seed(&["alpha"]);
    let listing = chain_add(&names(&["gamma", "beta"]), None).unwrap();
    assert_eq!(member_names(&listing), ["alpha", "gamma", "beta"]);
    assert!(listing.changed);
    assert_eq!(chain_on_disk(), ["alpha", "gamma", "beta"]);
}

#[test]
fn add_at_inserts_starting_at_that_position() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    let listing = chain_add(&names(&["gamma", "delta"]), Some(2)).unwrap();
    assert_eq!(member_names(&listing), ["alpha", "gamma", "delta", "beta"]);
    let listing = chain_add(&names(&["alpha"]), Some(1)).unwrap();
    assert!(!listing.changed);
}

#[test]
fn add_at_accepts_one_past_the_end_and_refuses_beyond_or_zero() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    for bad in [0, 4] {
        let err = chain_add(&names(&["gamma"]), Some(bad)).unwrap_err();
        assert!(refusal_text(&err).contains("out of range"), "{err:?}");
    }
    assert_eq!(chain_on_disk(), ["alpha", "beta"]);
    chain_add(&names(&["gamma"]), Some(3)).unwrap();
    assert_eq!(chain_on_disk(), ["alpha", "beta", "gamma"]);
}

#[test]
fn add_leaves_an_existing_member_where_it_is() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    let listing = chain_add(&names(&["beta", "gamma"]), Some(1)).unwrap();
    assert_eq!(member_names(&listing), ["gamma", "alpha", "beta"]);
}

#[test]
fn add_seeds_the_default_threshold_and_keeps_an_explicit_one() {
    let _home = HomeSandbox::new();
    seed(&["alpha"]);
    let mut gamma = load_profile(&"gamma".into()).unwrap();
    gamma.fallback_threshold = Some(80.0);
    save_profile(&gamma).unwrap();
    let listing = chain_add(&names(&["beta", "gamma"]), None).unwrap();
    let thresholds: Vec<f64> = listing.members.iter().map(|(_, t)| *t).collect();
    assert_eq!(thresholds, [95.0, 95.0, 80.0]);
    let beta = load_profile(&"beta".into()).unwrap();
    assert_eq!(beta.fallback_threshold, Some(95.0));
}

#[test]
fn add_refuses_an_unknown_name_and_writes_nothing() {
    let _home = HomeSandbox::new();
    seed(&["alpha"]);
    let before = std::fs::read(state_path()).unwrap();
    let err = chain_add(&names(&["beta", "nobody"]), None).unwrap_err();
    assert_eq!(refusal_text(&err), "no profile named 'nobody'");
    assert_eq!(std::fs::read(state_path()).unwrap(), before);
}

#[test]
fn add_refuses_a_disabled_profile_and_a_duplicate_argument() {
    let _home = HomeSandbox::new();
    seed(&["alpha"]);
    let mut delta = load_profile(&"delta".into()).unwrap();
    delta.disabled = true;
    save_profile(&delta).unwrap();
    let before = std::fs::read(state_path()).unwrap();
    // A valid name first: the ineligible one still refuses the whole command.
    let err = chain_add(&names(&["beta", "delta"]), None).unwrap_err();
    assert!(
        refusal_text(&err).contains("'delta' is disabled"),
        "{err:?}"
    );
    let err = chain_add(&names(&["beta", "beta"]), None).unwrap_err();
    assert!(refusal_text(&err).contains("more than once"), "{err:?}");
    assert_eq!(std::fs::read(state_path()).unwrap(), before);
    assert_eq!(
        load_profile(&"beta".into()).unwrap().fallback_threshold,
        None,
        "a refused add seeds no threshold"
    );
}

#[test]
fn an_already_member_that_is_disabled_is_not_an_error() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    let mut beta = load_profile(&"beta".into()).unwrap();
    beta.disabled = true;
    save_profile(&beta).unwrap();
    let listing = chain_add(&names(&["beta"]), None).unwrap();
    assert!(!listing.changed);
}

#[test]
fn remove_drops_members_and_tolerates_a_non_member() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta", "gamma"]);
    let listing = chain_remove(&names(&["beta", "delta"])).unwrap();
    assert_eq!(member_names(&listing), ["alpha", "gamma"]);
    assert!(listing.changed);
    assert_eq!(chain_on_disk(), ["alpha", "gamma"]);
}

#[test]
fn remove_refuses_an_unknown_name_and_writes_nothing() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    let before = std::fs::read(state_path()).unwrap();
    let err = chain_remove(&names(&["alpha", "nobody"])).unwrap_err();
    assert_eq!(refusal_text(&err), "no profile named 'nobody'");
    assert_eq!(std::fs::read(state_path()).unwrap(), before);
}

#[test]
fn order_takes_a_permutation() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta", "gamma"]);
    let listing = chain_order(&names(&["gamma", "alpha", "beta"])).unwrap();
    assert_eq!(member_names(&listing), ["gamma", "alpha", "beta"]);
    assert!(listing.changed);
    assert_eq!(chain_on_disk(), ["gamma", "alpha", "beta"]);
}

#[test]
fn order_refuses_a_missing_an_extra_and_a_repeated_member() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta", "gamma"]);
    let before = std::fs::read(state_path()).unwrap();
    let err = chain_order(&names(&["alpha", "beta"])).unwrap_err();
    assert_eq!(refusal_text(&err), "missing chain member 'gamma'");
    let err = chain_order(&names(&["alpha", "beta", "gamma", "delta"])).unwrap_err();
    assert_eq!(refusal_text(&err), "extra chain member 'delta'");
    let err = chain_order(&names(&["alpha", "alpha", "beta", "gamma"])).unwrap_err();
    assert_eq!(refusal_text(&err), "'alpha' is named more than once");
    let err = chain_order(&names(&["alpha", "beta", "nobody"])).unwrap_err();
    assert_eq!(refusal_text(&err), "no profile named 'nobody'");
    assert_eq!(std::fs::read(state_path()).unwrap(), before);
}

#[test]
fn walk_order_reads_and_sets() {
    let _home = HomeSandbox::new();
    seed(&["alpha"]);
    assert_eq!(chain_listing().unwrap().walk_order, WalkOrder::Chain);
    let listing = chain_walk_order(WalkOrder::MostWeeklyHeadroom).unwrap();
    assert_eq!(listing.walk_order, WalkOrder::MostWeeklyHeadroom);
    assert!(listing.changed);
    assert_eq!(
        load_app_state().unwrap().walk_order,
        Some(WalkOrder::MostWeeklyHeadroom)
    );
    assert_eq!(
        walk_order_label(WalkOrder::SoonestWeeklyReset),
        "soonest-weekly-reset"
    );
    assert_eq!(
        parse_walk_order("soonest-weekly-reset"),
        Some(WalkOrder::SoonestWeeklyReset)
    );
    assert_eq!(parse_walk_order("sideways"), None);
}

#[test]
fn walk_order_labels_are_the_serde_names() {
    for label in WALK_ORDER_LABELS {
        let mode = parse_walk_order(label).unwrap();
        assert_eq!(serde_json::to_value(mode).unwrap(), label);
    }
}

#[test]
fn a_request_that_changes_nothing_writes_nothing() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    let path = state_path();
    let bytes = std::fs::read(&path).unwrap();
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    for listing in [
        chain_add(&names(&["alpha", "beta"]), None).unwrap(),
        chain_remove(&names(&["gamma"])).unwrap(),
        chain_order(&names(&["alpha", "beta"])).unwrap(),
        chain_walk_order(WalkOrder::Chain).unwrap(),
        chain_listing().unwrap(),
    ] {
        assert!(!listing.changed);
        assert_eq!(member_names(&listing), ["alpha", "beta"]);
    }
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), mtime);
}

#[test]
fn a_mixed_valid_and_invalid_list_changes_nothing() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    let before = std::fs::read(state_path()).unwrap();
    assert!(chain_add(&names(&["gamma", "nobody", "delta"]), Some(1)).is_err());
    assert!(chain_remove(&names(&["beta", "nobody"])).is_err());
    assert!(chain_order(&names(&["beta", "alpha", "nobody"])).is_err());
    assert_eq!(std::fs::read(state_path()).unwrap(), before);
}

#[test]
fn an_edit_keeps_a_concurrent_change_to_another_field() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    // A peer edits another key after this process last read the file: the
    // edit re-reads inside the lock and so carries it forward.
    let mut peer = load_app_state().unwrap();
    peer.switch_off_when_spent = true;
    peer.burn_aware_switching = true;
    save_app_state(&peer).unwrap();
    chain_add(&names(&["gamma"]), None).unwrap();
    chain_order(&names(&["gamma", "alpha", "beta"])).unwrap();
    chain_remove(&names(&["beta"])).unwrap();
    chain_walk_order(WalkOrder::SoonestWeeklyReset).unwrap();
    let after = load_app_state().unwrap();
    assert!(after.switch_off_when_spent && after.burn_aware_switching);
    assert_eq!(chain_on_disk(), ["gamma", "alpha"]);
    assert_eq!(after.walk_order, Some(WalkOrder::SoonestWeeklyReset));
}

#[test]
fn the_json_object_has_the_documented_shape() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    let listing = chain_listing().unwrap();
    assert_eq!(
        listing_json(&listing),
        serde_json::json!({
            "schema": 1,
            "members": [
                {"name": "alpha", "position": 1, "threshold": 95.0},
                {"name": "beta", "position": 2, "threshold": 95.0},
            ],
            "walk_order": "chain",
            "changed": false,
        })
    );
    let listing = chain_add(&names(&["gamma"]), None).unwrap();
    let json = listing_json(&listing);
    assert_eq!(json["changed"], true);
    assert_eq!(json["members"][2]["name"], "gamma");
    assert_eq!(json["members"][2]["position"], 3);
}

#[test]
fn the_plain_listing_names_each_position_threshold_and_the_walk_order() {
    let _home = HomeSandbox::new();
    seed(&["alpha", "beta"]);
    let out = crate::out::OutCapture::new();
    {
        let _capture = out.capture_here();
        run(None).unwrap();
    }
    assert_eq!(
        String::from_utf8(out.snapshot()).unwrap(),
        "1. alpha  (switch at 95%)\n2. beta  (switch at 95%)\nwalk order: chain\n"
    );
}

#[test]
fn a_bare_walk_order_prints_only_the_mode() {
    let _home = HomeSandbox::new();
    seed(&["alpha"]);
    let out = crate::out::OutCapture::new();
    {
        let _capture = out.capture_here();
        run(Some(ChainCommand::WalkOrder {
            mode: None,
            json: false,
        }))
        .unwrap();
    }
    assert_eq!(String::from_utf8(out.snapshot()).unwrap(), "chain\n");
}

#[test]
fn an_empty_chain_says_so() {
    let _home = HomeSandbox::new();
    seed(&[]);
    let out = crate::out::OutCapture::new();
    {
        let _capture = out.capture_here();
        run(Some(ChainCommand::List { json: false })).unwrap();
    }
    assert_eq!(
        String::from_utf8(out.snapshot()).unwrap(),
        "chain is empty\nwalk order: chain\n"
    );
}
