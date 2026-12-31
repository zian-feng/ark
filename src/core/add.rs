use crate::{
    providers::{self, DiscoveredSession},
    slug::{MAX_ALIAS_LENGTH, auto_slugify, user_slugify},
    storage::{Database, MAX_DESCRIPTION_LENGTH, NewSession, Session},
};

use anyhow::{Context, Result, bail};

pub fn add_new_session(
    session_id: &str,
    alias: Option<&str>,
    provider_name: Option<&str>,
    user_description: Option<&str>,
) -> Result<Session> {
    let database = Database::open()?;
    let discovered = match provider_name {
        Some(provider_name) => {
            let provider = providers::get_provider(provider_name)
                .with_context(|| format!("unknown provider `{provider_name}`"))?;

            match provider.find_session_by_id(session_id)? {
                Some(session) => session,
                None => {
                    let matches =
                        providers::find_session_in_other_providers(session_id, provider.name())?;

                    match matches.as_slice() {
                        [session] => bail!(
                            "session ID `{session_id}` was not found in provider `{}`, but it was found in `{}`; retry with `--provider {}` or omit --provider to auto-detect it",
                            provider.name(),
                            session.provider,
                            session.provider,
                        ),
                        [] => bail!(
                            "provider `{}` could not find session ID `{session_id}`",
                            provider.name()
                        ),
                        sessions => {
                            let names = sessions
                                .iter()
                                .map(|session| session.provider)
                                .collect::<Vec<_>>()
                                .join(", ");
                            bail!(
                                "session ID `{session_id}` was not found in provider `{}`, but it was found in multiple other providers ({names}); choose one with --provider",
                                provider.name()
                            )
                        }
                    }
                }
            }
        }
        None => providers::auto_detect_provider(session_id)?,
    };

    let provider = providers::get_provider(discovered.provider)
        .with_context(|| format!("unknown provider `{}`", discovered.provider))?;
    if !provider.is_available() {
        bail!("provider `{}` is not available on PATH", provider.name());
    }

    let description = choose_description(
        user_description,
        discovered.preview.as_deref(),
        provider.name(),
        session_id,
    )?;

    let id = match alias {
        Some(alias) => user_slugify(alias)?,

        None => session_id.to_owned(),
    };

    if let Some(existing_alias) =
        database.find_alias_by_provider_session_id(provider.name(), session_id)?
    {
        if existing_alias == session_id || crate::reserved_alias(&existing_alias) {
            bail!(
                "{} session `{session_id}` is already saved; open it with `ark {session_id}`",
                provider.name()
            );
        }

        bail!(
            "{} session `{session_id}` is already saved as `{existing_alias}`; open it with `ark {existing_alias}` or `ark {session_id}`",
            provider.name()
        );
    }

    if let Some(existing_session_id) = database.find_session_id_by_alias(&id)? {
        bail!(
            "alias `{id}` is already used by session `{existing_session_id}`; choose another alias"
        );
    }

    database.add_session(NewSession {
        id,
        session_id: session_id.to_owned(),
        provider: discovered.provider.to_owned(),
        cwd: discovered.cwd,
        description: Some(description),
        tags: None,
        starred: false,
    })
}

/// Adds a provider session found by Ark itself. Existing sessions are skipped so
/// shell hooks can safely run after every provider command.
pub fn add_discovered_session(
    discovered: DiscoveredSession,
    user_alias: Option<&str>,
) -> Result<Option<Session>> {
    let database = Database::open()?;

    if database
        .find_alias_by_provider_session_id(discovered.provider, &discovered.session_id)?
        .is_some()
    {
        return Ok(None);
    }

    let description = choose_description(
        None,
        discovered.preview.as_deref(),
        discovered.provider,
        &discovered.session_id,
    )?;
    let id = match user_alias {
        Some(alias) => normalize_user_alias(alias)?,
        None => {
            let base_id = automatic_alias(&description, &discovered.session_id);
            next_available_alias(&database, &base_id)?
        }
    };

    if let Some(existing_session_id) = database.find_session_id_by_alias(&id)? {
        bail!(
            "alias `{id}` is already used by session `{existing_session_id}`; choose another alias"
        );
    }

    database
        .add_session(NewSession {
            id,
            session_id: discovered.session_id,
            provider: discovered.provider.to_owned(),
            cwd: discovered.cwd,
            description: Some(description),
            tags: None,
            starred: false,
        })
        .map(Some)
}

/// The fallback shown by prompt-mode auto-save before a user supplies an alias.
pub fn suggested_alias(discovered: &DiscoveredSession) -> Result<String> {
    let description = choose_description(
        None,
        discovered.preview.as_deref(),
        discovered.provider,
        &discovered.session_id,
    )?;
    let database = Database::open()?;
    next_available_alias(
        &database,
        &automatic_alias(&description, &discovered.session_id),
    )
}

pub fn normalize_user_alias(alias: &str) -> Result<String> {
    user_slugify(alias)
}

fn automatic_alias(description: &str, session_id: &str) -> String {
    let alias = auto_slugify(description);
    if alias.is_empty() {
        session_id.to_owned()
    } else {
        alias
    }
}

fn next_available_alias(database: &Database, base_id: &str) -> Result<String> {
    let fallback;
    let base_id = if crate::reserved_alias(base_id) {
        let suffix = "-session";
        let prefix: String = base_id
            .chars()
            .take(MAX_ALIAS_LENGTH - suffix.len())
            .collect();
        fallback = format!("{}{suffix}", prefix.trim_end_matches('-'));
        &fallback
    } else {
        base_id
    };
    if !crate::reserved_alias(base_id) && database.find_session_id_by_alias(base_id)?.is_none() {
        return Ok(base_id.to_owned());
    }

    for number in 2.. {
        let suffix = format!("-{number}");
        let prefix = base_id
            .chars()
            .take(MAX_ALIAS_LENGTH.saturating_sub(suffix.len()))
            .collect::<String>()
            .trim_end_matches('-')
            .to_owned();
        let candidate = format!("{prefix}{suffix}");
        if !crate::reserved_alias(&candidate)
            && database.find_session_id_by_alias(&candidate)?.is_none()
        {
            return Ok(candidate);
        }
    }

    unreachable!("an unbounded integer range always produces a value")
}

fn choose_description(
    user_description: Option<&str>,
    automatic_description: Option<&str>,
    provider: &str,
    session_id: &str,
) -> Result<String> {
    if let Some(description) = user_description
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        if description.chars().count() > MAX_DESCRIPTION_LENGTH {
            bail!("description must be at most {MAX_DESCRIPTION_LENGTH} characters");
        }
        return Ok(description.to_owned());
    }

    Ok(automatic_description
        .and_then(normalize_automatic_description)
        .unwrap_or_else(|| {
            format!(
                "{} session {}",
                super::provider_label(provider),
                &session_id[..session_id.len().min(8)]
            )
        }))
}

fn normalize_automatic_description(description: &str) -> Option<String> {
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if description.is_empty() {
        return None;
    }

    if description.chars().count() <= MAX_DESCRIPTION_LENGTH {
        return Some(description);
    }

    let shortened = description
        .chars()
        .take(MAX_DESCRIPTION_LENGTH - 1)
        .collect::<String>();
    Some(format!("{shortened}…"))
}

#[cfg(test)]
mod tests {
    use crate::storage::MAX_DESCRIPTION_LENGTH;

    use super::{choose_description, next_available_alias};

    #[test]
    fn user_description_overrides_the_automatic_description() {
        assert_eq!(
            choose_description(
                Some("My own description"),
                Some("First Codex prompt"),
                "codex",
                "019bc371-82cf-7d82-ad0b-96d026aaca73"
            )
            .unwrap(),
            "My own description"
        );
    }

    #[test]
    fn automatic_description_uses_a_normalized_prompt() {
        assert_eq!(
            choose_description(
                None,
                Some("Add  \n  rate limiting"),
                "codex",
                "019bc371-82cf-7d82-ad0b-96d026aaca73"
            )
            .unwrap(),
            "Add rate limiting"
        );
    }

    #[test]
    fn missing_descriptions_use_a_provider_fallback() {
        assert_eq!(
            choose_description(None, None, "codex", "019bc371-82cf-7d82-ad0b-96d026aaca73")
                .unwrap(),
            "codex session 019bc371"
        );
    }

    #[test]
    fn rejects_an_overlong_user_description() {
        let error = choose_description(
            Some(&"x".repeat(MAX_DESCRIPTION_LENGTH + 1)),
            None,
            "codex",
            "019bc371-82cf-7d82-ad0b-96d026aaca73",
        )
        .expect_err("an overlong description should be rejected");

        assert!(error.to_string().contains("at most"));
    }

    #[test]
    fn collision_suffix_stays_within_the_alias_limit() -> anyhow::Result<()> {
        let temporary = tempfile::tempdir()?;
        let database = crate::storage::Database::open_at(temporary.path().join("ark.db"))?;
        let base = "a".repeat(crate::slug::MAX_ALIAS_LENGTH);
        database.add_session(crate::storage::NewSession {
            id: base.clone(),
            session_id: "one".to_owned(),
            provider: "codex".to_owned(),
            cwd: temporary.path().to_owned(),
            description: None,
            tags: None,
            starred: false,
        })?;
        let candidate = next_available_alias(&database, &base)?;
        assert_eq!(
            candidate,
            format!("{}-2", "a".repeat(crate::slug::MAX_ALIAS_LENGTH - 2))
        );
        assert_eq!(candidate.len(), crate::slug::MAX_ALIAS_LENGTH);
        Ok(())
    }
}
