pub mod add;
pub mod forward;
pub mod list;
pub mod open;
pub mod prune;
pub mod remove;
pub mod star;
pub mod update;

/// Keep the executable and registry key stable for existing Antigravity sessions.
pub fn provider_label(provider: &str) -> &str {
    match provider {
        "agy" => "gemini",
        name => name,
    }
}
