use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::app::App;

pub enum Action {
    None,
    Quit,
    Resume(String),
    SetStarred { key: String, starred: bool },
    SaveEdit,
    Delete,
}

pub fn handle_event(app: &mut App, event: Event) -> Action {
    match event {
        Event::Key(key) if key.kind == KeyEventKind::Press => handle_key(app, key),
        Event::Paste(text) if app.editor.is_some() || app.searching => {
            // A paste is one text edit. Never dispatch its contents as shortcuts.
            let chars = single_line(&text);
            if let Some(editor) = &mut app.editor {
                let text: String = chars.collect();
                if !text.trim().is_empty() {
                    editor.insert(&text);
                }
            } else {
                app.append_query(chars);
            }
            Action::None
        }
        _ => Action::None,
    }
}

// Normalize lazily so a full query never processes the rest of a large paste.
fn single_line(text: &str) -> impl Iterator<Item = char> + '_ {
    text.split(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        .filter(|part| !part.is_empty())
        .enumerate()
        .flat_map(|(index, part)| (index > 0).then_some(' ').into_iter().chain(part.chars()))
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> Action {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Action::Quit;
    }

    if let Some(editor) = &mut app.editor {
        if key.code == KeyCode::Esc {
            app.editor = None;
            return Action::None;
        }
        return handle_edit_key(editor, key);
    }
    if app.searching {
        return handle_search_key(app, key);
    }
    let confirming = app.confirming_delete();
    app.delete_until = None;
    match key.code {
        KeyCode::Esc if confirming => return Action::None,
        KeyCode::Esc if !app.query.is_empty() => {
            app.clear_query();
            return Action::None;
        }
        KeyCode::Char('d') if key.modifiers.is_empty() => {
            if let Some(session) = app.selected_session() {
                if session.starred {
                    app.set_error("Starred. Press [s] to unstar before deleting.");
                } else if confirming {
                    return Action::Delete;
                } else {
                    app.delete_until =
                        Some(std::time::Instant::now() + std::time::Duration::from_secs(3));
                }
            }
            return Action::None;
        }
        KeyCode::Char('e') => {
            app.begin_edit();
            return Action::None;
        }
        _ => {}
    }
    match key.code {
        KeyCode::Left | KeyCode::Esc if app.details_open => {
            app.close_details();
            Action::None
        }
        KeyCode::Up | KeyCode::Char('k') => {
            app.move_selection(-1);
            Action::None
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.move_selection(1);
            Action::None
        }
        KeyCode::Enter => app.selected_key().map_or(Action::None, Action::Resume),
        KeyCode::Char('s') => toggle_star(app),
        KeyCode::Right => {
            app.open_details();
            Action::None
        }
        KeyCode::Char('/') => {
            app.searching = true;
            Action::None
        }
        KeyCode::Esc | KeyCode::Char('q') => Action::Quit,
        _ => Action::None,
    }
}

fn toggle_star(app: &App) -> Action {
    app.selected_session()
        .map_or(Action::None, |session| Action::SetStarred {
            key: session.id.clone(),
            starred: !session.starred,
        })
}

fn handle_edit_key(editor: &mut super::app::Editor, key: KeyEvent) -> Action {
    match key.code {
        KeyCode::Enter => return Action::SaveEdit,
        KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
            editor.on_description = !editor.on_description;
            editor.replace = true;
        }
        KeyCode::Backspace => {
            editor.active().pop();
            editor.replace = false;
        }
        KeyCode::Right | KeyCode::End => editor.replace = false,
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            editor.active().clear();
            editor.replace = false;
        }
        KeyCode::Char(c) if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT => {
            editor.insert(c.encode_utf8(&mut [0; 4]));
            return Action::None;
        }
        _ => return Action::None,
    }
    editor.error = None;
    Action::None
}

fn handle_search_key(app: &mut App, key: KeyEvent) -> Action {
    let word = key
        .modifiers
        .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Esc => {
            app.searching = false;
            app.clear_query();
        }
        KeyCode::Enter => return app.selected_key().map_or(Action::None, Action::Resume),
        KeyCode::Tab => app.searching = false,
        KeyCode::Home => app.cursor = 0,
        KeyCode::End => app.cursor = app.query.len(),
        KeyCode::Left => app.move_cursor(false, word),
        KeyCode::Right => app.move_cursor(true, word),
        KeyCode::Char('b') if key.modifiers == KeyModifiers::ALT => app.move_cursor(false, true),
        KeyCode::Char('f') if key.modifiers == KeyModifiers::ALT => app.move_cursor(true, true),
        KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => app.clear_query(),
        KeyCode::Char('w') if key.modifiers == KeyModifiers::CONTROL => {
            app.delete_query(false, true)
        }
        KeyCode::Up => app.move_selection(-1),
        KeyCode::Down => app.move_selection(1),
        KeyCode::Backspace => app.delete_query(false, word),
        KeyCode::Delete => app.delete_query(true, word),
        KeyCode::Char(character)
            if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
        {
            app.append_query(std::iter::once(character));
        }
        _ => {}
    }

    Action::None
}
