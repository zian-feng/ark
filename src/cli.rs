use anyhow::{Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use crossterm::terminal;
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
};

use crate::{config::Config, core, hooks, storage::SessionSummary, tui};

const STAR_COLUMN_WIDTH: usize = 5;
const COLUMN_GAP: usize = 2;
const FULL_SESSION_ID_WIDTH: usize = 38;
const MIN_SESSION_ID_WIDTH: usize = 13;
const DEFAULT_DESCRIPTION_WIDTH: usize = 80;
// Some terminals wrap after writing exactly to their rightmost cell, even when
// the next byte is only the newline emitted by `println!`. Terminal.app can
// also reserve a cell for its scrollbar. Keep two cells free so a dynamically
// sized `ark ls` row remains a single visual line.
const TERMINAL_RIGHT_MARGIN: usize = 2;
const TRUNCATION_MARKER: &str = "...";
const TRUNCATION_MARKER_WIDTH: usize = TRUNCATION_MARKER.len();

#[derive(Parser)]
#[command(name = "ark", about = "Save and resume AI coding sessions")]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Resume a saved session by its Ark alias or native session ID.
    #[arg(value_name = "ALIAS")]
    alias: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// add a session to ark using native session ID.
    Add {
        session_id: String,
        alias: Option<String>,

        /// Provider that owns the native session ID.
        #[arg(long)]
        provider: Option<String>,

        /// Description to save instead of an automatic session description.
        #[arg(long = "desc", visible_alias = "description")]
        description: Option<String>,
    },

    /// Remove a saved session from Ark by its alias or native session ID.
    Rm { key: String },

    /// Star a session by alias or native session ID.
    Star { key: String },

    /// Remove a session's star by alias or native session ID.
    Unstar { key: String },

    /// Start a new provider session with context from a saved session.
    Fwd {
        /// Source Ark alias or native session ID.
        key: String,

        /// Target provider: claude, codex or agy (Antigravity, alias gemini).
        target_provider: String,
    },

    /// Update a saved session's metadata.
    Update {
        key: String,

        /// New Ark alias for the session.
        #[arg(long)]
        alias: Option<String>,

        /// New session description.
        #[arg(long = "desc", visible_alias = "description")]
        description: Option<String>,

        /// Provider that owns the native session ID.
        #[arg(long)]
        provider: Option<String>,

        /// New working directory for the session, for example after moving a repository.
        #[arg(long)]
        cwd: Option<PathBuf>,
    },

    /// list all saved sessions.
    #[command(visible_alias = "ls")]
    List,

    /// Remove unstarred sessions inactive for over 30 days by default.
    Prune {
        /// Override the inactivity threshold.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        days: Option<u32>,
        /// Check for missing transcripts regardless of age.
        #[arg(long, conflicts_with = "days")]
        missing: bool,
        /// List candidates without removing anything.
        #[arg(short, long)]
        preview: bool,
    },

    /// Remove all unstarred sessions from Ark.
    Purge {
        /// List candidates without removing anything.
        #[arg(short, long)]
        preview: bool,
    },

    /// Configure automatic saving after an interactive provider session ends.
    Auto {
        #[arg(value_enum)]
        mode: Option<AutoMode>,

        /// Save with an automatic alias instead of prompting (requires `on`).
        #[arg(long)]
        silent: bool,

        /// Prompt for an alias after each detected session (the default).
        #[arg(long, conflicts_with = "silent")]
        prompt: bool,
    },

    /// Print shell integration code.
    Init {
        #[arg(value_enum)]
        shell: Shell,
    },

    #[command(name = "_hook", hide = true)]
    Hook {
        #[command(subcommand)]
        command: HookCommand,
    },

    /// Shell-completion plumbing. This output is intentionally not human-formatted.
    #[command(name = "_complete", hide = true)]
    Complete {
        #[command(subcommand)]
        command: CompleteCommand,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum AutoMode {
    On,
    Off,
}

#[derive(Clone, Copy, ValueEnum)]
enum Shell {
    Zsh,
}

#[derive(Subcommand)]
enum HookCommand {
    Pre {
        #[arg(long)]
        provider: String,
        #[arg(long)]
        cwd: PathBuf,
        #[arg(long)]
        pid: u32,
    },
    Post {
        #[arg(long)]
        pid: u32,
    },
}

#[derive(Subcommand)]
enum CompleteCommand {
    /// Print saved Ark aliases, excluding rows that only have a native ID.
    Aliases,

    /// Print native IDs for sessions that do not have an Ark alias.
    SessionIds,
}

impl Cli {
    pub fn run(self) -> Result<()> {
        let Cli { command, alias } = self;

        match (command, alias) {
            (
                Some(Command::Add {
                    session_id,
                    alias,
                    provider,
                    description,
                }),
                None,
            ) => {
                let session = core::add::add_new_session(
                    &session_id,
                    alias.as_deref(),
                    provider.as_deref(),
                    description.as_deref(),
                )?;
                println!(
                    "Added `{}` ({} session)",
                    session.id,
                    core::provider_label(&session.provider)
                );
            }

            (Some(Command::Rm { key }), None) => {
                core::remove::remove_session(&key)?;
                println!("Removed `{key}` from Ark.");
            }

            (Some(Command::Star { key }), None) => {
                core::star::set_starred(&key, true)?;
                println!("Starred `{key}`.");
            }

            (Some(Command::Unstar { key }), None) => {
                core::star::set_starred(&key, false)?;
                println!("Unstarred `{key}`.");
            }

            (
                Some(Command::Fwd {
                    key,
                    target_provider,
                }),
                None,
            ) => match core::forward::forward_session(&key, &target_provider)? {
                Some(session) => println!(
                    "Ark: forwarded `{key}` to {} as `{}`.",
                    core::provider_label(&session.provider),
                    session.id
                ),
                None => println!(
                    "Ark: forwarded `{key}` to `{}`, but could not locate its new session afterward.",
                    core::provider_label(&target_provider)
                ),
            },

            (
                Some(Command::Update {
                    key,
                    alias,
                    description,
                    provider,
                    cwd,
                }),
                None,
            ) => {
                core::update::update_session(
                    &key,
                    alias.as_deref(),
                    description.as_deref(),
                    provider.as_deref(),
                    cwd.as_deref(),
                )?;
                println!("Updated `{key}`.");
            }

            (Some(Command::List), None) => {
                print_list()?;
            }
            (
                Some(Command::Prune {
                    days,
                    missing,
                    preview,
                }),
                None,
            ) => {
                let policy = if missing {
                    core::prune::Policy::Missing
                } else {
                    core::prune::Policy::Inactive(days.unwrap_or(30))
                };
                cleanup(policy, preview)?;
            }
            (Some(Command::Purge { preview }), None) => {
                cleanup(core::prune::Policy::Purge, preview)?;
            }

            (
                Some(Command::Auto {
                    mode,
                    silent,
                    prompt,
                }),
                None,
            ) => {
                configure_auto(mode, silent, prompt)?;
            }

            (Some(Command::Init { shell: Shell::Zsh }), None) => {
                print!("{}", hooks::zsh::script());
            }

            (
                Some(Command::Hook {
                    command: HookCommand::Pre { provider, cwd, pid },
                }),
                None,
            ) => hooks::pre(&provider, cwd, pid)?,

            (
                Some(Command::Hook {
                    command: HookCommand::Post { pid },
                }),
                None,
            ) => {
                hooks::post(pid)?;
            }

            (
                Some(Command::Complete {
                    command: CompleteCommand::Aliases,
                }),
                None,
            ) => {
                for session in core::list::list_sessions()?.into_iter().filter(|session| {
                    session.id != session.session_id && !crate::reserved_alias(&session.id)
                }) {
                    println!("{}", session.id);
                }
            }

            (
                Some(Command::Complete {
                    command: CompleteCommand::SessionIds,
                }),
                None,
            ) => {
                for session in core::list::list_sessions()?.into_iter().filter(|session| {
                    session.id == session.session_id || crate::reserved_alias(&session.id)
                }) {
                    println!("{}", session.session_id);
                }
            }

            (None, None) if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() => {
                if let Some(key) = tui::run()? {
                    core::open::open_session(&key)?;
                }
            }

            (None, None) => {
                print_list()?;
            }

            (None, Some(alias)) => {
                core::open::open_session(&alias)?;
            }

            (_, Some(_)) => {
                bail!("an alias cannot be combined with a subcommand");
            }
        }

        Ok(())
    }
}

fn configure_auto(mode: Option<AutoMode>, silent: bool, prompt: bool) -> Result<()> {
    let mut config = Config::load()?;
    match mode {
        Some(AutoMode::On) => {
            config.auto_mode = true;
            config.auto_silent = silent;
            config.save()?;
            print_auto_status(&config, true);
        }
        Some(AutoMode::Off) => {
            if silent || prompt {
                bail!("`--silent` and `--prompt` can only be used with `ark auto on`");
            }
            config.auto_mode = false;
            config.save()?;
            println!("Ark auto mode is off.");
        }
        None => {
            if silent || prompt {
                bail!("`--silent` and `--prompt` require `ark auto on`");
            }
            config.auto_mode = !config.auto_mode;
            config.save()?;
            print_auto_status(&config, false);
        }
    }
    Ok(())
}

fn print_auto_status(config: &Config, show_setup_hint: bool) {
    if !config.auto_mode {
        println!("Ark auto mode is off.");
        return;
    }
    println!(
        "Ark auto mode is on ({}).{}",
        if config.auto_silent {
            "silent"
        } else {
            "prompting for aliases"
        },
        if show_setup_hint {
            " Add `eval \"$(ark init zsh)\"` to ~/.zshrc if you have not installed the hook."
        } else {
            ""
        }
    );
}

fn cleanup(policy: core::prune::Policy, preview: bool) -> Result<()> {
    use std::io::Write;
    let plan = core::prune::preview(policy)?;
    for warning in &plan.skipped {
        eprintln!("Skipped: {warning}");
    }
    let count = plan.rows.len();
    if count > 0 {
        let width = plan
            .rows
            .iter()
            .map(|row| row.id.len())
            .max()
            .unwrap_or(0)
            .max(16);
        println!("{:<width$}  {:<10}  LAST ACTIVE", "ALIAS / ID", "PROVIDER");
        let now = chrono::Utc::now();
        for row in &plan.rows {
            let age = match row.last_active().map(|date| (now - date).num_days()) {
                Ok(0) => "today".to_owned(),
                Ok(1) => "1 day ago".to_owned(),
                Ok(n) => format!("{n} days ago"),
                Err(_) => "unknown".to_owned(),
            };
            println!(
                "{:<width$}  {:<10}  {age}",
                row.id,
                core::provider_label(&row.provider)
            );
        }
    }
    println!("{count} eligible · {} starred protected", plan.protected);
    if preview || count == 0 {
        println!("No sessions removed.");
        return Ok(());
    }
    print!("Remove these {count} entries from Ark only? [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        let removed = plan.apply()?;
        println!("Removed {removed} of {count} entries from Ark.");
    } else {
        println!("No sessions removed.");
    }
    Ok(())
}

fn print_list() -> Result<()> {
    let sessions = core::list::list_sessions()?;

    if sessions.is_empty() {
        println!("No saved sessions.");
        return Ok(());
    }

    let layout = match terminal_width() {
        Some(width) => ListLayout::for_terminal(width, &sessions),
        None => ListLayout::for_non_terminal(&sessions),
    };

    print!(
        "{:STAR_COLUMN_WIDTH$}{:<alias_width$}",
        "",
        "ALIAS",
        alias_width = layout.alias_width
    );
    if layout.session_id_width > 0 {
        print!(
            "  {:<session_id_width$}",
            truncate_middle("SESSION ID", layout.session_id_width),
            session_id_width = layout.session_id_width
        );
    }
    print!(
        "  {:<provider_width$}",
        "PROVIDER",
        provider_width = layout.provider_width
    );
    if layout.description_width > 0 {
        print!(
            "  {}",
            truncate_end("DESCRIPTION", layout.description_width)
        );
    }
    println!();

    for session in sessions {
        let starred = if session.starred { "  *  " } else { "     " };
        let alias = if session.id == session.session_id {
            ""
        } else {
            &session.id
        };
        print!(
            "{}{:<alias_width$}",
            starred,
            alias,
            alias_width = layout.alias_width
        );
        if layout.session_id_width > 0 {
            print!(
                "  {:<session_id_width$}",
                truncate_middle(&session.session_id, layout.session_id_width),
                session_id_width = layout.session_id_width
            );
        }
        print!(
            "  {:<provider_width$}",
            core::provider_label(&session.provider),
            provider_width = layout.provider_width
        );
        if layout.description_width > 0 {
            print!(
                "  {}",
                truncate_end(&session.description, layout.description_width)
            );
        }
        println!();
    }

    Ok(())
}

fn terminal_width() -> Option<usize> {
    io::stdout()
        .is_terminal()
        .then(|| terminal::size().ok().map(|(width, _)| width.into()))
        .flatten()
}

#[derive(Debug, PartialEq, Eq)]
struct ListLayout {
    alias_width: usize,
    session_id_width: usize,
    provider_width: usize,
    description_width: usize,
}

impl ListLayout {
    fn for_terminal(width: usize, sessions: &[SessionSummary]) -> Self {
        let alias_width = sessions
            .iter()
            .filter(|session| session.id != session.session_id)
            .map(|session| session.id.chars().count())
            .max()
            .unwrap_or(0)
            .max("ALIAS".chars().count());
        let provider_width = sessions
            .iter()
            .map(|session| core::provider_label(&session.provider).chars().count())
            .max()
            .unwrap_or(0)
            .max("PROVIDER".chars().count());

        let description_target = sessions
            .iter()
            .filter(|session| !session.description.is_empty())
            .map(|session| {
                session
                    .description
                    .chars()
                    .count()
                    .min(DEFAULT_DESCRIPTION_WIDTH)
            })
            .max()
            .map(|width| width.max("DESCRIPTION".chars().count()))
            .unwrap_or(0);
        let core_width = STAR_COLUMN_WIDTH + alias_width + provider_width + (3 * COLUMN_GAP);
        let usable_width = width.saturating_sub(TERMINAL_RIGHT_MARGIN);
        let available = usable_width.saturating_sub(core_width);
        let reserved_session_width = available.min(MIN_SESSION_ID_WIDTH);
        let description_width = description_target.min(available - reserved_session_width);
        let session_id_width = (available - description_width).min(FULL_SESSION_ID_WIDTH);

        Self {
            alias_width,
            session_id_width,
            provider_width,
            description_width,
        }
    }

    fn for_non_terminal(sessions: &[SessionSummary]) -> Self {
        let mut layout = Self::for_terminal(usize::MAX, sessions);
        layout.session_id_width = FULL_SESSION_ID_WIDTH;
        layout.description_width = DEFAULT_DESCRIPTION_WIDTH;
        layout
    }
}

fn truncate_end(value: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    if limit <= TRUNCATION_MARKER_WIDTH {
        return TRUNCATION_MARKER[..limit].to_owned();
    }
    format!(
        "{}{TRUNCATION_MARKER}",
        value
            .chars()
            .take(limit - TRUNCATION_MARKER_WIDTH)
            .collect::<String>()
    )
}

fn truncate_middle(value: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    if limit <= TRUNCATION_MARKER_WIDTH {
        return TRUNCATION_MARKER[..limit].to_owned();
    }

    let suffix_length = 4.min((limit - TRUNCATION_MARKER_WIDTH) / 2);
    let prefix_length = limit - TRUNCATION_MARKER_WIDTH - suffix_length;
    let prefix = value.chars().take(prefix_length).collect::<String>();
    let suffix = value
        .chars()
        .rev()
        .take(suffix_length)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("{prefix}{TRUNCATION_MARKER}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::{ListLayout, truncate_end, truncate_middle};

    #[test]
    fn truncates_long_descriptions_at_the_end() {
        let description = "x".repeat(81);
        let displayed = truncate_end(&description, 80);

        assert_eq!(displayed.chars().count(), 80);
        assert!(displayed.ends_with("..."));
    }

    #[test]
    fn truncates_session_ids_from_the_middle() {
        assert_eq!(
            truncate_middle("01a081a8-f246-7c53-bc45-52d17e01d6e4", 13),
            "01a081...d6e4"
        );
    }

    #[test]
    fn narrow_layout_hides_an_empty_description_and_shortens_the_session_id() {
        let full_session_id = ListLayout::for_terminal(60, &[]);

        assert_eq!(full_session_id.alias_width, 5);
        assert_eq!(full_session_id.provider_width, 8);
        assert_eq!(full_session_id.session_id_width, 34);
        assert_eq!(full_session_id.description_width, 0);
    }

    #[test]
    fn layout_shortens_session_ids_before_descriptions() {
        let sessions = vec![crate::storage::SessionSummary {
            starred: false,
            id: "auth-refactor".to_owned(),
            session_id: "01a081a8-f246-7c53-bc45-52d17e01d6e4".to_owned(),
            provider: "codex".to_owned(),
            cwd: std::path::PathBuf::from("/project"),
            description: "x".repeat(80),
        }];

        let layout = ListLayout::for_terminal(100, &sessions);

        assert_eq!(layout.session_id_width, 13);
        assert_eq!(layout.description_width, 53);
    }
}
