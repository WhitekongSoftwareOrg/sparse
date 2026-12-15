mod art;
mod browser;
mod config;
mod credit;
mod editor;
mod pixel_text;
mod probe;
mod reader;
mod shortcuts;
mod sixel;
mod tab;
mod ui;
mod web;
mod web_frame;

use art::{SCENES, Scene};
use browser::{Browser, Request, Update, Viewport};
use crossterm::{cursor::SetCursorStyle, event::*, execute, terminal};
use editor::Editor;
use rand::{Rng, rngs::OsRng};
use ratatui::{
    layout::{Position, Rect},
    style::Color,
};
use reader::Reader;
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
use tab::Tab;

struct App {
    index: usize,
    scene: Scene,
    started: Instant,
    tabs: Vec<Tab>,
    active: usize,
    help: Option<usize>,
    pointer: Option<Position>,
    link: Rect,
    focused: bool,
    notice: Option<(u8, Instant)>,
    browser: Option<Browser>,
    reader_only: bool,
    shown: Option<(u64, Viewport)>,
    last_move: Instant,
}
impl App {
    fn new(index: usize) -> io::Result<Self> {
        Ok(Self {
            index,
            scene: Scene::load(index)?,
            started: Instant::now(),
            tabs: vec![Tab::default()],
            active: 0,
            help: None,
            pointer: None,
            link: Rect::default(),
            focused: true,
            notice: None,
            browser: None,
            reader_only: false,
            shown: None,
            last_move: Instant::now(),
        })
    }
    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    fn editor(&self) -> &Editor {
        &self.tab().address
    }
    fn editor_mut(&mut self) -> &mut Editor {
        &mut self.tab_mut().address
    }

    fn credit_hover(&self) -> bool {
        self.help.is_none() && self.pointer.is_some_and(|p| self.link.contains(p))
    }

    fn pointer_is_link(&self, area: Rect) -> bool {
        if self.credit_hover() {
            return true;
        }
        self.help.is_none()
            && self.tab().page()
            && self.pointer.is_some_and(|p| {
                Reader::new(&ui::Layout::new(area))
                    .link_at(self, p)
                    .is_some()
            })
    }

    fn prepare(&mut self, area: Rect, grid: Option<sixel::Grid>) {
        if let Some(browser) = &self.browser {
            for update in browser.updates() {
                match update {
                    Update::Page(id, page) => {
                        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                            tab.update_live(page);
                        }
                    }
                    Update::Error(id, error) => {
                        if let Some(live) = self
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.id == id)
                            .and_then(|tab| tab.live.as_mut())
                        {
                            live.error = Some(error);
                            live.loading = false;
                        }
                    }
                    Update::Stopped(error) => {
                        for live in self.tabs.iter_mut().filter_map(|tab| tab.live.as_mut()) {
                            live.error = Some(format!("No se pudo usar Chromium. {error}"));
                            live.loading = false;
                            live.frame = None;
                        }
                        self.browser = None;
                        self.shown = None;
                    }
                }
            }
        }
        let visible = if self.help.is_none()
            && self.tab().live.is_some()
            && area.width >= 30
            && area.height >= 7
        {
            Viewport::from_body(Reader::new(&ui::Layout::new(area)).body, grid)
                .map(|view| (self.tab().id, view))
        } else {
            None
        };
        if visible != self.shown {
            self.shown = visible;
            self.send_browser(Request::Show(visible));
        }
        for tab in &mut self.tabs {
            tab.poll();
        }
        if area.width >= 30
            && area.height >= 7
            && let Some(view) = self.tab_mut().view_mut()
        {
            let body = Reader::new(&ui::Layout::new(area)).body;
            view.reflow(body.width as usize, body.height as usize);
        }
    }

    fn send_browser(&self, request: Request) {
        if let Some(browser) = &self.browser {
            browser.send(request);
        }
    }

    fn visit(&mut self, url: url::Url) {
        if self.reader_only {
            if self.tab_mut().navigate(url).is_ok() {
                self.focused = false;
            } else {
                self.tab_mut().error = Some("No se pudo iniciar la carga de la página.");
            }
            return;
        }
        if self.browser.is_none() {
            let Some(binary) = browser::executable() else {
                self.tab_mut().error = Some(
                    "Instala Chromium con sparse --install-browser o abre Sparse con --reader.",
                );
                return;
            };
            match Browser::start(binary) {
                Ok(browser) => self.browser = Some(browser),
                Err(_) => {
                    self.tab_mut().error = Some("No se pudo iniciar el motor Chromium.");
                    return;
                }
            }
        }
        self.tab_mut().open_live(url.as_str());
        self.focused = false;
        self.send_browser(Request::Open(self.tab().id, url.to_string()));
    }

    fn submit(&mut self) {
        if self.editor().text().trim().is_empty() {
            return;
        }
        match web::address(self.editor().text()) {
            Ok(url) => self.visit(url),
            Err(error) => self.tab_mut().error = Some(error),
        }
    }

    fn follow(&mut self, id: usize) {
        if let Some(url) = self
            .tab()
            .view()
            .and_then(|view| view.document.links.get(id))
            .cloned()
        {
            self.visit(url);
        }
    }

    fn read_key(&mut self, key: KeyCode, height: usize) {
        let Some(view) = self.tab_mut().view_mut() else {
            return;
        };
        let height = height.max(1);
        match key {
            KeyCode::Up => view.scroll(-1, height),
            KeyCode::Down => view.scroll(1, height),
            KeyCode::PageUp => view.scroll(-(height as isize), height),
            KeyCode::PageDown | KeyCode::Char(' ') => view.scroll(height as isize, height),
            KeyCode::Home => view.top = 0,
            KeyCode::End => view.top = view.rows.len().saturating_sub(height),
            KeyCode::Tab => view.select(false, height),
            KeyCode::BackTab => view.select(true, height),
            KeyCode::Enter => {
                if let Some(id) = view.selected {
                    self.follow(id);
                }
            }
            _ => {}
        }
    }
    fn close_tab(&mut self, index: usize) -> bool {
        if self.tabs.len() == 1 {
            return false;
        }
        let tab = self.tabs.remove(index);
        self.send_browser(Request::Close(tab.id));
        if tab.live.is_some() && self.tabs.iter().all(|tab| tab.live.is_none()) {
            self.browser = None;
            self.shown = None;
        }
        if index < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        self.focused = !self.tab().page();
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
                self.tabs.push(Tab::default());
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
            Action::HistoryBack | Action::HistoryForward => {
                let step = if action == Action::HistoryBack { -1 } else { 1 };
                if self.tab().can_step(step) {
                    if self.tab().live.is_some() {
                        self.send_browser(Request::History(self.tab().id, step));
                    } else {
                        self.tab_mut().step(step);
                    }
                    self.focused = !self.tab().page();
                }
                return Ok(true);
            }
            Action::FocusSearch => {
                self.focused = true;
                return Ok(true);
            }
        }
        self.focused = !self.tab().page();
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
                if self.credit_hover() {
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
                if let Some(action) = Action::from_key(k)
                    && !(k.code == KeyCode::Esc && self.tab().live.is_some() && !self.focused)
                {
                    return self.action(action);
                }
                if self.tab().live.is_some()
                    && (!self.focused || matches!(k.code, KeyCode::Tab | KeyCode::BackTab))
                {
                    self.focused = false;
                    self.send_browser(Request::Key(self.tab().id, k));
                    return Ok(true);
                }
                if self.tab().page()
                    && area.width >= 30
                    && area.height >= 7
                    && (!self.focused || matches!(k.code, KeyCode::Tab | KeyCode::BackTab))
                {
                    if !self.tab().loading() {
                        self.focused = false;
                        self.read_key(
                            k.code,
                            Reader::new(&ui::Layout::new(area)).body.height as usize,
                        );
                    }
                    return Ok(true);
                }
                match k.code {
                    _ if !self.focused => {}
                    KeyCode::Enter => self.submit(),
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
            Event::Paste(s) if !self.focused && self.tab().live.is_some() => {
                self.send_browser(Request::Paste(self.tab().id, s));
            }
            Event::Mouse(mouse)
                if area.width >= 30
                    && area.height >= 7
                    && self.tab().live.is_some()
                    && Reader::new(&ui::Layout::new(area))
                        .body
                        .contains(Position::new(mouse.column, mouse.row)) =>
            {
                if matches!(mouse.kind, MouseEventKind::Down(_)) {
                    self.focused = false;
                }
                let moving = matches!(mouse.kind, MouseEventKind::Moved | MouseEventKind::Drag(_));
                if (!moving || self.last_move.elapsed() >= Duration::from_millis(45))
                    && let Some((id, viewport)) = self.shown
                    && id == self.tab().id
                {
                    let body = Reader::new(&ui::Layout::new(area)).body;
                    let (x, y) = viewport.point(body, mouse.column, mouse.row);
                    self.send_browser(Request::Mouse(id, mouse, x, y));
                    if moving {
                        self.last_move = Instant::now();
                    }
                }
            }
            Event::Paste(s) if self.focused => self.editor_mut().insert(&s),
            Event::Mouse(m)
                if matches!(
                    m.kind,
                    MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
                ) && area.width >= 30
                    && area.height >= 7
                    && self.tab().page()
                    && !self.tab().loading() =>
            {
                let reader = Reader::new(&ui::Layout::new(area));
                if reader.body.contains(Position::new(m.column, m.row))
                    && let Some(view) = self.tab_mut().view_mut()
                {
                    view.scroll(
                        if m.kind == MouseEventKind::ScrollUp {
                            -3
                        } else {
                            3
                        },
                        reader.body.height.max(1) as usize,
                    );
                }
            }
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
                if let Some(i) = l.buttons.iter().position(|(r, _)| r.contains(point)) {
                    return self.action(ui::FOOTER[i]);
                }
                if self.tab().page() {
                    let reader = Reader::new(&l);
                    if reader.back.contains(point) {
                        return self.action(Action::HistoryBack);
                    }
                    if reader.forward.contains(point) {
                        return self.action(Action::HistoryForward);
                    }
                    if let Some(link) = reader.link_at(self, point) {
                        self.follow(link);
                    }
                    self.focused = reader.address.contains(point);
                    if self.focused {
                        self.editor_mut().click(
                            reader.address.width,
                            m.column.saturating_sub(reader.address.x),
                        );
                    }
                } else {
                    self.focused = l.field.contains(point);
                    if self.focused {
                        self.editor_mut()
                            .click(l.input.width, m.column.saturating_sub(l.input.x));
                    }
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

fn run(mode: Mode, density: usize, reader_only: bool) -> io::Result<()> {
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
    app.reader_only = reader_only;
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
    let mut web_painter = web_frame::Painter::default();
    let mut painted_tab = None;
    let mut previous_overlay = (false, false);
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
        let (w, h) = terminal::size()?;
        let area = Rect::new(0, 0, w, h);
        app.prepare(area, grid);
        let overlay = (app.help.is_some(), app.tab().page() && app.help.is_none());
        if grid != previous || (grid.is_some() && previous_overlay != overlay) {
            term.clear()?;
            renderer = sixel::Renderer::default();
            web_painter = web_frame::Painter::default();
            previous = grid;
        }
        previous_overlay = overlay;
        app.link = if w >= 30 && h >= 7 {
            let rect = credit::Credit::new(area, app.index, grid).hit;
            if overlay.1 && rect.intersects(Reader::new(&ui::Layout::new(area)).panel) {
                Rect::default()
            } else {
                rect
            }
        } else {
            Rect::default()
        };
        if hand != app.pointer_is_link(area) {
            hand = !hand;
            write!(
                io::stdout(),
                "\x1b]22;{}\x1b\\",
                if hand { "pointer" } else { "" }
            )?;
            io::stdout().flush()?;
        }
        term.draw(|f| ui::draw(f, &app, tick, grid.is_some()))?;
        if let Some(grid) = grid {
            let mut bytes = renderer.draw(
                grid,
                &app.scene,
                app.index,
                tick,
                density,
                sixel::Controls {
                    focused: app.focused,
                    hover: app.credit_hover(),
                    page: overlay.1,
                    notice: app.notice.map(|n| n.0),
                    tabs: app.tabs.len(),
                    active: app.active,
                    help: app.help,
                },
            );
            if painted_tab != Some(app.tab().id) {
                web_painter = web_frame::Painter::default();
                painted_tab = Some(app.tab().id);
            }
            if overlay.1
                && let Some(frame) = app
                    .tab()
                    .live
                    .as_ref()
                    .filter(|live| live.error.is_none())
                    .and_then(|live| live.frame.as_ref())
            {
                let Color::Rgb(r, g, b) = app.scene.ground else {
                    unreachable!()
                };
                let body = Reader::new(&ui::Layout::new(area)).body;
                bytes.extend(web_painter.paint(frame, grid, body, [r, g, b], app.scene.accent));
            }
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
                    web_painter = web_frame::Painter::default();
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

fn install_browser() -> io::Result<()> {
    if let Some(path) = browser::executable() {
        println!("Sparse puede usar {}", path.display());
        return Ok(());
    }
    if !std::path::Path::new("/usr/bin/pacman").is_file() {
        return Err(io::Error::other(
            "Instala Chromium con el gestor de paquetes de tu sistema y vuelve a abrir Sparse.",
        ));
    }
    // pacman asks for confirmation and installs the system-maintained package.
    let status = Command::new("sudo")
        .args(["pacman", "-S", "--needed", "chromium"])
        .status()?;
    if status.success() && browser::executable().is_some() {
        Ok(())
    } else {
        Err(io::Error::other(
            "La instalación de Chromium quedó pendiente.",
        ))
    }
}

fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let mut here = false;
    let mut mode = Mode::Auto;
    let mut density = 2;
    let mut reader_only = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--here" => here = true,
            "--text" => mode = Mode::Text,
            "--reader" => reader_only = true,
            "--browser-path" => {
                if let Some(path) = browser::executable() {
                    println!("{}", path.display());
                    return Ok(());
                }
                return Err(io::Error::other(
                    "No se encontró Chromium ni Google Chrome.",
                ));
            }
            "--install-browser" => return install_browser(),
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
                    "sparse [--here] [--text | --sixel] [--reader] [--density 1|2|3]
Abre Sparse a pantalla completa. --here usa la terminal actual.
Detecta Sixel automáticamente. --text usa caracteres para el fondo y la página.
--reader abre HTML en modo lectura. --install-browser instala Chromium si hace falta.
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
        return run(mode, density, reader_only);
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
    run(mode, density, reader_only)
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
        assert!(app.credit_hover() && app.focused);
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
        assert!(!app.credit_hover());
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
