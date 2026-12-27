//! Check the site inventory without running the application or loading rules.
use super::{Cli, CommandFactory};
use clap::{error::ErrorKind, Command};

fn visible_paths(cmd: &Command, prefix: &str, paths: &mut Vec<String>) {
    for sub in cmd.get_subcommands() {
        let name = sub.get_name();
        if sub.is_hide_set() || name == "help" {
            continue;
        }
        let path = format!("{prefix}{name}");
        paths.push(path.clone());
        visible_paths(sub, &format!("{path} "), paths);
    }
}

fn inventory(mut cmd: Command) -> Vec<String> {
    cmd.clone().debug_assert();
    cmd.build();
    let mut paths = Vec::new();
    visible_paths(&cmd, "", &mut paths);
    for path in &paths {
        let args = std::iter::once("lintpile")
            .chain(path.split(' '))
            .chain(["--help"]);
        let help = cmd.clone().try_get_matches_from(args).unwrap_err();
        assert_eq!(help.kind(), ErrorKind::DisplayHelp, "{path}: {help}");
    }
    paths
}

#[test]
fn site_lists_every_visible_command_once() {
    let paths = inventory(Cli::command().name("lintpile"));
    let listed = include_str!("../../../docs/site/commands.txt")
        .lines()
        .collect::<Vec<_>>();
    assert_eq!(listed, paths, "Update docs/site/commands.txt to match Clap");
}

#[test]
fn inventory_uses_canonical_paths_not_aliases_or_help() {
    let cmd = Command::new("lintpile")
        .subcommand(Command::new("x").visible_alias("extra"))
        .subcommand(Command::new("scan2").subcommand(Command::new("asset_sync")))
        .subcommand(
            Command::new("secret")
                .hide(true)
                .subcommand(Command::new("child")),
        );
    assert_eq!(inventory(cmd), ["x", "scan2", "scan2 asset_sync"]);
}
