use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::App;

pub enum Action {
    None,
    Quit,
    Resume(String),
    SetStarred { key: String, starred: bool },
    SaveEdit,
    Delete,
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
        KeyCode::Char('/') if !app.details_open => {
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
            if editor.replace {
                editor.active().clear();
            }
            editor.replace = false;
            editor.active().push(c);
        }
        _ => return Action::None,
    }
    editor.error = None;
    Action::None
}

fn handle_search_key(app: &mut App, key: KeyEvent) -> Action {
    match key.code {
        KeyCode::Esc => {
            app.searching = false;
            app.clear_query();
        }
        KeyCode::Enter => app.searching = false,
        KeyCode::Backspace => app.remove_last_query_character(),
        KeyCode::Char(character)
            if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
        {
            app.append_query(character);
        }
        _ => {}
    }

    Action::None
}
