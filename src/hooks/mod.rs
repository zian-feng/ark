mod pending;
pub mod zsh;

use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use chrono::{Duration as ChronoDuration, Utc};
use crossterm::{
    cursor::MoveToColumn,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    queue,
    style::Stylize,
    terminal::{self, Clear, ClearType},
};

use crate::{
    config::Config,
    core,
    providers::{self, DiscoveredSession},
    storage::Session,
};

pub fn pre(provider: &str, cwd: PathBuf, pid: u32) -> Result<()> {
    if !Config::load()?.auto_mode {
        return Ok(());
    }
    if providers::get_provider(provider).is_none() {
        anyhow::bail!("unknown provider `{provider}`");
    }
    pending::append(pid, provider, cwd)
}

pub fn post(pid: u32) -> Result<()> {
    let config = Config::load()?;
    if !config.auto_mode {
        return pending::replace(pid, &[]);
    }
    let pending_sessions = pending::load(pid)?;
    if pending_sessions.is_empty() {
        return Ok(());
    }

    let now = Utc::now();
    let mut pending_sessions = pending_sessions;
    // Persist the first post-exit time before discovery. A three-hour agent
    // session gets the same retry window as a three-second session.
    for entry in &mut pending_sessions {
        entry.ended_at.get_or_insert(now);
    }
    pending::replace(pid, &pending_sessions)?;
    let mut unresolved = Vec::new();
    for mut pending_session in pending_sessions {
        if pending_session.expired(now) {
            eprintln!(
                "Ark: auto-save expired for {} in {}: {}. Use `ark add <session-id>`.",
                pending_session.provider,
                pending_session.cwd.display(),
                pending_session
                    .last_error
                    .as_deref()
                    .unwrap_or("no matching session appeared")
            );
            continue;
        }
        if pending_session.conflicted {
            eprintln!(
                "Ark: overlapping {} commands in {}; cannot identify the owning terminal. Use `ark add <session-id>`.",
                pending_session.provider,
                pending_session.cwd.display()
            );
            continue;
        }
        if pending_session
            .next_attempt_at
            .is_some_and(|next| next > now)
        {
            unresolved.push(pending_session);
            continue;
        }
        let Some(provider) = providers::get_provider(&pending_session.provider) else {
            continue;
        };

        let end = pending_session
            .ended_at
            .expect("post-exit time was set above");
        let scan = providers::discovery::scan(
            provider,
            &pending_session.cwd,
            pending_session.started_at,
            end,
            &mut pending_session.cache,
        );
        match scan {
            Ok(mut scan) => {
                if std::env::var_os("ARK_AUTO_DEBUG").is_some() {
                    eprintln!(
                        "Ark auto: {} candidate(s), {} changed file(s) parsed, {} error(s)",
                        scan.sessions.len(),
                        scan.parsed,
                        scan.errors.len()
                    );
                }
                if scan.sessions.len() > 1 {
                    eprintln!(
                        "Ark: multiple {} sessions match this command ({}); use `ark add <session-id>`.",
                        provider.name(),
                        scan.sessions
                            .iter()
                            .map(|s| s.session_id.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                    continue;
                }
                // A malformed candidate could hide another matching session.
                if scan.errors.is_empty()
                    && let Some(session) = scan.sessions.pop()
                {
                    let saved = if config.auto_silent {
                        core::add::add_discovered_session(session, None)
                    } else {
                        prompt_and_save(session)
                    };
                    match saved {
                        Ok(saved) => {
                            if let Some(saved) = saved {
                                println!("Ark: saved `{}` ({})", saved.id, saved.provider);
                            }
                            continue;
                        }
                        Err(error) => pending_session.last_error = Some(format!("{error:#}")),
                    }
                } else {
                    pending_session.last_error = Some(
                        scan.errors
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| "no matching new session appeared".to_owned()),
                    );
                }
            }
            Err(error) => pending_session.last_error = Some(format!("{error:#}")),
        }
        if std::env::var_os("ARK_AUTO_DEBUG").is_some() {
            eprintln!(
                "Ark auto: retry pending: {}",
                pending_session.last_error.as_deref().unwrap_or("unknown")
            );
        }
        pending_session.attempts = pending_session.attempts.saturating_add(1);
        let delay = [2, 5, 10, 30][pending_session.attempts.saturating_sub(1).min(3) as usize];
        pending_session.next_attempt_at = Some(now + ChronoDuration::seconds(delay));
        unresolved.push(pending_session);
    }

    pending::replace(pid, &unresolved)?;
    Ok(())
}

fn prompt_and_save(session: DiscoveredSession) -> Result<Option<Session>> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        anyhow::bail!("cannot prompt for an alias without an interactive terminal");
    }
    let suggested = core::add::suggested_alias(&session)?;
    let mut prompt_error = None;
    let mut alias_input = String::new();
    loop {
        print_auto_prompt(&session, &suggested, prompt_error.as_deref(), &alias_input)?;
        let alias = match read_alias_answer(&alias_input)? {
            AliasAnswer::Skip => {
                println!();
                return Ok(None);
            }
            AliasAnswer::Automatic => {
                alias_input.clear();
                None
            }
            AliasAnswer::Named(answer) => match parse_alias_answer(&answer) {
                Ok(AliasAnswer::Named(alias)) => {
                    alias_input = answer;
                    Some(alias)
                }
                Ok(AliasAnswer::Automatic | AliasAnswer::Skip) => None,
                Err(error) => {
                    prompt_error = Some(error.to_string());
                    alias_input = answer;
                    continue;
                }
            },
        };
        println!();
        match core::add::add_discovered_session(session.clone(), alias.as_deref()) {
            Ok(saved) => return Ok(saved),
            Err(error) => prompt_error = Some(error.to_string()),
        }
    }
}

enum AliasAnswer {
    Automatic,
    Named(String),
    Skip,
}

fn parse_alias_answer(answer: &str) -> Result<AliasAnswer> {
    let answer = answer.trim();
    if answer.is_empty() {
        return Ok(AliasAnswer::Automatic);
    }
    Ok(AliasAnswer::Named(core::add::normalize_user_alias(answer)?))
}

fn print_auto_prompt(
    session: &DiscoveredSession,
    suggested: &str,
    error: Option<&str>,
    alias_input: &str,
) -> Result<()> {
    let directory = display_directory(&session.cwd);
    let mut stdout = io::stdout();
    writeln!(stdout)?;
    writeln!(stdout, "┌  Ark")?;
    writeln!(stdout, "│")?;
    writeln!(stdout, "◇  Detected a {} session", session.provider)?;
    writeln!(stdout, "│  {directory}")?;
    writeln!(stdout, "│")?;
    writeln!(stdout, "◆  Suggested alias")?;
    writeln!(stdout, "│  {}", suggested.cyan().bold())?;
    if let Some(error) = error {
        writeln!(stdout, "│")?;
        writeln!(stdout, "│  {}", error.red())?;
    }
    writeln!(stdout, "│")?;
    writeln!(
        stdout,
        "└  ↵ save suggestion · type an alias + ↵ to rename · q skip"
    )?;
    write!(stdout, "› {alias_input}")?;
    stdout.flush()?;
    Ok(())
}

fn read_alias_answer(initial_input: &str) -> Result<AliasAnswer> {
    let _raw_mode = RawMode::enable()?;

    if !initial_input.is_empty() {
        return read_named_alias(initial_input.to_owned(), true);
    }

    loop {
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        match key.code {
            KeyCode::Enter => return Ok(AliasAnswer::Automatic),
            KeyCode::Char('q' | 'Q')
                if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
            {
                return Ok(AliasAnswer::Skip);
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Ok(AliasAnswer::Skip);
            }
            KeyCode::Char(character)
                if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
            {
                return read_named_alias(character.to_string(), false);
            }
            _ => {}
        }
    }
}

fn read_named_alias(mut alias: String, mut untouched_prefill: bool) -> Result<AliasAnswer> {
    redraw_alias_input(&alias)?;

    loop {
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        match key.code {
            KeyCode::Enter => return Ok(AliasAnswer::Named(alias)),
            KeyCode::Backspace => {
                alias.pop();
                untouched_prefill = false;
                redraw_alias_input(&alias)?;
            }
            KeyCode::Char('q' | 'Q')
                if untouched_prefill
                    && (key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT) =>
            {
                return Ok(AliasAnswer::Skip);
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Ok(AliasAnswer::Skip);
            }
            KeyCode::Char(character)
                if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
            {
                alias.push(character);
                untouched_prefill = false;
                redraw_alias_input(&alias)?;
            }
            _ => {}
        }
    }
}

fn redraw_alias_input(alias: &str) -> Result<()> {
    let mut stdout = io::stdout();
    queue!(stdout, MoveToColumn(0), Clear(ClearType::CurrentLine))?;
    write!(stdout, "› {alias}")?;
    stdout.flush()?;
    Ok(())
}

fn display_directory(directory: &Path) -> String {
    let Some(home) = dirs::home_dir() else {
        return directory.display().to_string();
    };
    match directory.strip_prefix(home) {
        Ok(relative) if relative.as_os_str().is_empty() => "~".to_owned(),
        Ok(relative) => format!("~/{}", relative.display()),
        Err(_) => directory.display().to_string(),
    }
}

struct RawMode;

impl RawMode {
    fn enable() -> Result<Self> {
        terminal::enable_raw_mode().context("could not enable Ark's alias prompt")?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod tests {
    use crate::slug::MAX_USER_ALIAS_LENGTH;

    use super::{AliasAnswer, parse_alias_answer};

    #[test]
    fn prompt_accepts_a_default_or_user_selected_alias() -> anyhow::Result<()> {
        assert!(matches!(parse_alias_answer("\n")?, AliasAnswer::Automatic));
        assert!(matches!(
            parse_alias_answer("Ark revision")?,
            AliasAnswer::Named(alias) if alias == "ark-revision"
        ));
        assert!(parse_alias_answer(&"x".repeat(MAX_USER_ALIAS_LENGTH + 1)).is_err());
        Ok(())
    }
}
