use crate::{
    App,
    ui::{Layout, rgb},
    web::Kind,
};
use ratatui::{
    prelude::*,
    widgets::{Block, Clear, Paragraph},
};
use unicode_width::UnicodeWidthStr;

pub struct Reader {
    pub panel: Rect,
    pub address: Rect,
    pub back: Rect,
    pub forward: Rect,
    pub body: Rect,
    status: Rect,
}

impl Reader {
    pub fn new(layout: &Layout) -> Self {
        let width = (layout.art.width.saturating_sub(4)).min(98);
        let y = layout.header.bottom();
        let bottom = layout
            .art
            .bottom()
            .saturating_sub(if layout.art.height >= 12 { 2 } else { 0 });
        let panel = Rect::new(
            (layout.art.width - width) / 2,
            y,
            width,
            bottom.saturating_sub(y),
        );
        Self {
            address: Rect::new(panel.x + 9, y + 1, width.saturating_sub(11), 1),
            back: Rect::new(panel.x + 2, y + 1, 3, 1),
            forward: Rect::new(panel.x + 5, y + 1, 3, 1),
            body: Rect::new(
                panel.x + 2,
                y + 3,
                width.saturating_sub(4),
                panel.height.saturating_sub(4),
            ),
            status: Rect::new(
                panel.x + 2,
                panel.bottom().saturating_sub(1),
                width.saturating_sub(4),
                1,
            ),
            panel,
        }
    }

    pub fn link_at(&self, app: &App, point: Position) -> Option<usize> {
        if app.tab().loading() || !self.body.contains(point) {
            return None;
        }
        let view = app.tab().view()?;
        let row = view.rows.get(view.top + (point.y - self.body.y) as usize)?;
        let mut x = (point.x - self.body.x) as usize;
        for run in &row.runs {
            let width = run.text.width();
            if x < width {
                return run.link;
            }
            x -= width;
        }
        None
    }

    pub fn draw(&self, f: &mut Frame, app: &App, graphics: bool) {
        let tab = app.tab();
        let color = rgb(app.scene.accent);
        let dim = Color::Rgb(158, 174, 188);
        let white = Color::Rgb(229, 234, 242);
        let split = Line::from(
            "·".repeat(self.panel.width.saturating_sub(4) as usize)
                .fg(dim),
        );
        f.render_widget(Clear, self.panel);
        f.render_widget(Block::default().bg(app.scene.ground), self.panel);
        let title = if tab.loading() {
            "Cargando…"
        } else if let Some(page) = &tab.live {
            if page.title.is_empty() {
                "Página web"
            } else {
                &page.title
            }
        } else {
            tab.view()
                .map(|view| view.document.title.as_str())
                .unwrap_or("Página web")
        };
        let heading = if let Some((key, _)) = app.notice {
            if key == 3 {
                "Buscador · próximamente"
            } else {
                "Configuración · próximamente"
            }
        } else {
            title
        };
        let row = |y| Rect::new(self.panel.x + 2, y, self.panel.width.saturating_sub(4), 1);
        f.render_widget(
            Paragraph::new(Line::from(vec!["●  ".fg(color), heading.fg(white).bold()])),
            row(self.panel.y),
        );
        f.render_widget(
            "‹".fg(if tab.can_step(-1) { color } else { dim }),
            self.back,
        );
        f.render_widget(
            "›".fg(if tab.can_step(1) { color } else { dim }),
            self.forward,
        );
        let (address, caret) = tab.address.view(self.address.width);
        let address = if app.focused {
            address.fg(white).underlined()
        } else {
            tab.address.text().fg(dim)
        };
        f.render_widget(Paragraph::new(address), self.address);
        if app.focused {
            f.set_cursor_position((self.address.x + caret, self.address.y));
        }
        f.render_widget(split, row(self.panel.y + 2));
        if self.body.height == 0 {
            return;
        }
        if let Some(error) = tab.error {
            f.render_widget(
                Paragraph::new(error.fg(color)).wrap(ratatui::widgets::Wrap { trim: true }),
                self.body,
            );
            return;
        }
        if let Some(page) = &tab.live {
            if let Some(error) = &page.error {
                f.render_widget(
                    Paragraph::new(error.as_str().fg(color))
                        .wrap(ratatui::widgets::Wrap { trim: true }),
                    self.body,
                );
            } else if let Some(frame) = &page.frame {
                if !graphics {
                    frame.draw_text(f, self.body, color, app.scene.ground);
                }
            } else {
                f.render_widget(
                    Paragraph::new("· • ●  Cargando en Chromium".fg(color)),
                    self.body,
                );
            }
            f.render_widget(
                Paragraph::new("Chromium   ·   Ctrl+L URL   ·   Alt+←/→ Historial".fg(dim)),
                self.status,
            );
            return;
        }
        if tab.loading() {
            f.render_widget(
                Paragraph::new("· • ●  Cargando la página".fg(color)),
                self.body,
            );
            return;
        }
        if let Some(view) = tab.view() {
            let hovered = app.pointer.and_then(|point| self.link_at(app, point));
            let lines = view
                .rows
                .iter()
                .skip(view.top)
                .take(self.body.height as usize)
                .map(|row| {
                    let mut spans = Vec::new();
                    for run in &row.runs {
                        let mut style = match row.kind {
                            Kind::Heading => Style::default().fg(color).bold(),
                            Kind::Quote => Style::default().fg(dim).italic(),
                            Kind::Code => Style::default().fg(Color::Rgb(184, 210, 220)),
                            Kind::Text | Kind::List => Style::default().fg(white),
                        };
                        if let Some(id) = run.link {
                            style = style.fg(color).underlined();
                            if hovered == Some(id) || (!app.focused && view.selected == Some(id)) {
                                style = style.reversed();
                            }
                        }
                        spans.push(Span::styled(run.text.as_str(), style));
                    }
                    Line::from(spans)
                })
                .collect::<Vec<_>>();
            f.render_widget(Paragraph::new(lines), self.body);
            let total = view.rows.len();
            let visible = (view.top + self.body.height as usize).min(total);
            let range = format!("{}–{} / {}", (view.top + 1).min(total), visible, total);
            let status = if self.status.width >= 40 {
                format!("{range}   ·   Tab enlaces   ·   Ctrl+L URL")
            } else {
                range
            };
            f.render_widget(Paragraph::new(status.fg(dim)), self.status);
        }
    }
}
