//! Keep the live command index discoverable as the CLI evolves.
use std::collections::{BTreeMap, BTreeSet};

use clap::Subcommand;
use fframes_native_player::session::SessionCommand;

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
    let cli = SessionCommand::augment_subcommands(clap::Command::new("session"));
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
