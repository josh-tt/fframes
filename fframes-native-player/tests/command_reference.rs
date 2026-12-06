//! Keep the live command index discoverable as the CLI evolves.
use std::collections::{BTreeMap, BTreeSet};

use clap::Subcommand;
use fframes_native_player::session::SessionCommand;

fn session_cli() -> clap::Command {
    // Clap's generated debug builder needs the stack reserved for the Windows
    // player in examples/signal-lab/build.rs. Libtest uses smaller workers.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| SessionCommand::augment_subcommands(clap::Command::new("session")))
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn reference_matches_live_commands_and_long_options() {
    let doc = include_str!("../AI_COMMANDS.md");
    let inventory = doc
        .split_once("## Live session command inventory")
        .unwrap()
        .1
        .split_once("## Capabilities behind the inspector")
        .unwrap()
        .0;
    let mut listed = BTreeMap::new();
    for line in inventory
        .lines()
        .filter_map(|line| line.strip_prefix("| `"))
    {
        let invocation = line.split_once('`').unwrap().0;
        let mut words = invocation.split_ascii_whitespace();
        let name = words.next().unwrap();
        let options: BTreeSet<_> = words
            .filter_map(|word| word.trim_matches(['[', ']']).strip_prefix("--"))
            .collect();
        assert!(listed.insert(name, options).is_none(), "duplicate {name}");
    }
    let cli = session_cli();
    let actual: BTreeMap<_, BTreeSet<_>> = cli
        .get_subcommands()
        .map(|cmd| {
            (
                cmd.get_name(),
                cmd.get_arguments()
                    .filter_map(|arg| arg.get_long())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(listed, actual);
}

#[test]
fn zoom_uses_explicit_view_actions_in_cli_and_wire_requests() {
    let cli = session_cli();
    for (name, valid) in [
        ("wider-regions", true),
        ("narrower-regions", true),
        ("taller-rows", true),
        ("shorter-rows", true),
        ("in", false),
        ("out", false),
        ("taller", false),
        ("shorter", false),
    ] {
        assert_eq!(
            cli.clone()
                .try_get_matches_from(["session", "zoom", name])
                .is_ok(),
            valid,
            "{name}"
        );
        let request = serde_json::json!({"command":"zoom","action":name});
        assert_eq!(
            serde_json::from_value::<SessionCommand>(request).is_ok(),
            valid,
            "{name}"
        );
    }
}

#[test]
fn older_roll_settings_migrate_only_in_saved_projects() {
    use fframes_native_player::projects::library::Pools;
    let old = serde_json::json!({"song":{"grant":"","scopes":[]},"tracks":{},"track_roll_sources":{"kick":"sample-folder"}});
    let pools: Pools = serde_json::from_value(old).unwrap();
    assert_eq!(
        serde_json::to_value(pools).unwrap()["track_roll_sources"]["kick"],
        "original-library-folder"
    );
    for (value, valid) in [
        ("sample-folder", false),
        ("assigned-pool", true),
        ("original-library-folder", true),
    ] {
        let cli = session_cli();
        assert_eq!(
            cli.try_get_matches_from(["session", "set-track-roll-source", "kick", value])
                .is_ok(),
            valid
        );
        assert_eq!(
            serde_json::from_value::<SessionCommand>(
                serde_json::json!({"command":"set_track_roll_source","track":"kick","source":value})
            )
            .is_ok(),
            valid
        );
    }
}
