use std::time::{Duration, Instant};

use anyhow::Result;

use crate::{
    core,
    storage::{MAX_DESCRIPTION_LENGTH, SessionSummary},
};

struct Status {
    text: String,
    expires_at: Instant,
}

pub struct App {
    sessions: Vec<SessionSummary>,
    pub query: String,
    pub searching: bool,
    pub details_open: bool,
    pub editing_description: bool,
    pub description_input: String,
    pub selected: usize,
    status: Option<Status>,
}

impl App {
    pub fn load() -> Result<Self> {
        Ok(Self {
            sessions: core::list::list_sessions()?,
            query: String::new(),
            searching: false,
            details_open: false,
            editing_description: false,
            description_input: String::new(),
            selected: 0,
            status: None,
        })
    }

    pub fn refresh(&mut self) -> Result<()> {
        self.sessions = core::list::list_sessions()?;
        self.clamp_selection();
        Ok(())
    }

    pub fn visible_sessions(&self) -> Vec<&SessionSummary> {
        self.sessions
            .iter()
            .filter(|session| fuzzy_matches(&self.query, &searchable_text(session)))
            .collect()
    }

    pub fn selected_key(&self) -> Option<String> {
        self.selected_session().map(|session| session.id.clone())
    }

    pub fn selected_session(&self) -> Option<&SessionSummary> {
        self.visible_sessions().get(self.selected).copied()
    }

    pub fn move_selection(&mut self, amount: isize) {
        let length = self.visible_sessions().len();
        if length == 0 {
            self.selected = 0;
            return;
        }

        self.selected = (self.selected as isize + amount).clamp(0, length as isize - 1) as usize;
    }

    pub fn append_query(&mut self, character: char) {
        self.query.push(character);
        self.selected = 0;
    }

    pub fn remove_last_query_character(&mut self) {
        self.query.pop();
        self.selected = 0;
    }

    pub fn clear_query(&mut self) {
        self.query.clear();
        self.selected = 0;
    }

    pub fn open_details(&mut self) {
        self.details_open = self.selected_session().is_some();
    }

    pub fn close_details(&mut self) {
        self.details_open = false;
    }

    pub fn set_status(&mut self, status: impl Into<String>) {
        self.status = Some(Status {
            text: status.into(),
            expires_at: Instant::now() + Duration::from_secs(2),
        });
    }

    pub fn set_error(&mut self, error: impl Into<String>) {
        self.status = Some(Status {
            text: error.into(),
            expires_at: Instant::now() + Duration::from_secs(5),
        });
    }

    pub fn status(&self) -> Option<&str> {
        self.status
            .as_ref()
            .filter(|status| status.expires_at > Instant::now())
            .map(|status| status.text.as_str())
    }

    pub fn begin_description_edit(&mut self) {
        if let Some(session) = self.visible_sessions().get(self.selected) {
            self.description_input = session.description.clone();
            self.details_open = false;
            self.editing_description = true;
        }
    }

    pub fn cancel_description_edit(&mut self) {
        self.description_input.clear();
        self.editing_description = false;
    }

    pub fn finish_description_edit(&mut self) {
        self.cancel_description_edit();
    }

    pub fn append_description_character(&mut self, character: char) {
        if self.description_input.chars().count() >= MAX_DESCRIPTION_LENGTH {
            self.set_error(format!(
                "Description is limited to {MAX_DESCRIPTION_LENGTH} characters."
            ));
            return;
        }

        self.description_input.push(character);
    }

    pub fn remove_last_description_character(&mut self) {
        self.description_input.pop();
    }

    pub fn clear_description_input(&mut self) {
        self.description_input.clear();
    }

    fn clamp_selection(&mut self) {
        let length = self.visible_sessions().len();
        self.selected = self.selected.min(length.saturating_sub(1));
    }
}

fn searchable_text(session: &SessionSummary) -> String {
    format!(
        "{} {} {} {}",
        session.id, session.session_id, session.provider, session.description
    )
}

fn fuzzy_matches(query: &str, candidate: &str) -> bool {
    let candidate = candidate.to_lowercase();
    let mut candidate = candidate.chars();

    query
        .to_lowercase()
        .chars()
        .all(|query_character| candidate.any(|character| character == query_character))
}

#[cfg(test)]
mod tests {
    use crate::storage::SessionSummary;

    use super::{App, fuzzy_matches};

    #[test]
    fn fuzzy_match_accepts_characters_in_order() {
        assert!(fuzzy_matches("arf", "auth refactor"));
        assert!(!fuzzy_matches("fra", "auth refactor"));
    }

    #[test]
    fn selected_key_uses_the_filtered_session() {
        let app = App {
            sessions: vec![
                SessionSummary {
                    starred: false,
                    id: "auth-refactor".to_owned(),
                    session_id: "one".to_owned(),
                    provider: "codex".to_owned(),
                    cwd: std::path::PathBuf::from("/example/codex"),
                    description: String::new(),
                },
                SessionSummary {
                    starred: false,
                    id: "deploy".to_owned(),
                    session_id: "two".to_owned(),
                    provider: "claude".to_owned(),
                    cwd: std::path::PathBuf::from("/example/claude"),
                    description: String::new(),
                },
            ],
            query: "dpl".to_owned(),
            searching: false,
            details_open: false,
            editing_description: false,
            description_input: String::new(),
            selected: 0,
            status: None,
        };

        assert_eq!(app.selected_key().as_deref(), Some("deploy"));
    }
}
