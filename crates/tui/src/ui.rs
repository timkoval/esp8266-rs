use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{App, Screen, COMMAND_KINDS};

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(2),
        ])
        .split(area);

    let header = match app.screen {
        Screen::Setup => "ESP8266 relay setup",
        Screen::Main => "ESP8266 relay",
    };
    let header_block = Block::bordered().title(header);
    let header_text = Paragraph::new(Line::from(Span::styled(
        format!("screen: {:?}   Ctrl+C quit   Ctrl+O toggle", app.screen),
        Style::default().fg(Color::Cyan),
    )))
    .block(header_block);
    frame.render_widget(header_text, chunks[0]);

    match app.screen {
        Screen::Setup => draw_setup(frame, app, chunks[1]),
        Screen::Main => draw_main(frame, app, chunks[1]),
    }

    let help = Paragraph::new(app.help_text()).block(Block::bordered().title("keys"));
    frame.render_widget(help, chunks[2]);
}

fn draw_setup(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    let s = &app.setup;
    let mut lines = vec![
        field_line("SoftAP host", s.host.clone(), s.focus == 0, false),
        field_line("Wi-Fi SSID", s.ssid.clone(), s.focus == 1, false),
        field_line("Wi-Fi password", s.password.clone(), s.focus == 2, true),
        field_line(
            "UART baud",
            if s.baud.is_empty() {
                "(default)".to_string()
            } else {
                s.baud.clone()
            },
            s.focus == 3,
            false,
        ),
        Line::from(""),
    ];
    if !s.message.is_empty() {
        lines.push(Line::from(Span::styled(
            s.message.clone(),
            Style::default().fg(Color::Green),
        )));
    }
    if s.busy {
        lines.push(Line::from("joining Wi-Fi..."));
    }
    lines.push(Line::from(
        "Join the board's SoftAP first if you are not already connected.",
    ));
    let block = Block::bordered().title("Provision board");
    frame.render_widget(
        Paragraph::new(lines).block(block).wrap(Wrap { trim: true }),
        area,
    );
}

fn draw_main(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    let m = &app.main;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(6),
            Constraint::Min(4),
        ])
        .split(area);

    let status_text = match (&m.status, &m.status_error) {
        (_, Some(err)) => format!("status unavailable: {err}"),
        (Some(status), None) => format!(
            "mode={} ip={} sta_error={} uart_baud={}",
            status.mode,
            status.ip.as_deref().unwrap_or("-"),
            status.sta_error.as_deref().unwrap_or("-"),
            status
                .uart_baud
                .map(|b| b.to_string())
                .unwrap_or_else(|| "-".to_string())
        ),
        (None, None) => "status not fetched (Ctrl+R)".to_string(),
    };
    let status_block = Block::bordered().title("Board status");
    frame.render_widget(
        Paragraph::new(status_text)
            .block(status_block)
            .wrap(Wrap { trim: true }),
        chunks[0],
    );

    let mut lines = vec![
        field_line("Host", m.host.clone(), m.focus == 0, false),
        chip_line(
            "Command",
            format!("< {} >", COMMAND_KINDS[m.kind]),
            m.focus == 1,
        ),
    ];
    match m.kind {
        1 => {
            lines.push(field_line(
                "Pin (0..255)",
                m.pin.clone(),
                m.focus == 2,
                false,
            ));
            lines.push(field_line(
                "High (true/false)",
                m.high.clone(),
                m.focus == 3,
                false,
            ));
        }
        2 => {
            lines.push(field_line(
                "Pin (0..255)",
                m.pin.clone(),
                m.focus == 2,
                false,
            ));
            lines.push(field_line(
                "Duty (0..255)",
                m.duty.clone(),
                m.focus == 3,
                false,
            ));
        }
        3 => {
            lines.push(field_line(
                "Text (<=64)",
                m.text.clone(),
                m.focus == 2,
                false,
            ));
        }
        4 => {
            lines.push(field_line(
                "Raw hex",
                m.raw_hex.clone(),
                m.focus == 2,
                false,
            ));
        }
        5 => {
            lines.push(field_line(
                "Slides (TOP|BOTTOM|ms;...)",
                m.slides.clone(),
                m.focus == 2,
                false,
            ));
            lines.push(field_line(
                "Repeat forever (true/false)",
                m.repeat.clone(),
                m.focus == 3,
                false,
            ));
        }
        _ => {}
    }
    lines.push(Line::from(""));
    lines.push(Line::from(format!("next seq: {}", m.seq)));
    let form_block = Block::bordered().title("Payload (Enter sends)");
    frame.render_widget(Paragraph::new(lines).block(form_block), chunks[1]);

    let start = m.log.len().saturating_sub(8);
    let log_lines: Vec<Line> = m.log[start..]
        .iter()
        .map(|line| Line::from(line.clone()))
        .collect();
    let log_block = Block::bordered().title("Log");
    frame.render_widget(Paragraph::new(log_lines).block(log_block), chunks[2]);
}

fn field_line(label: &str, value: String, focused: bool, secret: bool) -> Line<'static> {
    let shown = if secret {
        "*".repeat(value.chars().count())
    } else {
        value
    };
    let marker = if focused { "> " } else { "  " };
    let style = if focused {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    Line::from(vec![
        Span::raw(marker.to_string()),
        Span::styled(format!("{label}: {shown}"), style),
    ])
}

fn chip_line(label: &str, value: String, focused: bool) -> Line<'static> {
    let marker = if focused { "> " } else { "  " };
    let style = if focused {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    Line::from(vec![
        Span::raw(marker.to_string()),
        Span::styled(format!("{label}: {value}"), style),
    ])
}
