use std::time::{Duration, Instant};

use anyhow::Result;
use unicode_segmentation::UnicodeSegmentation;

use crate::{core, storage::SessionSummary};

const MAX_QUERY_LENGTH: usize = 256;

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
    pub fn insert(&mut self, text: &str) {
        use crate::{
            slug::{MAX_USER_ALIAS_LENGTH, slugify},
            storage::MAX_DESCRIPTION_LENGTH,
        };
        let mut next = if self.replace {
            String::new()
        } else {
            self.active().clone()
        };
        next.push_str(text);
        if self.on_description && next.chars().count() > MAX_DESCRIPTION_LENGTH {
            self.error = Some(format!(
                "Description exceeds {MAX_DESCRIPTION_LENGTH} characters."
            ));
            return;
        }
        if !self.on_description && slugify(&next).len() > MAX_USER_ALIAS_LENGTH {
            self.error = Some(format!("Alias exceeds {MAX_USER_ALIAS_LENGTH} characters."));
            return;
        }
        *self.active() = next;
        self.replace = false;
        self.error = None;
    }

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
    pub cursor: usize,
    pub show_counts: bool,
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
            cursor: 0,
            show_counts: crate::config::Config::load()?
                .show_search_counts
                .unwrap_or(true),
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

    pub fn results(&self) -> Vec<super::search::Hit<'_>> {
        super::search::results(&self.sessions, &self.query)
    }

    pub fn total(&self) -> usize {
        self.sessions.len()
    }

    pub fn visible_sessions(&self) -> Vec<&SessionSummary> {
        self.results().into_iter().map(|hit| hit.session).collect()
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

    pub fn append_query(&mut self, chars: impl Iterator<Item = char>) {
        let remaining = MAX_QUERY_LENGTH.saturating_sub(self.query.chars().count());
        let text: String = chars.take(remaining).collect();
        if text.is_empty() {
            return;
        }
        self.query.insert_str(self.cursor, &text);
        self.cursor += text.len();
        self.cursor = self
            .query
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i >= self.cursor)
            .unwrap_or(self.query.len());
        self.selected = 0;
    }

    pub fn move_cursor(&mut self, forward: bool, word: bool) {
        fn distance<'a>(parts: impl Iterator<Item = &'a str>, word: bool) -> usize {
            let mut distance = 0;
            let mut inside = false;
            for part in parts {
                let alphanumeric = part.chars().any(char::is_alphanumeric);
                if inside && !alphanumeric {
                    break;
                }
                distance += part.len();
                if !word {
                    break;
                }
                inside = alphanumeric;
            }
            distance
        }
        if forward {
            self.cursor += distance(self.query[self.cursor..].graphemes(true), word);
        } else {
            self.cursor -= distance(self.query[..self.cursor].graphemes(true).rev(), word);
        }
    }

    pub fn delete_query(&mut self, forward: bool, word: bool) {
        let old = self.cursor;
        self.move_cursor(forward, word);
        if old != self.cursor {
            let start = old.min(self.cursor);
            self.query.replace_range(start..old.max(self.cursor), "");
            self.cursor = start;
            self.selected = 0;
        }
    }

    pub fn clear_query(&mut self) {
        self.query.clear();
        self.cursor = 0;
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

#[cfg(test)]
mod tests {
    use super::App;
    use crate::storage::SessionSummary;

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
            cursor: 3,
            show_counts: true,
            searching: false,
            details_open: false,
            editor: None,
            delete_until: None,
            selected: 0,
            status: None,
        }
    }

    #[test]
    fn ranked_terms_are_independent_and_stable() {
        let mut app = sample_app();
        app.sessions[0].starred = true;
        app.sessions[0].description = "Deploy changes".into();
        let ids = |query| {
            super::super::search::results(&app.sessions, query)
                .into_iter()
                .map(|h| h.session.id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("deploy"), ["deploy", "auth-refactor"]);
        assert_eq!(ids("CLAUDE dpl"), ["deploy"]);
        assert_eq!(ids("dpl claude"), ids("claude dpl"));
        assert_eq!(ids("two"), ["deploy"]);
        assert!(ids("refactorcodex").is_empty());
        assert_eq!(ids(""), ["auth-refactor", "deploy"]);
    }

    #[test]
    fn resume_tab_and_escape_have_distinct_effects() {
        use crate::tui::input::{Action, handle_key};
        use crossterm::event::KeyCode::*;
        let mut app = sample_app();
        app.open_details();
        handle_key(&mut app, Char('/').into());
        assert!(matches!(handle_key(&mut app,Enter.into()),Action::Resume(id) if id=="deploy"));
        handle_key(&mut app, Char('z').into());
        assert!(matches!(handle_key(&mut app, Enter.into()), Action::None));
        assert!(app.searching);
        handle_key(&mut app, Tab.into());
        assert!(!app.searching && !app.query.is_empty());
        handle_key(&mut app, Esc.into());
        assert!(app.query.is_empty() && app.details_open);
        handle_key(&mut app, Esc.into());
        assert!(!app.details_open);
        assert!(matches!(handle_key(&mut app, Esc.into()), Action::Quit));
    }

    #[test]
    fn edit_search_at_grapheme_and_word_boundaries() {
        use crate::tui::input::{handle_event, handle_key};
        use crossterm::event::{Event, KeyCode::*, KeyEvent, KeyModifiers};
        let mut app = sample_app();
        app.searching = true;
        app.clear_query();
        app.append_query("ark-dev 世界".chars());
        handle_key(&mut app, KeyEvent::new(Left, KeyModifiers::ALT));
        assert_eq!(&app.query[..app.cursor], "ark-dev ");
        handle_key(&mut app, KeyEvent::new(Char('b'), KeyModifiers::ALT));
        assert_eq!(&app.query[..app.cursor], "ark-");
        handle_event(&mut app, Event::Paste("👩‍💻".into()));
        handle_key(&mut app, Backspace.into());
        assert_eq!(app.query, "ark-dev 世界");
        handle_key(&mut app, KeyEvent::new(Right, KeyModifiers::CONTROL));
        handle_key(&mut app, KeyEvent::new(Char('w'), KeyModifiers::CONTROL));
        assert_eq!(app.query, "ark- 世界");
        handle_key(&mut app, Home.into());
        handle_key(&mut app, Delete.into());
        assert_eq!(app.query, "rk- 世界");
        handle_key(&mut app, KeyEvent::new(Char('u'), KeyModifiers::CONTROL));
        assert!(app.query.is_empty() && app.searching);
    }

    #[test]
    fn paste_is_one_edit_and_never_runs_commands() {
        use crate::tui::input::{Action, handle_event};
        use crossterm::event::Event;
        let mut app = sample_app();
        let paste = |app: &mut App, text: &str| {
            assert!(matches!(
                handle_event(app, Event::Paste(text.into())),
                Action::None
            ));
        };
        paste(&mut app, "ddqs");
        assert!(!app.confirming_delete());
        app.begin_edit();
        paste(&mut app, "Fix login\r\ndd");
        let editor = app.editor.as_mut().unwrap();
        assert_eq!(editor.alias, "Fix login dd");
        editor.on_description = true;
        editor.replace = true;
        paste(&mut app, "Fix login\ndd\t你好🙂\r\n");
        paste(&mut app, " more");
        assert_eq!(
            app.editor.as_ref().unwrap().description,
            "Fix login dd 你好🙂 more"
        );
        app.editor = None;
        app.clear_query();
        app.searching = true;
        app.selected = 1;
        paste(&mut app, "deploy\n");
        assert!(app.searching);
        assert_eq!(app.query, "deploy");
        assert_eq!(app.selected_key().as_deref(), Some("deploy"));
    }

    #[test]
    fn search_silently_truncates_paste_and_typing_at_256_characters() {
        use crate::tui::input::handle_event;
        use crossterm::event::{Event, KeyCode};
        let mut app = sample_app();
        app.searching = true;
        handle_event(&mut app, Event::Paste("界".repeat(300)));
        assert_eq!(app.query, format!("dpl{}", "界".repeat(253)));
        handle_event(&mut app, Event::Key(KeyCode::Char('x').into()));
        assert_eq!(app.query.chars().count(), 256);
        app.delete_query(false, false);
        handle_event(&mut app, Event::Paste("🙂dd".into()));
        assert!(app.query.ends_with('🙂'));
        assert_eq!(app.query.chars().count(), 256);
        assert!(app.status().is_none());
    }

    #[test]
    fn oversized_paste_preserves_text_and_selection() {
        let mut app = sample_app();
        app.begin_edit();
        let editor = app.editor.as_mut().unwrap();
        editor.insert(&"a".repeat(65));
        assert!(editor.error.is_some() && editor.replace);
        assert_eq!(editor.alias, "deploy");
        editor.insert(&"a".repeat(64));
        assert!(editor.error.is_none());
        editor.on_description = true;
        editor.insert(&"界".repeat(1000));
        editor.insert("dd");
        assert!(editor.error.is_some());
        assert_eq!(editor.description, "界".repeat(1000));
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
    fn search_focus_highlights_border_and_scrolls_to_cursor() {
        use crate::tui::{input::handle_key, render::render};
        use crossterm::event::KeyCode::{Char, Tab};
        use ratatui::{Terminal, backend::TestBackend, style::Color};

        let mut app = sample_app();
        let mut terminal = Terminal::new(TestBackend::new(55, 24)).unwrap();
        handle_key(&mut app, Char('/').into());
        terminal.draw(|frame| render(frame, &app)).unwrap();
        assert_eq!(terminal.backend().buffer()[(0, 0)].fg, Color::Cyan);
        assert_eq!(terminal.get_cursor_position().unwrap().x, 4);
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(5, 4)].fg, Color::Cyan);
        assert_ne!(buffer[(6, 4)].fg, Color::Cyan);
        let title = |terminal: &Terminal<TestBackend>| {
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
        };
        assert!(title(&terminal).contains("1 of 2"));
        app.show_counts = false;
        terminal.draw(|frame| render(frame, &app)).unwrap();
        assert!(!title(&terminal).contains("1 of 2"));
        app.append_query("x".repeat(80).chars().chain(['z']));
        terminal.draw(|frame| render(frame, &app)).unwrap();
        assert_eq!(terminal.get_cursor_position().unwrap().x, 53);
        assert_eq!(terminal.backend().buffer()[(52, 1)].symbol(), "z");
        handle_key(&mut app, Tab.into());
        terminal.draw(|frame| render(frame, &app)).unwrap();
        assert_ne!(terminal.backend().buffer()[(0, 0)].fg, Color::Cyan);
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
        assert!(wide.contains("[/] search"));
        handle_key(&mut app, Char('/').into());
        handle_key(&mut app, Char('e').into());
        handle_key(&mut app, Down.into());
        assert!(app.searching && app.query == "e");
        assert!(draw(&app, 84).contains("Session ID: two"));
        handle_key(&mut app, Up.into());
        assert!(draw(&app, 84).contains("Session ID: one"));
        handle_key(&mut app, Char('p').into());
        handle_key(&mut app, Char('l').into());
        for width in [55, 84] {
            let filtered = draw(&app, width);
            assert!(filtered.contains("Search (typing)") && filtered.contains("Session ID: two"));
        }
        handle_key(&mut app, Tab.into());
        assert!(!app.searching && app.details_open);
        assert_eq!(app.selected_key().as_deref(), Some("deploy"));
        handle_key(&mut app, Char('/').into());
        handle_key(&mut app, Char('z').into());
        assert!(draw(&app, 55).contains("No matching sessions."));
        handle_key(&mut app, Esc.into());
        assert!(app.details_open && !app.searching && app.query.is_empty());
        handle_key(&mut app, Down.into());
        let moved = draw(&app, 84);
        assert!(moved.contains("Session ID: two") && !moved.contains("Session ID: one"));
        handle_key(&mut app, Char('e').into());
        let editing = draw(&app, 84);
        assert!(editing.contains("auth-refactor") && editing.contains("claude"));
        assert!(editing.contains("Description  0/1000") && editing.contains("[tab] switch"));
        assert!(!editing.contains("Session ID: two"));
        assert!(!draw(&app, 55).contains("auth-refactor"));
        handle_key(&mut app, Esc.into());
        handle_key(&mut app, Char('d').into());
        assert!(draw(&app, 55).contains("Delete deploy?  [d] confirm  [esc] cancel"));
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
