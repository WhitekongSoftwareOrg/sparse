use crate::{browser::Page, web_frame::Frame};
use crate::{
    editor::Editor,
    web::{self, View},
};
use std::{
    io,
    sync::atomic::{AtomicU64, Ordering},
    sync::{Arc, mpsc::TryRecvError},
};
use url::Url;

const HISTORY_LIMIT: usize = 32;

pub struct Live {
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub frame: Option<Arc<Frame>>,
    pub back: bool,
    pub forward: bool,
    pub error: Option<String>,
}

pub struct Tab {
    pub id: u64,
    pub live: Option<Live>,
    pub address: Editor,
    history: Vec<Option<View>>,
    cursor: usize,
    pending: Option<(Url, web::Response)>,
    pub error: Option<&'static str>,
}

impl Default for Tab {
    fn default() -> Self {
        static NEXT_TAB: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_TAB.fetch_add(1, Ordering::Relaxed),
            live: None,
            address: Editor::default(),
            history: vec![None],
            cursor: 0,
            pending: None,
            error: None,
        }
    }
}

impl Tab {
    pub fn view(&self) -> Option<&View> {
        self.history[self.cursor].as_ref()
    }
    pub fn view_mut(&mut self) -> Option<&mut View> {
        self.history[self.cursor].as_mut()
    }
    pub fn loading(&self) -> bool {
        self.pending.is_some() || self.live.as_ref().is_some_and(|page| page.loading)
    }
    pub fn page(&self) -> bool {
        self.loading() || self.view().is_some() || self.error.is_some() || self.live.is_some()
    }

    pub fn open_live(&mut self, url: &str) {
        self.error = None;
        self.address.replace(url);
        self.live = Some(Live {
            title: String::new(),
            url: url.into(),
            loading: true,
            frame: None,
            back: false,
            forward: false,
            error: None,
        });
    }

    pub fn update_live(&mut self, page: Page) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let url: String = page.url.chars().filter(|ch| !ch.is_control()).collect();
        if url == "about:blank" && live.loading {
            return;
        }
        if url.starts_with("https://") || url.starts_with("http://") || url == "about:blank" {
            if self.address.text() == live.url {
                self.address
                    .replace(if url == "about:blank" { "" } else { &url });
            }
            live.url = url;
        }
        live.title = page.title.chars().filter(|ch| !ch.is_control()).collect();
        live.back = page.back;
        live.forward = page.forward;
        if let Some(frame) = page.frame {
            live.frame = Some(frame);
        }
        live.loading = false;
    }

    pub fn navigate(&mut self, url: Url) -> io::Result<()> {
        self.error = None;
        if let Some((current, _)) = &self.pending
            && current == &url
        {
            return Ok(());
        }
        if let Some(current) = self.view()
            && same_document(&current.url, &url)
            && url.fragment().is_some()
        {
            let view = View::new(current.document.clone(), url.clone());
            self.pending = None;
            self.address.replace(url.as_str());
            self.push(view);
            return Ok(());
        }
        let receiver = web::request(url.clone())?;
        self.address.replace(url.as_str());
        self.pending = Some((url, receiver));
        Ok(())
    }

    pub fn poll(&mut self) {
        let Some((requested, receiver)) = &self.pending else {
            return;
        };
        match receiver.try_recv() {
            Ok(document) => {
                let url = document.url.clone();
                if self.address.text() == requested.as_str() {
                    self.address.replace(url.as_str());
                }
                self.pending = None;
                self.push(View::new(document, url));
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.error = Some("Se interrumpió la carga de la página.");
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn push(&mut self, view: View) {
        self.history.truncate(self.cursor + 1);
        self.history.push(Some(view));
        if self.history.len() > HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.cursor = self.history.len() - 1;
    }

    pub fn can_step(&self, delta: isize) -> bool {
        if let Some(web) = &self.live {
            return if delta < 0 { web.back } else { web.forward };
        }
        if delta < 0 {
            self.loading() || self.cursor > 0
        } else {
            self.cursor + 1 < self.history.len()
        }
    }

    pub fn step(&mut self, delta: isize) {
        let waiting = self.pending.take().is_some();
        if !(waiting && delta < 0) {
            self.cursor = self
                .cursor
                .saturating_add_signed(delta)
                .min(self.history.len() - 1);
        }
        let address = self
            .view()
            .map(|view| view.url.to_string())
            .unwrap_or_default();
        self.address.replace(&address);
        self.error = None;
    }
}

fn same_document(a: &Url, b: &Url) -> bool {
    let mut a = a.clone();
    let mut b = b.clone();
    a.set_fragment(None);
    b.set_fragment(None);
    a == b
}
