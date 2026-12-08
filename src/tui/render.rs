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

pub fn render(frame: &mut Frame, app: &App) {
    if app.details_open {
        let areas = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(2)])
            .split(frame.area());
        render_details(frame, areas[0], app);
        render_footer(frame, areas[1], app);
        return;
    }

    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(2),
        ])
        .split(frame.area());

    let search_label = if app.editing_description {
        "Description (editing)"
    } else if app.searching {
        "Search (typing)"
    } else {
        "Search (/)"
    };
    let input = if app.editing_description {
        app.description_input.as_str()
    } else {
        app.query.as_str()
    };
    let search =
        Paragraph::new(input).block(Block::default().borders(Borders::ALL).title(search_label));
    frame.render_widget(search, areas[0]);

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
            ListItem::new(Line::from(vec![
                Span::styled(format!("{marker} "), Style::default().fg(Color::Yellow)),
                Span::styled(
                    format!("{alias:<ALIAS_DISPLAY_LENGTH$}"),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("  {:<8}  ", session.provider)),
                Span::raw(session.description.as_str()),
            ]))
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
    frame.render_stateful_widget(list, areas[1], &mut state);

    render_footer(frame, areas[2], app);
}

fn render_details(frame: &mut Frame, area: ratatui::layout::Rect, app: &App) {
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

fn render_footer(frame: &mut Frame, area: ratatui::layout::Rect, app: &App) {
    let footer_text = if app.editing_description {
        format!(
            "↵ save  Esc cancel  Ctrl-U clear  {}/{}",
            app.description_input.chars().count(),
            MAX_DESCRIPTION_LENGTH
        )
    } else if app.details_open {
        "← back  ↵ resume  s star  u unstar  d edit description  q quit".to_owned()
    } else {
        "/ search  ↑↓ move  ↵ resume  → details  s star  u unstar  d edit description  q quit"
            .to_owned()
    };
    let status = app.status().unwrap_or_default();
    let footer_areas = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(status.chars().count() as u16 + 2),
        ])
        .split(area);
    let footer = Paragraph::new(footer_text)
        .block(Block::default().borders(Borders::TOP))
        .wrap(Wrap { trim: true });
    frame.render_widget(footer, footer_areas[0]);

    if !status.is_empty() {
        frame.render_widget(
            Paragraph::new(status).block(Block::default().borders(Borders::TOP)),
            footer_areas[1],
        );
    }
}

fn truncate(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    format!("{}…", value.chars().take(limit - 1).collect::<String>())
}
