mod art;
mod config;
mod credit;
mod editor;
mod pixel_text;
mod probe;
mod shortcuts;
mod sixel;
mod ui;

use art::{SCENES, Scene};
use crossterm::{cursor::SetCursorStyle, event::*, execute, terminal};
use editor::Editor;
use rand::{Rng, rngs::OsRng};
use ratatui::layout::{Position, Rect};
use shortcuts::Action;
use signal_hook::consts::{SIGINT, SIGTERM};
use std::{
    env,
    io::{self, IsTerminal, Write},
    os::unix::process::CommandExt,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

struct App {
    index: usize,
    scene: Scene,
    started: Instant,
    tabs: Vec<Editor>,
    active: usize,
    help: Option<usize>,
    pointer: Option<Position>,
    link: Rect,
    focused: bool,
    notice: Option<(u8, Instant)>,
}
impl App {
    fn new(index: usize) -> io::Result<Self> {
        Ok(Self {
            index,
            scene: Scene::load(index)?,
            started: Instant::now(),
            tabs: vec![Editor::default()],
            active: 0,
            help: None,
            pointer: None,
            link: Rect::default(),
            focused: true,
            notice: None,
        })
    }
    fn hover(&self) -> bool {
        self.help.is_none() && self.pointer.is_some_and(|p| self.link.contains(p))
    }
    fn editor(&self) -> &Editor {
        &self.tabs[self.active]
    }

    fn editor_mut(&mut self) -> &mut Editor {
        &mut self.tabs[self.active]
    }

    fn close_tab(&mut self, index: usize) -> bool {
        if self.tabs.len() == 1 {
            return false;
        }
        self.tabs.remove(index);
        if index < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        self.focused = true;
        true
    }

    fn action(&mut self, action: Action) -> io::Result<bool> {
        match action {
            Action::Quit => return Ok(false),
            Action::Help => {
                self.help = self.help.is_none().then_some(0);
                return Ok(true);
            }
            Action::NewTab => {
                self.tabs.push(Editor::default());
                self.active = self.tabs.len() - 1;
            }
            Action::CloseTab => return Ok(self.close_tab(self.active)),
            Action::SelectTab(index) => {
                if index >= self.tabs.len() {
                    return Ok(true);
                }
                self.active = index;
            }
            Action::PreviousTab => {
                self.active = (self.active + self.tabs.len() - 1) % self.tabs.len()
            }
            Action::NextTab => self.active = (self.active + 1) % self.tabs.len(),
            Action::Background => {
                let index = (self.index + 1) % SCENES.len();
                self.scene = Scene::load(index)?;
                self.index = index;
                self.started = Instant::now();
                self.notice = None;
            }
            Action::SearchEngine | Action::Settings => {
                let key = if action == Action::SearchEngine { 3 } else { 4 };
                self.notice = Some((key, Instant::now() + Duration::from_millis(1600)));
            }
            Action::FocusSearch => {}
        }
        self.focused = true;
        Ok(true)
    }

    fn help_event(&mut self, event: Event, area: Rect) {
        let layout = ui::Layout::new(area);
        let max_scroll = shortcuts::HELP.len().saturating_sub(layout.help_rows());
        let scroll = self.help.as_mut().unwrap();
        *scroll = (*scroll).min(max_scroll);
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                KeyCode::Esc | KeyCode::F(1) => self.help = None,
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = (*scroll + 1).min(max_scroll),
                KeyCode::PageUp => *scroll = scroll.saturating_sub(layout.help_rows()),
                KeyCode::PageDown => *scroll = (*scroll + layout.help_rows()).min(max_scroll),
                _ => {}
            },
            Event::Mouse(mouse) => {
                let point = Position::new(mouse.column, mouse.row);
                match mouse.kind {
                    MouseEventKind::Down(MouseButton::Left)
                        if layout.help_close().contains(point)
                            || layout.buttons[0].0.contains(point) =>
                    {
                        self.help = None;
                    }
                    MouseEventKind::ScrollUp => *scroll = scroll.saturating_sub(1),
                    MouseEventKind::ScrollDown => *scroll = (*scroll + 1).min(max_scroll),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn handle(&mut self, event: Event, area: Rect) -> io::Result<bool> {
        match event {
            Event::Mouse(m) => {
                self.pointer = Some(Position::new(m.column, m.row));
                // The credit only previews a link. Even a click leaves focus intact.
                if self.hover() {
                    return Ok(true);
                }
            }
            Event::FocusLost | Event::Resize(..) => self.pointer = None,
            _ => {}
        }
        if self.help.is_some() {
            if let Event::Key(key) = event
                && key.kind != KeyEventKind::Release
                && key.code != KeyCode::Esc
                && let Some(action @ (Action::Quit | Action::CloseTab)) = Action::from_key(key)
            {
                return self.action(action);
            }
            self.help_event(event, area);
            return Ok(true);
        }
        match event {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                if let Some(action) = Action::from_key(k) {
                    return self.action(action);
                }
                match k.code {
                    _ if !self.focused => {}
                    KeyCode::Home => self.editor_mut().home(),
                    KeyCode::End => self.editor_mut().end(),
                    KeyCode::Left => self.editor_mut().left(),
                    KeyCode::Right => self.editor_mut().right(),
                    KeyCode::Backspace => self.editor_mut().backspace(),
                    KeyCode::Delete => self.editor_mut().delete(),
                    KeyCode::Char('a') if ctrl => self.editor_mut().home(),
                    KeyCode::Char('e') if ctrl => self.editor_mut().end(),
                    KeyCode::Char('u') if ctrl => self.editor_mut().clear_left(),
                    KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => {
                        self.editor_mut().insert(&c.to_string())
                    }
                    _ => {}
                }
            }
            Event::Paste(s) if self.focused => self.editor_mut().insert(&s),
            Event::Mouse(m)
                if m.kind == MouseEventKind::Down(MouseButton::Left)
                    && area.width >= 30
                    && area.height >= 7 =>
            {
                let l = ui::Layout::new(area);
                let point = Position::new(m.column, m.row.min(l.bar.bottom() - 1));
                if let Some(action) = l.tab_action(point, self.tabs.len(), self.active) {
                    return match action {
                        ui::TabAction::Close(index) => Ok(self.close_tab(index)),
                        ui::TabAction::Run(action) => self.action(action),
                    };
                }
                self.focused = l.field.contains(point);
                if self.focused {
                    self.editor_mut()
                        .click(l.input.width, m.column.saturating_sub(l.input.x));
                } else if let Some(i) = l.buttons.iter().position(|(r, _)| r.contains(point)) {
                    return self.action(ui::FOOTER[i]);
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

struct Restore {
    keyboard: bool,
}
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = write!(
            io::stdout(),
            "\x1b[?2026l\x1b]22;\x1b\\\x1b[?1003l\x1b[?1004l\x1b[?1006l"
        );
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            SetCursorStyle::DefaultUserShape
        );
        if self.keyboard {
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
        ratatui::restore();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Auto,
    Text,
    Sixel,
}

fn run(mode: Mode, density: usize) -> io::Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other(
            "Sparse necesita una terminal interactiva o un escritorio con un emulador compatible.",
        ));
    }
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM] {
        signal_hook::flag::register(signal, stop.clone())?;
    }
    let settings = config::path();
    let saved = settings.as_deref().and_then(|p| {
        config::load(p).unwrap_or_else(|e| {
            eprintln!("Sparse no pudo leer {} ({e})", p.display());
            None
        })
    });
    let mut app = App::new(saved.unwrap_or_else(|| OsRng.gen_range(0..SCENES.len())))?;
    let remember = |index| {
        if let Some(path) = &settings
            && let Err(e) = config::save(path, index)
        {
            eprintln!("Sparse no pudo guardar {} ({e})", path.display());
        }
    };
    if saved.is_none() {
        remember(app.index);
    }
    let mut hand = false;
    // The scene uses the original foreground palette and ground color.
    crossterm::style::force_color_output(true);
    let mut term = ratatui::try_init()?;
    let mut restore = Restore { keyboard: false };
    let enabled = match mode {
        Mode::Text => false,
        Mode::Sixel => true,
        Mode::Auto => {
            let (supported, early) = probe::detect().unwrap_or_default();
            if early.contains(&3) || early == b"\x1b" {
                return Ok(());
            }
            if let Ok(text) = std::str::from_utf8(&early) {
                app.editor_mut().insert(text);
            }
            supported
        }
    };
    // Terminals supporting the Kitty protocol distinguish Ctrl+digits from digits.
    // Other terminals ignore this sequence and still accept the legacy bindings.
    execute!(
        io::stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )?;
    restore.keyboard = true;
    let mut renderer = sixel::Renderer::default();
    let mut previous = None;
    let mut previous_help = false;
    // Track motion for the GitHub hit area without registering a real URL.
    write!(io::stdout(), "\x1b[?1003h\x1b[?1004h\x1b[?1006h")?;
    execute!(
        io::stdout(),
        EnableBracketedPaste,
        SetCursorStyle::SteadyBar
    )?;
    while !stop.load(Ordering::Relaxed) {
        if app.notice.is_some_and(|(_, until)| Instant::now() >= until) {
            app.notice = None;
        }
        let tick = app.started.elapsed().as_millis() as usize / 100;
        let grid = if enabled {
            terminal::window_size()
                .ok()
                .and_then(sixel::Grid::from_size)
        } else {
            None
        };
        if grid != previous || (grid.is_some() && previous_help != app.help.is_some()) {
            term.clear()?;
            renderer = sixel::Renderer::default();
            previous = grid;
        }
        previous_help = app.help.is_some();
        let (w, h) = terminal::size()?;
        app.link = if w >= 30 && h >= 7 {
            credit::Credit::new(Rect::new(0, 0, w, h), app.index, grid).hit
        } else {
            Rect::default()
        };
        if hand != app.hover() {
            hand = app.hover();
            write!(
                io::stdout(),
                "\x1b]22;{}\x1b\\",
                if hand { "pointer" } else { "" }
            )?;
            io::stdout().flush()?;
        }
        term.draw(|f| ui::draw(f, &app, tick, grid.is_some()))?;
        if let Some(grid) = grid {
            let bytes = renderer.draw(
                grid,
                &app.scene,
                app.index,
                tick,
                density,
                sixel::Controls {
                    focused: app.focused,
                    hover: app.hover(),
                    notice: app.notice.map(|n| n.0),
                    tabs: app.tabs.len(),
                    active: app.active,
                    help: app.help,
                },
            );
            if !bytes.is_empty() {
                let mut out = io::stdout().lock();
                // Save the native caret while placing images at cell coordinates.
                out.write_all(b"\x1b[?2026h\x1b7")?;
                out.write_all(&bytes)?;
                out.write_all(b"\x1b8\x1b[?2026l")?;
                out.flush()?;
            }
        }
        let wait = Duration::from_millis(100 - (app.started.elapsed().as_millis() % 100) as u64);
        // Drain bursts of typing before spending time on another image.
        if poll(wait)? {
            for _ in 0..128 {
                let (w, h) = terminal::size()?;
                let event = read()?;
                if matches!(event, Event::Resize(..)) {
                    term.clear()?;
                    renderer = sixel::Renderer::default();
                }
                let before = app.index;
                if !app.handle(event, Rect::new(0, 0, w, h))? {
                    return Ok(());
                }
                if app.index != before {
                    remember(app.index);
                }
                if !poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let mut here = false;
    let mut mode = Mode::Auto;
    let mut density = 2;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--here" => here = true,
            "--text" => mode = Mode::Text,
            "--sixel" => mode = Mode::Sixel,
            "--density" => {
                density = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|n| (1..=3).contains(n))
                    .ok_or_else(|| io::Error::other("Usa --density 1, 2 o 3"))?
            }
            "--credits" => {
                println!(
                    "Arte de https://github.com/bas3line/ascii\n{}",
                    include_str!("../assets/LICENSE")
                );
                println!("{}", include_str!("../assets/fonts/LICENSE"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!(
                    "sparse [--here] [--text | --sixel] [--density 1|2|3]
Abre Sparse a pantalla completa. --here usa la terminal actual.
Detecta Sixel automáticamente. --text conserva el fondo de texto.
--density ajusta la trama gráfica (1 original, 2 normal, 3 fina).
Ctrl+N abre una pestaña. Ctrl+Q la cierra. F1 muestra los atajos."
                );
                return Ok(());
            }
            _ => {
                return Err(io::Error::other(
                    "Opción desconocida. Consulta sparse --help.",
                ));
            }
        }
    }
    if here {
        return run(mode, density);
    }
    let wayland = env::var_os("WAYLAND_DISPLAY").is_some();
    if wayland || env::var_os("DISPLAY").is_some() {
        let exe = env::current_exe()?;
        let foot = if mode == Mode::Text {
            vec![
                "-F",
                "-a",
                "sparse",
                "-T",
                "Sparse",
                "-o",
                "pad=0x0",
                "-f",
                "monospace:size=12",
                "-o",
                "line-height=10.5",
                "-o",
                "vertical-letter-offset=2px",
            ]
        } else {
            vec![
                "-F",
                "-a",
                "sparse",
                "-T",
                "Sparse",
                "-o",
                "pad=0x0",
                "-f",
                "monospace:size=17",
            ]
        };
        let terminals: &[(&str, &[&str])] = &[
            ("foot", &foot),
            ("kitty", &["--start-as", "fullscreen", "--title", "Sparse"]),
            (
                "alacritty",
                &[
                    "-o",
                    "window.startup_mode=\"Fullscreen\"",
                    "-T",
                    "Sparse",
                    "-e",
                ],
            ),
            ("xterm", &["-fullscreen", "-T", "Sparse", "-e"]),
        ];
        for &(program, args) in terminals {
            if program == "foot" && !wayland {
                continue;
            }
            let err = Command::new(program)
                .args(args)
                .arg(&exe)
                .arg("--here")
                .args(env::args_os().skip(1))
                .exec();
            if err.kind() != io::ErrorKind::NotFound {
                return Err(err);
            }
        }
    }
    run(mode, density)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn click(x: u16, y: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    }
    fn key(code: KeyCode) -> Event {
        Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }
    #[test]
    fn click_edit_cycle_and_exit() {
        let area = Rect::new(0, 0, 120, 40);
        let l = ui::Layout::new(area);
        let mut app = App::new(SCENES.len() - 1).unwrap();
        for event in [
            Event::Paste("café".into()),
            click(0, 0),
            key(KeyCode::Char('x')),
            click(l.input.x + 2, l.input.y),
            key(KeyCode::Char('ñ')),
            key(KeyCode::Enter),
            click(l.buttons[1].0.x + 1, l.bar.y),
        ] {
            assert!(app.handle(event, area).unwrap());
        }
        assert_eq!(app.index, 0);
        app.handle(key(KeyCode::F(2)), area).unwrap();
        assert_eq!(app.index, 1);
        app.handle(click(l.buttons[2].0.x, l.bar.y), area).unwrap();
        assert_eq!(app.notice.unwrap().0, 3);
        app.handle(key(KeyCode::F(4)), area).unwrap();
        assert_eq!(app.notice.unwrap().0, 4);
        assert_eq!(app.index, 1);
        assert_eq!(app.editor().view(40).0, "cañfé");
        assert!(!app.handle(key(KeyCode::Esc), area).unwrap());
    }

    #[test]
    fn github_click_preserves_focus_text_and_scene() {
        let area = Rect::new(0, 0, 120, 40);
        let mut app = App::new(2).unwrap();
        app.link = credit::Credit::new(area, app.index, None).hit;
        app.editor_mut().insert("café");
        app.handle(click(app.link.x, app.link.y), area).unwrap();
        assert!(app.hover() && app.focused);
        assert_eq!(app.index, 2);
        assert_eq!(app.editor().view(40).0, "café");
        app.handle(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                column: 0,
                row: 0,
                modifiers: KeyModifiers::NONE,
            }),
            area,
        )
        .unwrap();
        assert!(!app.hover());
    }

    #[test]
    fn tab_switches_restore_each_editor_and_closing_the_last_exits() {
        let area = Rect::new(0, 0, 120, 40);
        let layout = ui::Layout::new(area);
        let mut app = App::new(2).unwrap();
        let control = |c| Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
        assert_eq!(app.tabs.len(), 1);
        app.handle(Event::Paste("primera".into()), area).unwrap();
        app.handle(control('n'), area).unwrap();
        assert_eq!(app.active, 1);
        assert!(app.editor().view(30).0.is_empty());
        app.handle(Event::Paste("segunda".into()), area).unwrap();
        app.handle(control('1'), area).unwrap();
        assert_eq!(app.editor().view(30).0, "primera");
        let chrome = layout.chrome(app.tabs.len(), app.active, None);
        let close = chrome.tabs[0].close;
        assert!(app.handle(click(close.x, close.y), area).unwrap());
        assert_eq!(app.editor().view(30).0, "segunda");
        assert!(!app.handle(control('q'), area).unwrap());
        assert!(!app.handle(click(close.x, close.y), area).unwrap());
    }

    #[test]
    fn help_panel_consumes_editor_input_and_dismisses_with_escape_or_click() {
        let area = Rect::new(0, 0, 80, 24);
        let layout = ui::Layout::new(area);
        let mut app = App::new(2).unwrap();
        app.handle(click(layout.buttons[0].0.x, layout.bar.y), area)
            .unwrap();
        assert_eq!(app.help, Some(0));
        app.handle(Event::Paste("blocked".into()), area).unwrap();
        assert!(app.editor().view(30).0.is_empty());
        assert!(app.handle(key(KeyCode::Esc), area).unwrap());
        assert_eq!(app.help, None);
        app.handle(key(KeyCode::F(1)), area).unwrap();
        let close = layout.help_close();
        app.handle(click(close.x, close.y), area).unwrap();
        assert_eq!(app.help, None);
    }

    #[test]
    fn footer_and_input_survive_resizes() {
        use ratatui::{Terminal, backend::TestBackend};
        let app = App::new(2).unwrap();
        for (w, h) in [(30, 7), (53, 12), (68, 20), (80, 24), (92, 30), (160, 50)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| ui::draw(f, &app, 0, false)).unwrap();
            let buf = term.backend().buffer();
            let row = |y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>();
            let footer = row(ui::Layout::new(Rect::new(0, 0, w, h)).bar.y);
            assert!(!footer.contains("bas3line"));
            let credit = crate::credit::Credit::new(Rect::new(0, 0, w, h), app.index, None);
            assert!(row(credit.hit.y).contains("bas3line/ascii"));
            for s in ["F1", "F2", "F3", "F4"] {
                assert!(footer.contains(s), "{footer}");
            }
            assert!(row(h / 2).contains("Escribe"));
        }
    }
}
