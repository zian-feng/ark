use std::time::{Duration, Instant};

use anyhow::Result;

use crate::{core, storage::SessionSummary};

struct Status {
    text: String,
    expires_at: Instant,
}

#[derive(Default)]
pub struct Editor {
    pub alias: String,
    pub description: String,
    pub on_description: bool,
    pub replace: bool,
    pub error: Option<String>,
}

impl Editor {
    pub fn active(&mut self) -> &mut String {
        if self.on_description {
            &mut self.description
        } else {
            &mut self.alias
        }
    }
}

pub struct App {
    sessions: Vec<SessionSummary>,
    pub query: String,
    pub searching: bool,
    pub details_open: bool,
    pub editor: Option<Editor>,
    pub delete_until: Option<Instant>,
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
            editor: None,
            delete_until: None,
            selected: 0,
            status: None,
        })
    }

    pub fn refresh(&mut self) -> Result<()> {
        self.replace_sessions(core::list::list_sessions()?);
        Ok(())
    }

    fn replace_sessions(&mut self, sessions: Vec<SessionSummary>) {
        let key = self
            .selected_session()
            .map(|s| (s.provider.clone(), s.session_id.clone()));
        self.sessions = sessions;
        // Starring changes the sort order. Keep the same session under the cursor.
        if let Some(index) = self.visible_sessions().iter().position(|s| {
            key.as_ref()
                .is_some_and(|(p, id)| p == &s.provider && id == &s.session_id)
        }) {
            self.selected = index;
        } else {
            self.details_open = false;
            self.clamp_selection();
        }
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

    pub fn begin_edit(&mut self) {
        if let Some(s) = self.selected_session() {
            self.editor = Some(Editor {
                alias: if s.id == s.session_id {
                    String::new()
                } else {
                    s.id.clone()
                },
                description: s.description.clone(),
                replace: true,
                ..Editor::default()
            });
            self.status = None;
        }
    }

    pub fn confirming_delete(&self) -> bool {
        self.delete_until
            .is_some_and(|until| Instant::now() < until)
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

    fn sample_app() -> App {
        App {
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
            editor: None,
            delete_until: None,
            selected: 0,
            status: None,
        }
    }

    #[test]
    fn edit_replaces_prefill_and_escape_discards_both_fields() {
        use crate::tui::input::{Action, handle_key};
        use crossterm::event::{KeyCode::*, KeyEvent, KeyModifiers};
        let mut app = sample_app();
        app.sessions[1].description = "old".into();
        for code in [Char('e'), Char('a'), Tab, Char('d'), Char('d')] {
            handle_key(&mut app, code.into());
        }
        let editor = app.editor.as_ref().unwrap();
        assert_eq!(editor.alias, "a");
        assert_eq!(editor.description, "dd");
        handle_key(&mut app, KeyEvent::new(Char('u'), KeyModifiers::CONTROL));
        assert!(app.editor.as_ref().unwrap().description.is_empty());
        assert!(matches!(
            handle_key(&mut app, Enter.into()),
            Action::SaveEdit
        ));
        handle_key(&mut app, Esc.into());
        assert!(app.editor.is_none());
        assert_eq!(app.selected_session().unwrap().description, "old");
    }

    #[test]
    fn delete_requires_two_consecutive_presses_and_protects_stars() {
        use crate::tui::input::{Action, handle_key};
        use crossterm::event::KeyCode::*;
        let mut app = sample_app();
        let d = |app: &mut App| handle_key(app, Char('d').into());
        assert!(matches!(d(&mut app), Action::None));
        assert!(matches!(handle_key(&mut app, Esc.into()), Action::None));
        assert!(matches!(d(&mut app), Action::None));
        handle_key(&mut app, Up.into());
        assert!(matches!(d(&mut app), Action::None));
        app.delete_until = Some(std::time::Instant::now());
        assert!(matches!(d(&mut app), Action::None));
        assert!(matches!(d(&mut app), Action::Delete));
        app.sessions[1].starred = true;
        app.open_details();
        assert!(matches!(d(&mut app), Action::None));
        assert!(!app.confirming_delete());
    }

    #[test]
    fn detail_preview_tracks_selection_and_terminal_width() {
        use crate::tui::{input::handle_key, render::render};
        use crossterm::event::KeyCode::*;
        use ratatui::{Terminal, backend::TestBackend};

        let draw = |app: &App, width| {
            let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
            terminal.draw(|frame| render(frame, app)).unwrap();
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };
        let mut app = sample_app();
        app.clear_query();
        handle_key(&mut app, Right.into());
        let wide = draw(&app, 84);
        assert!(wide.contains("auth-refactor") && wide.contains("deploy"));
        assert!(wide.contains("Session ID: one"));
        handle_key(&mut app, Down.into());
        let moved = draw(&app, 84);
        assert!(moved.contains("Session ID: two") && !moved.contains("Session ID: one"));
        handle_key(&mut app, Char('e').into());
        let editing = draw(&app, 84);
        assert!(editing.contains("auth-refactor") && editing.contains("claude"));
        assert!(editing.contains("Description  0/1000") && editing.contains("[Tab] switch"));
        assert!(!editing.contains("Session ID: two"));
        assert!(!draw(&app, 55).contains("auth-refactor"));
        handle_key(&mut app, Esc.into());
        let narrow = draw(&app, 55);
        assert!(narrow.contains("Session ID: two") && !narrow.contains("auth-refactor"));
        handle_key(&mut app, Up.into());
        assert!(draw(&app, 55).contains("Session ID: one"));
        handle_key(&mut app, Left.into());
        let list = draw(&app, 84);
        assert!(!list.contains("Session details"));
        for hint in ["[s] star/unstar", "[e] edit", "[d] delete", "[q] quit"] {
            assert!(list.contains(hint), "missing {hint}");
        }
        assert_eq!(app.selected_key().as_deref(), Some("auth-refactor"));
        handle_key(&mut app, Char('e').into());
        assert!(draw(&app, 84).contains("deploy"));
        handle_key(&mut app, Esc.into());
        assert!(!app.details_open);
    }

    #[test]
    fn selected_key_uses_the_filtered_session() {
        let app = sample_app();
        assert_eq!(app.selected_key().as_deref(), Some("deploy"));
    }

    #[test]
    fn s_toggles_the_same_session_after_reordering() {
        use crate::tui::input::{Action, handle_key};
        use crossterm::event::KeyCode;

        let mut app = sample_app();
        app.clear_query();
        app.move_selection(1);
        let press = |app: &mut App, c| handle_key(app, KeyCode::Char(c).into());
        assert!(
            matches!(press(&mut app, 's'), Action::SetStarred { key, starred: true } if key == "deploy")
        );
        let mut reordered = app.sessions.clone();
        reordered[1].starred = true;
        reordered.swap(0, 1);
        app.replace_sessions(reordered);
        app.open_details();
        assert!(
            matches!(press(&mut app, 's'), Action::SetStarred { key, starred: false } if key == "deploy")
        );
        assert!(matches!(press(&mut app, 'u'), Action::None));
    }
}
