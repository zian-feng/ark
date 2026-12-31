use anyhow::Result;
use clap::{CommandFactory, Parser};
use std::{collections::HashSet, sync::LazyLock};

mod cli;
mod config;
mod core;
mod hooks;
mod providers;
mod slug;
mod storage;
mod tui;

// Build lazily so ordinary hook invocations don't pay for command discovery.
fn reserved_alias(name: &str) -> bool {
    static COMMANDS: LazyLock<HashSet<String>> = LazyLock::new(|| {
        let mut cli = cli::Cli::command();
        cli.build(); // Includes Clap's generated help command.
        let mut names = HashSet::new();
        for command in cli.get_subcommands() {
            names.insert(command.get_name().to_owned());
            names.extend(command.get_all_aliases().map(str::to_owned));
        }
        names
    });
    COMMANDS.contains(name)
}

fn main() -> Result<()> {
    cli::Cli::parse().run()
}
