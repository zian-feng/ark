use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
};

use crate::storage::MAX_DESCRIPTION_LENGTH;

use super::app::App;

const ALIAS_DISPLAY_LENGTH: usize = 25;
// Borders, selection indicator, star, alias, gap and provider.
const LIST_WIDTH: u16 = 2 + 2 + 2 + ALIAS_DISPLAY_LENGTH as u16 + 2 + 8;
const MIN_DETAILS_WIDTH: u16 = 28;

pub fn render(frame: &mut Frame, app: &App) {
    let panel_open = app.details_open || app.editor.is_some();
    let footer_height = if frame.area().width < 100 { 3 } else { 2 };
    if panel_open
        && (frame.area().width < LIST_WIDTH + MIN_DETAILS_WIDTH
            || (app.editor.is_some() && frame.area().height < 14))
    {
        let areas = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(footer_height)])
            .split(frame.area());
        render_panel(frame, areas[0], app);
        render_footer(frame, areas[1], app);
        return;
    }

    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(footer_height),
        ])
        .split(frame.area());

    let search_label = if app.searching {
        "Search (typing)"
    } else {
        "[/] Search"
    };
    let input = app.query.as_str();
    let search =
        Paragraph::new(input).block(Block::default().borders(Borders::ALL).title(search_label));
    frame.render_widget(search, areas[0]);

    let list_area = if panel_open {
        let [list, details] = Layout::horizontal([
            Constraint::Length(LIST_WIDTH),
            Constraint::Min(MIN_DETAILS_WIDTH),
        ])
        .areas(areas[1]);
        render_panel(frame, details, app);
        list
    } else {
        areas[1]
    };

    let sessions = app.visible_sessions();
    let items = sessions
        .iter()
        .map(|session| {
            let marker = if session.starred { "★" } else { " " };
            let alias = if session.id == session.session_id {
                "—"
            } else {
                &session.id
            };
            let alias = truncate(alias, ALIAS_DISPLAY_LENGTH);
            let mut spans = vec![
                Span::styled(format!("{marker} "), Style::default().fg(Color::Yellow)),
                Span::styled(
                    format!("{alias:<ALIAS_DISPLAY_LENGTH$}"),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("  {:<8}", session.provider)),
            ];
            if !panel_open {
                spans.push(Span::raw("  "));
                spans.push(Span::raw(session.description.as_str()));
            }
            ListItem::new(Line::from(spans))
        })
        .collect::<Vec<_>>();

    let title = format!("Ark sessions ({})", sessions.len());
    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title(title))
        .highlight_style(Style::default().bg(Color::DarkGray))
        .highlight_symbol("› ");
    let mut state = ListState::default();
    if !sessions.is_empty() {
        state.select(Some(app.selected));
    }
    frame.render_stateful_widget(list, list_area, &mut state);

    render_footer(frame, areas[2], app);
}

fn render_panel(frame: &mut Frame, area: ratatui::layout::Rect, app: &App) {
    if let Some(editor) = &app.editor {
        render_editor(frame, area, editor);
        return;
    }
    let Some(session) = app.selected_session() else {
        return;
    };

    let alias = if session.id == session.session_id {
        "—"
    } else {
        session.id.as_str()
    };
    let description = if session.description.is_empty() {
        "—"
    } else {
        session.description.as_str()
    };
    let details = format!(
        "Alias: {alias}\n\
         Session ID: {}\n\
         Provider: {}\n\
         Directory: {}\n\n\
         Description:\n{description}",
        session.session_id,
        session.provider,
        session.cwd.display(),
    );
    frame.render_widget(
        Paragraph::new(details)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Session details"),
            )
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn render_editor(frame: &mut Frame, area: ratatui::layout::Rect, editor: &super::app::Editor) {
    let areas = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Min(1),
    ])
    .split(area);
    for (index, (label, value, limit)) in [
        ("Alias", &editor.alias, crate::slug::MAX_USER_ALIAS_LENGTH),
        ("Description", &editor.description, MAX_DESCRIPTION_LENGTH),
    ]
    .into_iter()
    .enumerate()
    {
        let active = editor.on_description == (index == 1);
        let area = areas[index];
        let title = format!(" {label}  {}/{} ", value.chars().count(), limit);
        let mut block = Block::bordered().title(title);
        let mut line = Line::from(value.replace(['\n', '\r', '\t'], " "));
        if active {
            block = block.border_style(Style::default().fg(Color::Cyan));
            if editor.replace {
                line = line.style(Style::default().add_modifier(Modifier::REVERSED));
            }
        }
        let width = line.width() as u16;
        let offset = if active && !editor.replace {
            width.saturating_sub(area.width.saturating_sub(3))
        } else {
            0
        };
        if active && (!editor.replace || value.is_empty()) && area.width >= 3 && area.height >= 3 {
            frame.set_cursor_position((area.x + 1 + width - offset, area.y + 1));
        }
        frame.render_widget(Paragraph::new(line).block(block).scroll((0, offset)), area);
    }
    if let Some(error) = &editor.error {
        frame.render_widget(
            Paragraph::new(error.as_str())
                .style(Style::default().fg(Color::Red))
                .wrap(Wrap { trim: true }),
            areas[2],
        );
    }
}

fn render_footer(frame: &mut Frame, area: ratatui::layout::Rect, app: &App) {
    if app.editor.is_some() {
        frame.render_widget(
            Paragraph::new("[Tab] switch  [↵] save  [Esc] cancel  [Ctrl+U] clear  [→] append")
                .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }
    if app.confirming_delete() {
        let id = truncate(
            &app.selected_key().unwrap_or_default(),
            (area.width as usize).saturating_sub(38).max(1),
        );
        frame.render_widget(
            Paragraph::new(format!("[d] confirm  [Esc] cancel  Delete {id}?"))
                .style(Style::default().fg(Color::Red))
                .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }
    let footer_text = if app.searching {
        "[↵] apply  [Esc] clear"
    } else if app.details_open {
        "[↑↓] move  [←] back  [↵] resume  [s] star/unstar  [e] edit  [d] delete  [q] quit"
    } else {
        "[/] search  [↑↓] move  [↵] resume  [→] details  [s] star/unstar  [e] edit  [d] delete  [q] quit"
    };
    let mut block = Block::default().borders(Borders::TOP);
    if let Some(status) = app.status() {
        block = block.title(Line::from(status).right_aligned());
    }
    // Wrap between shortcuts so a key never gets separated from its label.
    let mut hints = String::new();
    let mut used = 0;
    for hint in footer_text.split("  ") {
        let width = Line::from(hint).width();
        if used > 0 {
            if used + 2 + width > usize::from(area.width) {
                hints.push('\n');
                used = 0;
            } else {
                hints.push_str("  ");
                used += 2;
            }
        }
        hints.push_str(hint);
        used += width;
    }
    let footer = Paragraph::new(hints).block(block);
    frame.render_widget(footer, area);
}

fn truncate(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    format!("{}…", value.chars().take(limit - 1).collect::<String>())
}
