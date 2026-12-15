use crate::{
    App,
    art::{DOTS, Scene},
    shortcuts::{Action, HELP, HELP_COMPACT},
};
use ratatui::{prelude::*, widgets::Paragraph};
use unicode_width::UnicodeWidthStr;

const WHITE: Color = Color::Rgb(240, 246, 251);
const DIM: Color = Color::Rgb(163, 177, 195);

pub const FOOTER: [Action; 4] = [
    Action::Help,
    Action::Background,
    Action::SearchEngine,
    Action::Settings,
];

pub struct Layout {
    pub header: Rect,
    pub art: Rect,
    pub field: Rect,
    pub input: Rect,
    pub buttons: Vec<(Rect, &'static str)>,
    pub bar: Rect,
}
impl Layout {
    pub fn new(area: Rect) -> Self {
        let w = area.width;
        let h = area.height;
        let bar_h = 1.min(h);
        // Sixel advances to the next row after an image. Leave a native
        // bottom margin so drawing the last outline cannot scroll the screen.
        let margin = u16::from(h >= 15);
        let art = Rect::new(0, 0, w, h - bar_h - margin);
        let bar = Rect::new(0, art.height, w, bar_h);
        let fw = w.saturating_sub(4).min(68);
        let field = Rect::new((w - fw) / 2, (h / 2).saturating_sub(1), fw, 3);
        let input = Rect::new(field.x + 4, field.y + 1, fw.saturating_sub(6), 1);
        let labels = if w >= 52 {
            ["Atajos", "Fondo", "Buscador", "Ajustes"]
        } else {
            ["", "", "", ""]
        };
        let mut x = 1;
        let mut buttons = vec![];
        for label in labels {
            let width = 4 + if label.is_empty() {
                0
            } else {
                1 + label.width() as u16
            };
            buttons.push((Rect::new(x, bar.y, width, bar.height), label));
            x += width + 1;
        }
        Self {
            header: Rect::new(0, 0, w, 1),
            art,
            field,
            input,
            buttons,
            bar,
        }
    }
}

// The two renderers leave exactly these cells to the terminal font.
pub struct Label {
    pub rect: Rect,
    pub line: Line<'static>,
}

pub fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::Rgb(r, g, b)
}

impl Layout {
    pub fn labels(&self, chrome: &Chrome, notice: Option<u8>, accent: Color) -> Vec<Label> {
        let mut labels = vec![];
        let title = match notice {
            Some(3) => " Buscador · próximamente ",
            Some(4) => " Configuración · próximamente ",
            _ => " s p a r s e ",
        };
        let title = if title.width() + 4 > self.field.width as usize {
            " Próximamente "
        } else {
            title
        };
        if let Some(scroll) = chrome.help {
            self.help_labels(&mut labels, scroll, accent);
        } else {
            labels.push(Label {
                rect: Rect::new(self.field.x + 3, self.field.y, title.width() as u16, 1),
                line: Line::from(title.fg(accent).bold()),
            });
        }
        for tab in &chrome.tabs {
            let name = format!("Pestaña {}", tab.index + 1);
            let ink = if tab.index == chrome.active {
                accent
            } else {
                DIM
            };
            labels.push(Label {
                rect: Rect::new(tab.rect.x + 1, tab.rect.y, tab.close.x - tab.rect.x - 1, 1),
                line: Line::from(name.fg(ink)),
            });
            labels.push(Label {
                rect: tab.close,
                line: Line::from("×".fg(ink)),
            });
        }
        for (rect, symbol) in [
            (chrome.previous, "‹"),
            (Some(chrome.add), "+"),
            (chrome.next, "›"),
        ] {
            if let Some(rect) = rect {
                labels.push(Label {
                    rect: Rect::new(rect.x + 1, rect.y, 1, 1),
                    line: Line::from(symbol.fg(accent).bold()),
                });
            }
        }
        let markers = self.markers();
        labels.push(Label {
            rect: Rect::new(
                self.header.right() - markers.width() as u16 - 1,
                0,
                markers.width() as u16,
                1,
            ),
            line: Line::from(markers.fg(DIM)),
        });
        for (i, (rect, label)) in self.buttons.iter().enumerate() {
            let key = format!("F{}", i + 1)
                .fg(if i <= 1 { accent } else { DIM })
                .bold();
            let caption = if label.is_empty() {
                String::new()
            } else {
                format!(" {label}")
            };
            labels.push(Label {
                rect: Rect::new(rect.x + 1, rect.y, rect.width - 2, 1),
                line: Line::from(vec![key, caption.fg(if i <= 1 { WHITE } else { DIM })]),
            });
        }
        labels
    }
}

pub enum TabAction {
    Run(Action),
    Close(usize),
}

pub struct TabButton {
    pub index: usize,
    pub rect: Rect,
    pub close: Rect,
}

pub struct Chrome {
    pub active: usize,
    pub tabs: Vec<TabButton>,
    pub add: Rect,
    pub previous: Option<Rect>,
    pub next: Option<Rect>,
    pub help: Option<usize>,
}

impl Layout {
    fn markers(&self) -> &'static str {
        if self.header.width >= 42 {
            "Marcadores"
        } else {
            "Marc."
        }
    }

    pub fn chrome(&self, count: usize, active: usize, help: Option<usize>) -> Chrome {
        let w = self.header.width - self.markers().width() as u16 - 2;
        let height = self.header.height;
        let tab_width = 13;
        let overflow = count > ((w - 4) / (tab_width + 1)) as usize;
        let sides = if overflow { 6 } else { 0 };
        let capacity = ((w - 4 - sides) / (tab_width + 1)).max(1) as usize;
        let first = active
            .saturating_sub(capacity - 1)
            .min(count.saturating_sub(capacity));
        let end = (first + capacity).min(count);
        let mut x = if overflow { 4 } else { 1 };
        let tabs = (first..end)
            .map(|index| {
                let rect = Rect::new(x, 0, tab_width, height);
                let close = Rect::new(rect.right() - 2, height / 2, 1, 1);
                x = rect.right() + 1;
                TabButton { index, rect, close }
            })
            .collect();
        let add = Rect::new(x, 0, 3, height);
        Chrome {
            tabs,
            active,
            add,
            help,
            previous: (first > 0).then(|| Rect::new(1, 0, 3, height)),
            next: (end < count).then(|| Rect::new(add.right(), 0, 3, height)),
        }
    }

    pub fn tab_action(&self, point: Position, count: usize, active: usize) -> Option<TabAction> {
        if !self.header.contains(point) {
            return None;
        }
        let chrome = self.chrome(count, active, None);
        for tab in &chrome.tabs {
            if tab.close.contains(point) {
                return Some(TabAction::Close(tab.index));
            }
            if tab.rect.contains(point) {
                return Some(TabAction::Run(Action::SelectTab(tab.index)));
            }
        }
        if chrome.add.contains(point) {
            return Some(TabAction::Run(Action::NewTab));
        }
        if chrome.previous.is_some_and(|r| r.contains(point)) {
            return Some(TabAction::Run(Action::SelectTab(
                chrome.tabs.first()?.index - 1,
            )));
        }
        if chrome.next.is_some_and(|r| r.contains(point)) {
            return Some(TabAction::Run(Action::SelectTab(
                chrome.tabs.last()?.index + 1,
            )));
        }
        None
    }

    pub fn help(&self) -> Rect {
        let space = self.bar.y.saturating_sub(self.header.bottom());
        let height = space.min(if self.help_columns() == 2 {
            8
        } else {
            HELP.len() as u16 + 3
        });
        let width = self.art.width.saturating_sub(4).min(52);
        Rect::new(
            (self.art.width - width) / 2,
            self.header.bottom() + (space - height) / 2,
            width,
            height,
        )
    }

    pub fn help_close(&self) -> Rect {
        let r = self.help();
        Rect::new(r.right().saturating_sub(3), r.y, 1, 1)
    }

    fn help_columns(&self) -> usize {
        if self.art.width >= 56 && self.bar.y >= 9 {
            2
        } else {
            1
        }
    }

    pub fn help_rows(&self) -> usize {
        let height = self.help().height;
        let columns = self.help_columns();
        let reserved = if columns == 2 && height >= 8 { 2 } else { 3 };
        height.saturating_sub(reserved).max(1) as usize * columns
    }

    pub fn center(&self, help: bool) -> Rect {
        if help { self.help() } else { self.field }
    }

    fn help_labels(&self, labels: &mut Vec<Label>, scroll: usize, accent: Color) {
        let r = self.help();
        let rows = self.help_rows();
        let offset = scroll.min(HELP.len().saturating_sub(rows));
        labels.push(Label {
            rect: Rect::new(r.x + 2, r.y, 18, 1),
            line: Line::from("Atajos de teclado".fg(accent).bold()),
        });
        labels.push(Label {
            rect: self.help_close(),
            line: Line::from("×".fg(accent)),
        });
        for (i, (key, description)) in HELP.iter().skip(offset).take(rows).enumerate() {
            let columns = self.help_columns();
            let w = (r.width - 4) / columns as u16;
            let column_height = rows / columns;
            let line = if w >= 47 {
                Line::from(vec![format!("{key:24}").fg(accent), description.fg(WHITE)])
            } else {
                Line::from(HELP_COMPACT[offset + i].fg(WHITE))
            };
            labels.push(Label {
                rect: Rect::new(
                    r.x + 2 + (i / column_height) as u16 * w,
                    r.y + 1 + (i % column_height) as u16,
                    w,
                    1,
                ),
                line,
            });
        }
        if rows < HELP.len() && r.height >= 3 {
            let hint = format!(
                "↑↓  {}–{} / {}",
                offset + 1,
                (offset + rows).min(HELP.len()),
                HELP.len()
            );
            labels.push(Label {
                rect: Rect::new(r.x + 2, r.bottom() - 1, hint.width() as u16, 1),
                line: Line::from(hint.fg(DIM)),
            });
        }
    }
}

// Each outline has a bright dotted core, smaller neighbouring dots and a
// faint outer fringe. Distances are measured in dot spacings, like the art.
pub const BRIGHT: usize = 0;
pub const SOFT: usize = 1;
pub const FAINT: usize = 2;

pub fn inks(scene: &Scene) -> [[u8; 3]; 3] {
    let Color::Rgb(r, g, b) = scene.ground else {
        unreachable!()
    };
    let mix = |amount: f32| {
        std::array::from_fn(|i| {
            let base = [r, g, b][i] as f32;
            (base + (scene.accent[i] as f32 - base) * amount).round() as u8
        })
    };
    [scene.accent, mix(0.60), mix(0.27)]
}

// Positions and sizes are in terminal cells. Both text and Sixel sample
// this geometry, at their respective dot spacings.
pub struct Pattern<'a> {
    pub layout: &'a Layout,
    pub focused: bool,
    pub chrome: &'a Chrome,

    pub dx: f32,
    pub dy: f32,
}

impl Pattern<'_> {
    fn outline(&self, r: Rect, x: f32, y: f32, lit: bool) -> Option<(usize, usize)> {
        let distance = self.distance(r, x, y, 1.45).abs();
        let ink = if lit { BRIGHT } else { SOFT };
        self.outline_dot(distance, x, y, lit, ink)
    }

    pub fn distance(&self, r: Rect, x: f32, y: f32, rounding: f32) -> f32 {
        let cx = (x - r.x as f32 - r.width as f32 / 2.).abs() / self.dx;
        let cy = (y - r.y as f32 - r.height as f32 / 2.).abs() / self.dy;
        let half_w = (r.width as f32 / 2. - 0.5) / self.dx;
        let half_h = (r.height as f32 / 2. - 0.5) / self.dy;
        let radius = half_h.min(rounding / self.dx);
        let u = cx - half_w + radius;
        let v = cy - half_h + radius;
        u.max(0.).hypot(v.max(0.)) + u.max(v).min(0.) - radius
    }

    fn outline_dot(
        &self,
        distance: f32,
        x: f32,
        y: f32,
        lit: bool,
        ink: usize,
    ) -> Option<(usize, usize)> {
        if distance < 0.52 {
            Some((2, ink))
        } else if distance < 1.25 {
            Some((1, if lit { SOFT } else { FAINT }))
        } else if distance < 1.85
            && ((x / self.dx) as usize + (y / self.dy) as usize).is_multiple_of(2)
        {
            Some((1, FAINT))
        } else {
            None
        }
    }

    pub fn dot(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let l = self.layout;
        if y < l.header.bottom() as f32 {
            if ((y - 0.81) / self.dy).abs() <= 0.54 {
                let active = self.chrome.tabs.iter().any(|tab| {
                    tab.index == self.chrome.active
                        && x >= tab.rect.x as f32
                        && x < tab.rect.right() as f32
                });
                return Some((1, if active { BRIGHT } else { FAINT }));
            }
            return None;
        }
        if y < l.bar.y as f32 {
            if self.chrome.help.is_some() {
                return self.outline(l.help(), x, y, true);
            }
            let f = l.field;
            // The magnifier is drawn on the same lattice as the border.
            // Snap the lens centre to the lattice for a symmetric ring.
            let u = (x / self.dx).floor() - ((f.x as f32 + 2.15) / self.dx).floor();
            let v = (y / self.dy).floor() - ((f.y as f32 + 1.4) / self.dy).floor();
            let radius = (0.72 / self.dx).round().max(1.);
            let ink = if self.focused { BRIGHT } else { SOFT };
            if self.dx >= 0.75 {
                if u == 0. && v == 0. {
                    return Some((3, ink));
                }
            } else {
                let distance = (u.hypot(v) - radius).abs();
                if u == v && u >= radius * 0.7 && u <= radius + 1. {
                    return Some((3, ink));
                }
                if distance < 0.72 {
                    return Some((if distance < 0.3 { 3 } else { 2 }, ink));
                }
            }
            let distance = self.distance(f, x, y, 2.1).abs();
            let ink = if self.focused { SOFT } else { FAINT };
            return self.outline_dot(distance, x, y, false, ink);
        }
        // A short dotted underline gives the compact actions a visual rhythm.
        if ((y - l.bar.y as f32 - 0.81) / self.dy).abs() <= 0.54 {
            let action = l
                .buttons
                .iter()
                .position(|(r, _)| x >= r.x as f32 && x < r.right() as f32);
            return Some((
                1,
                if action.is_some_and(|i| i <= 1) {
                    SOFT
                } else {
                    FAINT
                },
            ));
        }
        None
    }
}

pub fn draw(f: &mut Frame, app: &App, tick: usize, graphics: bool) {
    let area = f.area();
    if area.width < 30 || area.height < 7 {
        f.render_widget(Paragraph::new("Amplía la terminal · Esc"), area);
        return;
    }
    let l = Layout::new(area);
    let colors = inks(&app.scene);
    let chrome = l.chrome(app.tabs.len(), app.active, app.help);
    let labels = l.labels(&chrome, app.notice.map(|n| n.0), rgb(colors[BRIGHT]));
    let ground = app.scene.ground;
    let reading = app.tab().page() && app.help.is_none();
    if !graphics {
        app.scene.draw(f.buffer_mut(), l.art, tick);
        crate::credit::Credit::new(area, app.index, None).text(f, &app.scene, app.credit_hover());
        let pattern = Pattern {
            layout: &l,
            focused: app.focused,
            chrome: &chrome,

            dx: 1.,
            dy: 1.,
        };
        let center = (!reading).then_some(l.center(app.help.is_some()));
        for rect in [l.header, l.bar].into_iter().chain(center) {
            for y in rect.y..rect.bottom() {
                for x in rect.x..rect.right() {
                    let dot_x = x as f32 + 0.5;
                    let dot_y = y as f32 + 0.5;
                    let outside_search = rect == l.field
                        && app.help.is_none()
                        && pattern.distance(rect, dot_x, dot_y, 2.1) > 0.;
                    let cell = &mut f.buffer_mut()[(x, y)];
                    if let Some((level, ink)) = pattern.dot(dot_x, dot_y) {
                        cell.set_char(DOTS[level]).set_fg(rgb(colors[ink]));
                    } else if !outside_search {
                        cell.set_char(' ');
                    }
                    if !outside_search {
                        cell.set_bg(ground);
                    }
                }
            }
        }
    }
    if l.bar.bottom() < area.height {
        f.render_widget(
            ratatui::widgets::Block::default().bg(ground),
            Rect::new(0, l.bar.bottom(), area.width, 1),
        );
    }
    for label in labels {
        if reading && l.field.contains(label.rect.as_position()) {
            continue;
        }
        if graphics
            && (l.header.contains(label.rect.as_position())
                || l.bar.contains(label.rect.as_position()))
        {
            continue;
        }
        f.render_widget(ratatui::widgets::Clear, label.rect);
        f.render_widget(Paragraph::new(label.line).bg(ground), label.rect);
    }
    if app.help.is_some() {
        return;
    }
    if reading {
        crate::reader::Reader::new(&l).draw(f, app, graphics);
        return;
    }
    let (text, caret) = app.editor().view(l.input.width);
    let content = if text.is_empty() {
        "Escribe una dirección web…".fg(DIM)
    } else {
        text.fg(WHITE)
    };
    f.render_widget(ratatui::widgets::Clear, l.input);
    f.render_widget(Paragraph::new(content).bg(ground), l.input);
    if app.focused {
        f.set_cursor_position((l.input.x + caret, l.input.y));
    }
}
