//! `clauth chain [list|add|remove|order|walk-order]` — the CLI over the
//! Claude Code fallback chain (`fallback_chain` and `walk_order` in
//! `profiles.toml`). The edits live in [`crate::actions`] beside
//! `set_chain_order`; this module parses nothing and writes nothing itself, it
//! only renders what they return. A refusal is the error the action raised:
//! one sentence on stderr, exit 1, nothing written.

use anyhow::Result;

use crate::actions::{self, ChainListing};
use crate::cli::ChainCommand;
use crate::out::outln;
use crate::profile::WalkOrder;

/// The wire spelling of a walk-order mode: the serde name `profiles.toml` uses.
pub(crate) fn walk_order_label(mode: WalkOrder) -> &'static str {
    match mode {
        WalkOrder::Chain => "chain",
        WalkOrder::SoonestWeeklyReset => "soonest-weekly-reset",
        WalkOrder::MostWeeklyHeadroom => "most-weekly-headroom",
    }
}

/// Every mode's spelling, for the argument parser and its help.
pub(crate) const WALK_ORDER_LABELS: [&str; 3] =
    ["chain", "soonest-weekly-reset", "most-weekly-headroom"];

fn parse_walk_order(raw: &str) -> Option<WalkOrder> {
    [
        WalkOrder::Chain,
        WalkOrder::SoonestWeeklyReset,
        WalkOrder::MostWeeklyHeadroom,
    ]
    .into_iter()
    .find(|mode| walk_order_label(*mode) == raw)
}

/// The `--json` object: schema 1, members in order, the walk order, `changed`.
pub(crate) fn listing_json(listing: &ChainListing) -> serde_json::Value {
    let members: Vec<serde_json::Value> = listing
        .members
        .iter()
        .enumerate()
        .map(|(i, (name, threshold))| {
            serde_json::json!({
                "name": name.as_str(),
                "position": i + 1,
                "threshold": threshold,
            })
        })
        .collect();
    serde_json::json!({
        "schema": 1,
        "members": members,
        "walk_order": walk_order_label(listing.walk_order),
        "changed": listing.changed,
    })
}

fn render(listing: &ChainListing) {
    if listing.members.is_empty() {
        outln!("chain is empty");
    } else {
        let width = listing.members.len().to_string().len();
        for (i, (name, threshold)) in listing.members.iter().enumerate() {
            outln!("{:>width$}. {name}  (switch at {threshold}%)", i + 1);
        }
    }
    outln!("walk order: {}", walk_order_label(listing.walk_order));
}

fn print(listing: &ChainListing, json: bool) {
    if json {
        outln!("{}", listing_json(listing));
    } else {
        render(listing);
    }
}

pub(crate) fn run(cmd: Option<ChainCommand>) -> Result<()> {
    let cmd = cmd.unwrap_or(ChainCommand::List { json: false });
    match cmd {
        ChainCommand::List { json } => print(&actions::chain_listing()?, json),
        ChainCommand::Add { names, at, json } => print(&actions::chain_add(&names, at)?, json),
        ChainCommand::Remove { names, json } => print(&actions::chain_remove(&names)?, json),
        ChainCommand::Order { names, json } => print(&actions::chain_order(&names)?, json),
        ChainCommand::WalkOrder { mode, json } => {
            let Some(raw) = mode else {
                let listing = actions::chain_listing()?;
                if json {
                    print(&listing, true);
                } else {
                    outln!("{}", walk_order_label(listing.walk_order));
                }
                return Ok(());
            };
            let Some(mode) = parse_walk_order(&raw) else {
                anyhow::bail!("unknown walk order '{raw}'");
            };
            print(&actions::chain_walk_order(mode)?, json);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/inline/chain_cli.rs"]
mod tests;
