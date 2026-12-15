use crate::web_frame::Frame;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, BufRead, BufReader, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{fs::DirBuilderExt, net::UnixStream, process::CommandExt},
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

pub fn executable() -> Option<PathBuf> {
    if let Some(path) = env::var_os("SPARSE_BROWSER") {
        return find_program(&path);
    }
    [
        "chromium",
        "chromium-browser",
        "google-chrome-stable",
        "google-chrome",
    ]
    .iter()
    .find_map(|name| find_program(name.as_ref()))
}

fn find_program(name: &std::ffi::OsStr) -> Option<PathBuf> {
    let program = PathBuf::from(name);
    let executable = |path: &PathBuf| {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.components().count() > 1 {
        return executable(&program).then_some(program);
    }
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(&program))
        .find(executable)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub width: usize,
    pub height: usize,
}

pub enum Request {
    Open(u64, String),
    Show(Option<(u64, Viewport)>),
    Close(u64),
    History(u64, isize),
    Key(u64, KeyEvent),
    Paste(u64, String),
    Mouse(u64, MouseEvent, usize, usize),
    Stop,
}

pub enum Update {
    Page(u64, Page),
    Error(u64, String),
    Stopped(String),
}
pub struct Page {
    pub title: String,
    pub url: String,
    pub back: bool,
    pub forward: bool,
    pub frame: Option<Arc<Frame>>,
}

pub struct Browser {
    sender: mpsc::Sender<Request>,
    receiver: mpsc::Receiver<Update>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Browser {
    pub fn start(binary: PathBuf) -> io::Result<Self> {
        let profile = env::var_os("SPARSE_BROWSER_PROFILE")
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|home| home.join(".sparse/perfil-web")))
            .ok_or_else(|| io::Error::other("No se encontró la carpeta de usuario."))?;
        let (sender, commands) = mpsc::channel();
        let (updates, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("sparse-chromium".into())
            .spawn(move || {
                if let Err(error) = run(binary, profile, &commands, &updates) {
                    let _ = updates.send(Update::Stopped(error.to_string()));
                }
            })?;
        Ok(Self {
            sender,
            receiver,
            worker: Some(worker),
        })
    }
    pub fn send(&self, command: Request) {
        let _ = self.sender.send(command);
    }
    pub fn updates(&self) -> Vec<Update> {
        self.receiver.try_iter().collect()
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.send(Request::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Connection {
    child: Child,
    pipe: BufReader<UnixStream>,
    next_id: u64,
    response: Vec<u8>,
}
impl Connection {
    fn launch(binary: PathBuf, profile: PathBuf) -> io::Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&profile)?;
        let (local, remote) = UnixStream::pair()?;
        local.set_read_timeout(Some(Duration::from_secs(3)))?;
        local.set_write_timeout(Some(Duration::from_secs(2)))?;
        // Reserve an fd above Chromium's protocol descriptors (3 and 4).
        // SAFETY: F_DUPFD_CLOEXEC returns an owned descriptor on success.
        let fd = unsafe { libc::fcntl(remote.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let endpoint = unsafe { OwnedFd::from_raw_fd(fd) };
        drop(remote);
        let mut command = Command::new(binary);
        command
            .args([
                "--headless",
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--no-startup-window",
            ])
            .arg(format!("--user-data-dir={}", profile.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: the child performs only async-signal-safe descriptor operations
        // before exec. The parent keeps endpoint alive until spawn returns.
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(fd, 3) < 0 || libc::dup2(fd, 4) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        drop(endpoint);
        Ok(Self {
            child,
            pipe: BufReader::new(local),
            next_id: 0,
            response: vec![],
        })
    }

    fn call(&mut self, session: Option<&str>, method: &str, params: Value) -> io::Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let mut request = json!({"id":id,"method":method,"params":params});
        if let Some(session) = session {
            request["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&request)?;
        bytes.push(0);
        self.pipe.get_mut().write_all(&bytes)?;
        loop {
            self.response.clear();
            if self.pipe.read_until(0, &mut self.response)? == 0 || self.response.last() != Some(&0)
            {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "Chromium cerró la conexión. Comprueba que el perfil de Sparse esté libre.",
                ));
            }
            let message: Value = serde_json::from_slice(&self.response[..self.response.len() - 1])?;
            if message["id"].as_u64() != Some(id) {
                continue;
            }
            if let Some(error) = message["error"]["message"].as_str() {
                return Err(io::Error::other(error.to_owned()));
            }
            return Ok(message["result"].clone());
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // Ask Chromium to flush its profile before shutting down.
        let _ = self
            .pipe
            .get_mut()
            .write_all(b"{\"id\":0,\"method\":\"Browser.close\"}\0");
        for _ in 0..30 {
            if self.child.try_wait().is_ok_and(|status| status.is_some()) {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Target {
    id: String,
    session: String,
    viewport: Option<Viewport>,
    last_image: String,
}

impl Target {
    fn create(connection: &mut Connection) -> io::Result<Self> {
        let result = connection.call(None, "Target.createTarget", json!({"url":"about:blank"}))?;
        let id = result["targetId"]
            .as_str()
            .ok_or_else(|| io::Error::other("Chromium no creó la pestaña."))?
            .to_owned();
        let result = connection.call(
            None,
            "Target.attachToTarget",
            json!({"targetId":id,"flatten":true}),
        )?;
        let session = result["sessionId"]
            .as_str()
            .ok_or_else(|| io::Error::other("Chromium no abrió la sesión de la pestaña."))?
            .to_owned();
        Ok(Self {
            id,
            session,
            viewport: None,
            last_image: String::new(),
        })
    }
    fn call(&self, connection: &mut Connection, method: &str, params: Value) -> io::Result<Value> {
        connection.call(Some(&self.session), method, params)
    }
    fn resize(&mut self, connection: &mut Connection, viewport: Viewport) -> io::Result<()> {
        if self.viewport != Some(viewport) {
            self.call(connection,"Emulation.setDeviceMetricsOverride",json!({
                "width":viewport.width,"height":viewport.height,"deviceScaleFactor":1,"mobile":false
            }))?;
            self.viewport = Some(viewport);
        }
        Ok(())
    }
    fn snapshot(&mut self, connection: &mut Connection) -> io::Result<Page> {
        let history = self.call(connection, "Page.getNavigationHistory", json!({}))?;
        let index = history["currentIndex"].as_u64().unwrap_or_default() as usize;
        let count = history["entries"].as_array().map_or(0, Vec::len);
        let page = &history["entries"][index];
        let shot = self.call(
            connection,
            "Page.captureScreenshot",
            json!({"format":"png","captureBeyondViewport":false,"optimizeForSpeed":true}),
        )?;
        let image = shot["data"]
            .as_str()
            .ok_or_else(|| io::Error::other("Chromium no devolvió una imagen."))?;
        let frame = if self.last_image == image {
            None
        } else {
            let frame = Frame::decode(image)?;
            self.last_image = image.into();
            Some(Arc::new(frame))
        };
        Ok(Page {
            title: page["title"].as_str().unwrap_or("").into(),
            url: page["url"].as_str().unwrap_or("").into(),
            back: index > 0,
            forward: index + 1 < count,
            frame,
        })
    }
    fn history(&self, connection: &mut Connection, step: isize) -> io::Result<()> {
        let history = self.call(connection, "Page.getNavigationHistory", json!({}))?;
        let index = history["currentIndex"].as_i64().unwrap_or(0) + step as i64;
        if index >= 0
            && let Some(id) = history["entries"][index as usize]["id"].as_i64()
        {
            self.call(
                connection,
                "Page.navigateToHistoryEntry",
                json!({"entryId":id}),
            )?;
        }
        Ok(())
    }
}

fn run(
    binary: PathBuf,
    profile: PathBuf,
    commands: &mpsc::Receiver<Request>,
    updates: &mpsc::Sender<Update>,
) -> io::Result<()> {
    let mut connection = Connection::launch(binary, profile)?;
    let mut tabs = HashMap::<u64, Target>::new();
    let mut active: Option<(u64, Viewport)> = None;
    let mut last_capture = Instant::now();
    loop {
        match commands.recv_timeout(Duration::from_millis(45)) {
            Ok(Request::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Request::Show(next)) => {
                if active.map(|(id, _)| id) != next.map(|(id, _)| id)
                    && let Some((id, _)) = next
                    && let Some(tab) = tabs.get(&id)
                {
                    tab.call(&mut connection, "Page.bringToFront", json!({}))?;
                }
                active = next;
            }
            Ok(Request::Close(id)) => {
                if let Some(tab) = tabs.remove(&id) {
                    connection.call(None, "Target.closeTarget", json!({"targetId":tab.id}))?;
                }
                if active.is_some_and(|(active, _)| active == id) {
                    active = None;
                }
            }
            Ok(Request::Open(id, url)) => {
                let tab = match tabs.entry(id) {
                    std::collections::hash_map::Entry::Occupied(tab) => tab.into_mut(),
                    std::collections::hash_map::Entry::Vacant(tab) => {
                        tab.insert(Target::create(&mut connection)?)
                    }
                };
                if let Some((shown, viewport)) = active
                    && shown == id
                {
                    tab.resize(&mut connection, viewport)?;
                }
                tab.last_image.clear();
                match tab.call(&mut connection, "Page.navigate", json!({"url":url})) {
                    Ok(result) => {
                        if let Some(error) = result["errorText"].as_str()
                            && error != "net::ERR_ABORTED"
                        {
                            let _ = updates.send(Update::Error(
                                id,
                                format!("Chromium no pudo abrir la página ({error})."),
                            ));
                        }
                    }
                    Err(error) => {
                        let _ = updates.send(Update::Error(id, error.to_string()));
                    }
                }
            }
            Ok(Request::History(id, step)) => {
                if let Some(tab) = tabs.get(&id) {
                    tab.history(&mut connection, step)?;
                }
            }
            Ok(Request::Key(id, key)) => {
                if let Some(tab) = tabs.get(&id) {
                    key_input(tab, &mut connection, key)?;
                }
            }
            Ok(Request::Paste(id, text)) => {
                if let Some(tab) = tabs.get(&id) {
                    tab.call(&mut connection, "Input.insertText", json!({"text":text}))?;
                }
            }
            Ok(Request::Mouse(id, event, x, y)) => {
                if let Some(tab) = tabs.get(&id) {
                    mouse_input(tab, &mut connection, event, x, y)?;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let Some((id, viewport)) = active
            && last_capture.elapsed() >= Duration::from_millis(180)
            && let Some(target) = tabs.get_mut(&id)
        {
            target.resize(&mut connection, viewport)?;
            match target.snapshot(&mut connection) {
                Ok(page) => {
                    let _ = updates.send(Update::Page(id, page));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::BrokenPipe
                    ) =>
                {
                    return Err(error);
                }
                // Chromium can briefly reject captures during a process swap.
                Err(_) => {}
            }
            last_capture = Instant::now();
        }
    }
}

fn modifiers(flags: KeyModifiers) -> u8 {
    u8::from(flags.contains(KeyModifiers::ALT))
        | (u8::from(flags.contains(KeyModifiers::CONTROL)) * 2)
        | (u8::from(flags.contains(KeyModifiers::SHIFT)) * 8)
}

fn key_input(tab: &Target, connection: &mut Connection, event: KeyEvent) -> io::Result<()> {
    let mut flags = event.modifiers;
    let (key, code, vk) = match event.code {
        KeyCode::Char(ch) => {
            if !ch.is_ascii() && !flags.intersects(KeyModifiers::ALT | KeyModifiers::CONTROL) {
                tab.call(
                    connection,
                    "Input.insertText",
                    json!({"text":ch.to_string()}),
                )?;
                return Ok(());
            }
            let code = if ch.is_ascii_alphabetic() {
                format!("Key{}", ch.to_ascii_uppercase())
            } else if ch.is_ascii_digit() {
                format!("Digit{ch}")
            } else if ch == ' ' {
                "Space".to_owned()
            } else {
                String::new()
            };
            (ch.to_string(), code, ch.to_ascii_uppercase() as u32)
        }
        key => {
            let (name, vk) = match key {
                KeyCode::Enter => ("Enter", 13),
                KeyCode::Tab => ("Tab", 9),
                KeyCode::BackTab => {
                    flags.insert(KeyModifiers::SHIFT);
                    ("Tab", 9)
                }
                KeyCode::Backspace => ("Backspace", 8),
                KeyCode::Delete => ("Delete", 46),
                KeyCode::Left => ("ArrowLeft", 37),
                KeyCode::Right => ("ArrowRight", 39),
                KeyCode::Up => ("ArrowUp", 38),
                KeyCode::Down => ("ArrowDown", 40),
                KeyCode::Home => ("Home", 36),
                KeyCode::End => ("End", 35),
                KeyCode::PageUp => ("PageUp", 33),
                KeyCode::PageDown => ("PageDown", 34),
                KeyCode::Esc => ("Escape", 27),
                _ => return Ok(()),
            };
            (name.into(), name.into(), vk)
        }
    };
    let mut event_data = json!({"type":"rawKeyDown","key":key,"code":code,
        "windowsVirtualKeyCode":vk,"modifiers":modifiers(flags)});
    if key.chars().count() == 1 && !flags.intersects(KeyModifiers::ALT | KeyModifiers::CONTROL) {
        event_data["type"] = json!("keyDown");
        event_data["text"] = json!(key);
    }
    if key == "Enter" && !flags.intersects(KeyModifiers::ALT | KeyModifiers::CONTROL) {
        event_data["type"] = json!("keyDown");
        event_data["text"] = json!("\r");
    }
    tab.call(connection, "Input.dispatchKeyEvent", event_data.clone())?;
    event_data["type"] = json!("keyUp");
    event_data.as_object_mut().unwrap().remove("text");
    tab.call(connection, "Input.dispatchKeyEvent", event_data)?;
    Ok(())
}

fn mouse_input(
    tab: &Target,
    connection: &mut Connection,
    event: MouseEvent,
    x: usize,
    y: usize,
) -> io::Result<()> {
    let mut data = json!({"x":x,"y":y,"modifiers":modifiers(event.modifiers)});
    let button = |b| match b {
        MouseButton::Left => "left",
        MouseButton::Right => "right",
        MouseButton::Middle => "middle",
    };
    match event.kind {
        MouseEventKind::Down(b) | MouseEventKind::Up(b) => {
            data["type"] = json!(if matches!(event.kind, MouseEventKind::Down(_)) {
                "mousePressed"
            } else {
                "mouseReleased"
            });
            data["button"] = json!(button(b));
            data["clickCount"] = json!(1);
        }
        MouseEventKind::Moved => data["type"] = json!("mouseMoved"),
        MouseEventKind::Drag(b) => {
            data["type"] = json!("mouseMoved");
            data["buttons"] = json!(match b {
                MouseButton::Left => 1,
                MouseButton::Right => 2,
                MouseButton::Middle => 4,
            });
        }
        MouseEventKind::ScrollUp
        | MouseEventKind::ScrollDown
        | MouseEventKind::ScrollLeft
        | MouseEventKind::ScrollRight => {
            data["type"] = json!("mouseWheel");
            data["deltaX"] = json!(match event.kind {
                MouseEventKind::ScrollLeft => -96,
                MouseEventKind::ScrollRight => 96,
                _ => 0,
            });
            data["deltaY"] = json!(match event.kind {
                MouseEventKind::ScrollUp => -96,
                MouseEventKind::ScrollDown => 96,
                _ => 0,
            });
        }
    }
    tab.call(connection, "Input.dispatchMouseEvent", data)?;
    Ok(())
}
