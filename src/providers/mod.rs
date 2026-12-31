mod agy;
mod claude;
mod codex;
pub mod discovery;

use std::{
    collections::HashSet,
    env,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Result, bail};
use chrono::{DateTime, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionIdHint {
    UuidV4,
    UuidV7,
    Other,
}

#[derive(Debug, Clone)]
pub struct DiscoveredSession {
    pub session_id: String,
    pub provider: &'static str,
    pub cwd: PathBuf,
    pub modified_at: DateTime<Utc>,
    pub preview: Option<String>,
}

/// Local, deterministic context suitable for one initial prompt in another
/// provider. Ark never sends this anywhere itself.
#[derive(Debug, Clone)]
pub struct HandoffContext {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub recent_user_requests: Vec<String>,
}

pub trait Provider {
    fn missing_sessions(&self, ids: &mut HashSet<String>) -> Result<()>;
    fn name(&self) -> &'static str;
    fn is_available(&self) -> bool;
    fn id_hint_priority(&self, hint: SessionIdHint) -> u8;
    fn find_session_by_id(&self, session_id: &str) -> Result<Option<DiscoveredSession>>;
    fn auto_session_files(
        &self,
        cwd: &Path,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<PathBuf>>;
    fn read_auto_session(&self, path: &Path) -> Result<Option<discovery::AutoSession>>;
    fn find_recent_session(
        &self,
        cwd: &Path,
        started_at: DateTime<Utc>,
    ) -> Result<Option<DiscoveredSession>>;
    fn extract_handoff(&self, session_id: &str) -> Result<Option<HandoffContext>>;
    fn resume_command(&self, session_id: &str) -> Command;
    fn new_session_command(&self, initial_prompt: &str) -> Command;
}

static CLAUDE: claude::ClaudeProvider = claude::ClaudeProvider;
static CODEX: codex::CodexProvider = codex::CodexProvider;
static AGY: agy::Agy = agy::Agy;

fn all_providers() -> [&'static dyn Provider; 3] {
    [&CLAUDE, &CODEX, &AGY]
}

pub fn get_provider(name: &str) -> Option<&'static dyn Provider> {
    match name {
        "claude" => Some(&CLAUDE),
        "codex" => Some(&CODEX),
        "agy" | "gemini" => Some(&AGY),
        _ => None,
    }
}

pub fn auto_detect_provider(session_id: &str) -> Result<DiscoveredSession> {
    let hint = session_id_hint(session_id);
    let mut providers = all_providers().to_vec();
    providers.sort_by_key(|provider| provider.id_hint_priority(hint));

    let mut matches = Vec::new();
    for provider in providers {
        if let Some(session) = provider.find_session_by_id(session_id)? {
            matches.push(session);
        }
    }

    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => {
            bail!("could not auto-detect a provider for session ID `{session_id}`; use --provider")
        }
        _ => {
            let names = matches
                .iter()
                .map(|session| session.provider)
                .collect::<Vec<_>>()
                .join(", ");
            bail!(
                "session ID `{session_id}` was found in multiple providers ({names}); use --provider"
            )
        }
    }
}

/// Finds sessions owned by providers other than the one the user explicitly selected.
/// This is used only to produce a useful correction when `--provider` is wrong.
pub fn find_session_in_other_providers(
    session_id: &str,
    excluded_provider: &str,
) -> Result<Vec<DiscoveredSession>> {
    let hint = session_id_hint(session_id);
    let mut providers = all_providers()
        .into_iter()
        .filter(|provider| provider.name() != excluded_provider)
        .collect::<Vec<_>>();
    providers.sort_by_key(|provider| provider.id_hint_priority(hint));

    let mut matches = Vec::new();
    for provider in providers {
        if let Some(session) = provider.find_session_by_id(session_id)? {
            matches.push(session);
        }
    }

    Ok(matches)
}

pub fn session_id_hint(session_id: &str) -> SessionIdHint {
    let bytes = session_id.as_bytes();

    if bytes.len() != 36
        || [8, 13, 18, 23].iter().any(|&index| bytes[index] != b'-')
        || bytes
            .iter()
            .enumerate()
            .any(|(index, byte)| ![8, 13, 18, 23].contains(&index) && !byte.is_ascii_hexdigit())
    {
        return SessionIdHint::Other;
    }

    match bytes[14].to_ascii_lowercase() {
        b'4' => SessionIdHint::UuidV4,
        b'7' => SessionIdHint::UuidV7,
        _ => SessionIdHint::Other,
    }
}

pub(crate) fn binary_on_path(binary: &str) -> bool {
    env::var_os("PATH").is_some_and(|paths| {
        env::split_paths(&paths).any(|directory| directory.join(binary).is_file())
    })
}

pub(crate) fn is_non_task_prompt(message: &str) -> bool {
    if is_provider_banner(message) {
        return true;
    }

    let message = message.trim_start();

    if matches!(
        message.split_whitespace().next(),
        Some("/permissions" | "/model" | "/reasoning" | "/compact" | "/recap")
    ) {
        return true;
    }

    let normalized = message.trim();
    if normalized.is_empty()
        || normalized
            .chars()
            .all(|character| character.is_ascii_punctuation())
    {
        return true;
    }

    if matches!(
        normalized.to_ascii_lowercase().as_str(),
        "ok" | "okay" | "yes" | "no" | "continue" | "go" | "thanks"
    ) {
        return true;
    }

    [
        "<environment_context>",
        "<permissions instructions>",
        "<skills_instructions>",
        "<system-reminder>",
        "<local-command-",
        "<command-",
        "<task-notification>",
        "<teammate-message>",
    ]
    .iter()
    .any(|prefix| message.starts_with(prefix))
}

/// Provider startup/update notices can appear in a transcript as if they were
/// user input. They are never useful session descriptions.
pub(crate) fn is_provider_banner(message: &str) -> bool {
    let normalized = message.trim().to_ascii_lowercase();
    let normalized =
        normalized.trim_start_matches(|character: char| !character.is_ascii_alphanumeric());

    normalized.starts_with("codex: update available")
        || normalized.starts_with("claude: update available")
        || normalized.starts_with("update available!")
        || normalized.starts_with("update available:")
        || normalized.starts_with("a new version of codex is available")
}

#[cfg(test)]
mod tests {
    use super::{SessionIdHint, get_provider, is_non_task_prompt, session_id_hint};

    #[test]
    fn finds_the_claude_provider() {
        let provider = get_provider("claude").expect("Claude provider should be registered");
        assert_eq!(provider.name(), "claude");
    }

    #[test]
    fn finds_the_codex_provider() {
        let provider = get_provider("codex").expect("Codex provider should be registered");
        assert_eq!(provider.name(), "codex");
    }

    #[test]
    fn rejects_unknown_providers() {
        assert!(get_provider("unknown").is_none());
    }

    #[test]
    fn detects_uuid_version_hints() {
        assert_eq!(
            session_id_hint("550e8400-e29b-41d4-a716-446655440000"),
            SessionIdHint::UuidV4
        );
        assert_eq!(
            session_id_hint("019bc371-82cf-7d82-ad0b-96d026aaca73"),
            SessionIdHint::UuidV7
        );
        assert_eq!(session_id_hint("not-a-uuid"), SessionIdHint::Other);
    }

    #[test]
    fn ignores_provider_update_banners() {
        assert!(is_non_task_prompt(
            "codex: Update available! 0.153.0 -> 0.164.0"
        ));
        assert!(is_non_task_prompt(
            "✨ Update available! Install the latest version."
        ));
        assert!(!is_non_task_prompt(
            "Update available dependencies in Cargo.toml"
        ));
    }
}
