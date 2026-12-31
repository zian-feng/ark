/// Long enough to be recognizable, short enough for Ark's fixed-width list
/// and picker layouts. This applies to generated aliases only; a user may
/// intentionally choose a longer alias.
pub const MAX_ALIAS_LENGTH: usize = 24;
pub const MAX_AUTOMATIC_ALIAS_WORDS: usize = 4;
pub const MAX_USER_ALIAS_LENGTH: usize = 64;

pub fn slugify(input: &str) -> String {
    let mut slug = String::new();
    let mut needs_separator = false;

    for char in input.chars() {
        if char.is_ascii_alphanumeric() {
            if needs_separator && !slug.is_empty() {
                slug.push('-');
            }

            slug.push(char.to_ascii_lowercase());
            needs_separator = false;
        } else if !slug.is_empty() {
            needs_separator = true;
        }
    }

    slug
}

/// Produces a compact, readable alias from provider-derived text.
pub fn auto_slugify(input: &str) -> String {
    shorten_slug(slugify(input))
}

/// Normalizes a user-selected alias without shortening it.
pub fn user_slugify(input: &str) -> anyhow::Result<String> {
    let slug = slugify(input);
    if slug.is_empty() {
        anyhow::bail!("alias must contain at least one letter or number");
    }
    if slug.chars().count() > MAX_USER_ALIAS_LENGTH {
        anyhow::bail!("alias must be at most {MAX_USER_ALIAS_LENGTH} characters");
    }
    if crate::reserved_alias(&slug) {
        anyhow::bail!("`{slug}` is a reserved Ark command. Try `{slug}-session` instead.");
    }
    Ok(slug)
}

fn shorten_slug(slug: String) -> String {
    let slug = slug
        .split('-')
        .take(MAX_AUTOMATIC_ALIAS_WORDS)
        .collect::<Vec<_>>()
        .join("-");

    if slug.len() <= MAX_ALIAS_LENGTH {
        return slug;
    }

    let prefix = &slug[..MAX_ALIAS_LENGTH];
    // Avoid leaving a clipped word when the useful boundary fits. A single
    // long word still has a deterministic hard limit.
    prefix
        .rfind('-')
        .filter(|&boundary| boundary > 0)
        .map(|boundary| prefix[..boundary].to_owned())
        .unwrap_or_else(|| prefix.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_ALIAS_LENGTH, MAX_AUTOMATIC_ALIAS_WORDS, MAX_USER_ALIAS_LENGTH, auto_slugify, slugify,
        user_slugify,
    };

    #[test]
    fn converts_words_to_kebab_case() {
        assert_eq!(slugify("test name"), "test-name");
    }

    #[test]
    fn lowercases_words() {
        assert_eq!(slugify("Fix OAuth Flow"), "fix-oauth-flow");
    }

    #[test]
    fn collapses_spaces_and_punctuation() {
        assert_eq!(slugify("fix!!!  auth---flow"), "fix-auth-flow");
    }

    #[test]
    fn trims_separators() {
        assert_eq!(slugify("  auth refactor  "), "auth-refactor");
    }

    #[test]
    fn returns_empty_for_no_alphanumeric_text() {
        assert_eq!(slugify("!!!"), "");
    }

    #[test]
    fn automatic_slugs_cap_at_a_word_boundary() {
        assert_eq!(
            auto_slugify("is the ark auto feature over engineered"),
            "is-the-ark-auto"
        );
    }

    #[test]
    fn automatic_slugs_use_at_most_four_words() {
        let slug = auto_slugify("this is all the frontend behavior we need");

        assert_eq!(slug, "this-is-all-the");
        assert!(slug.split('-').count() <= MAX_AUTOMATIC_ALIAS_WORDS);
    }

    #[test]
    fn automatic_single_long_word_is_capped() {
        assert_eq!(
            auto_slugify(&"a".repeat(MAX_ALIAS_LENGTH + 1)).len(),
            MAX_ALIAS_LENGTH
        );
    }

    #[test]
    fn user_slug_is_not_shortened() {
        let alias = "this-is-an-intentionally-long-user-defined-alias";
        assert_eq!(slugify(alias), alias);
    }

    #[test]
    fn rejects_commands_after_normalization() {
        for name in ["add", "Purge!", "prune", "auto", "list", "LS", "help"] {
            assert!(
                user_slugify(name)
                    .unwrap_err()
                    .to_string()
                    .contains("reserved Ark command")
            );
        }
        assert_eq!(user_slugify("Purge Session").unwrap(), "purge-session");
    }

    #[test]
    fn user_alias_has_a_generous_limit_and_a_clear_error() {
        assert!(user_slugify(&"a".repeat(MAX_USER_ALIAS_LENGTH)).is_ok());
        assert!(
            user_slugify(&"a".repeat(MAX_USER_ALIAS_LENGTH + 1))
                .unwrap_err()
                .to_string()
                .contains("at most")
        );
    }
}
