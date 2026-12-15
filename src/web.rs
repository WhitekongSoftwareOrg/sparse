use ego_tree::NodeRef;
use encoding_rs::{Encoding, UTF_8};
use percent_encoding::percent_decode_str;
use reqwest::{blocking::Client, header, redirect};
use scraper::{ElementRef, Html, Node, Selector};
use std::{
    collections::HashMap,
    io::Read,
    sync::{Arc, LazyLock, mpsc},
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use url::Url;

const BODY_LIMIT: u64 = 2 * 1024 * 1024;

pub fn address(input: &str) -> Result<Url, &'static str> {
    let input = input.trim();
    if input.is_empty() || input.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Escribe una dirección web, por ejemplo https://example.org.");
    }
    let url = if input.contains("://") {
        Url::parse(input)
    } else {
        let host = input.split(['/', '#', '?', ':']).next().unwrap_or_default();
        if !host.contains('.') && host != "localhost" && !input.starts_with('[') {
            return Err("Escribe una URL con http:// o https://.");
        }
        Url::parse(&format!("https://{input}"))
    };
    url.ok()
        .filter(web_url)
        .ok_or("La dirección debe usar HTTP o HTTPS.")
}

fn web_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
}

pub type Response = mpsc::Receiver<Arc<Document>>;

pub fn request(url: Url) -> std::io::Result<Response> {
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("sparse-web".into())
        .spawn(move || {
            let document = fetch(&url).unwrap_or_else(|message| {
                Document::message(url, "No se pudo abrir la página", &message)
            });
            let _ = send.send(Arc::new(document));
        })?;
    Ok(receive)
}

fn fetch(url: &Url) -> Result<Document, String> {
    static CLIENT: LazyLock<Result<Client, reqwest::Error>> = LazyLock::new(|| {
        Client::builder()
            .user_agent(concat!("Sparse/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(6))
            .redirect(redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 10 || !web_url(attempt.url()) {
                    attempt.error("Redirección no admitida")
                } else {
                    attempt.follow()
                }
            }))
            .build()
    });
    let client = CLIENT
        .as_ref()
        .map_err(|_| "No se pudo iniciar la conexión HTTP.")?;
    let response = client
        .get(url.clone())
        .header(
            header::ACCEPT,
            "text/html, application/xhtml+xml, text/plain",
        )
        .send()
        .map_err(|error| {
            if error.is_timeout() {
                "La página tardó demasiado en responder."
            } else if error.is_redirect() {
                "La página devolvió una redirección no admitida."
            } else {
                "No se pudo conectar. Comprueba la dirección y la conexión."
            }
        })?;
    let final_url = response.url().clone();
    if !response.status().is_success() {
        return Ok(Document::message(
            final_url,
            "Error HTTP",
            &format!("El servidor respondió con {}.", response.status()),
        ));
    }
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<mime::Mime>().ok());
    let plain = content_type
        .as_ref()
        .is_some_and(|kind| kind.essence_str() == "text/plain");
    if !plain
        && content_type.as_ref().is_some_and(|kind| {
            !matches!(kind.essence_str(), "text/html" | "application/xhtml+xml")
        })
    {
        return Ok(Document::message(
            final_url,
            "Formato no admitido",
            "Esta versión puede leer páginas HTML y documentos de texto.",
        ));
    }
    let mut bytes = Vec::new();
    response
        .take(BODY_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Se interrumpió la descarga de la página.")?;
    if bytes.len() as u64 > BODY_LIMIT {
        return Err("La página supera el límite de 2 MiB.".into());
    }
    let encoding = content_type
        .as_ref()
        .and_then(|kind| kind.get_param(mime::CHARSET))
        .and_then(|label| Encoding::for_label(label.as_str().as_bytes()))
        .unwrap_or(UTF_8);
    let (text, _, _) = encoding.decode(&bytes);
    Ok(if plain {
        Document::message(final_url, "Documento de texto", &text)
    } else {
        Document::html(final_url, &text)
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Text,
    Heading,
    Code,
    Quote,
    List,
}

#[derive(Clone)]
pub struct Run {
    pub text: String,
    pub link: Option<usize>,
}

#[derive(Default)]
struct Block {
    kind: Kind,
    runs: Vec<Run>,
}

pub struct Document {
    pub title: String,
    pub url: Url,
    pub links: Vec<Url>,
    blocks: Vec<Block>,
    anchors: HashMap<String, usize>,
    main: Option<usize>,
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|&c| {
            (!c.is_control() || matches!(c, '\n' | '\r' | '\t'))
                && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .collect()
}

fn words(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Document {
    fn message(url: Url, title: &str, text: &str) -> Self {
        let mut builder = Builder::new(url.clone());
        builder.add(&clean(text), Kind::Code, None);
        builder.finish(title.to_owned(), url)
    }

    fn html(url: Url, source: &str) -> Self {
        let parsed = Html::parse_document(source);
        let select = |name: &str| parsed.select(&Selector::parse(name).unwrap()).next();
        let title = select("title")
            .map(|el| words(&el.text().collect::<String>()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| url.host_str().unwrap_or("Página web").into());
        let base = select("base[href]")
            .and_then(|el| el.attr("href"))
            .and_then(|href| url.join(href).ok())
            .filter(web_url)
            .unwrap_or_else(|| url.clone());
        let mut builder = Builder::new(base);
        let body = select("body").unwrap_or_else(|| parsed.root_element());
        builder.walk(*body, Kind::Text, None, 0);
        builder.flush();
        if builder.blocks.is_empty() {
            builder.add(
                "La página no contiene texto legible en el HTML recibido.",
                Kind::Text,
                None,
            );
        }
        builder.finish(title, url)
    }

    fn anchor(&self, fragment: &str) -> usize {
        let id = percent_decode_str(fragment).decode_utf8_lossy();
        self.anchors.get(id.as_ref()).copied().unwrap_or_default()
    }

    fn rows(&self, width: usize) -> Vec<Row> {
        let mut rows = Vec::new();
        for (index, block) in self.blocks.iter().enumerate() {
            let continues_list =
                index > 0 && block.kind == Kind::List && self.blocks[index - 1].kind == Kind::List;
            if index > 0 && !continues_list {
                rows.push(Row::new(index, 0, Kind::Text));
            }
            let start = rows.len();
            let mut row = Row::new(index, 1, block.kind);
            let flush = |rows: &mut Vec<Row>, row: &mut Row| {
                let line = rows.len() - start + 2;
                rows.push(std::mem::replace(row, Row::new(index, line, block.kind)));
            };
            for run in &block.runs {
                for piece in run.text.split_word_bounds() {
                    if piece.contains('\n') && block.kind == Kind::Code {
                        for _ in piece.chars().filter(|&ch| ch == '\n') {
                            flush(&mut rows, &mut row);
                        }
                        continue;
                    }
                    if block.kind != Kind::Code
                        && row.width > 0
                        && !piece.trim().is_empty()
                        && row.width + piece.width() > width
                    {
                        flush(&mut rows, &mut row);
                    }
                    for glyph in piece.graphemes(true) {
                        let glyph = if glyph == "\t" { "    " } else { glyph };
                        let glyph_width = glyph.width();
                        if row.width + glyph_width > width {
                            flush(&mut rows, &mut row);
                        }
                        if block.kind == Kind::Code || row.width > 0 || !glyph.trim().is_empty() {
                            row.push(glyph, glyph_width, run.link);
                        }
                    }
                }
            }
            if row.width > 0 || rows.len() == start {
                rows.push(row);
            }
        }
        rows
    }
}

struct Builder {
    base: Url,
    blocks: Vec<Block>,
    current: Block,
    anchors: HashMap<String, usize>,
    main: Option<usize>,
    links: Vec<Url>,
    pending_space: bool,
}

impl Builder {
    fn new(base: Url) -> Self {
        Self {
            base,
            blocks: vec![],
            current: Block::default(),
            anchors: HashMap::new(),
            main: None,
            links: vec![],
            pending_space: false,
        }
    }
    fn flush(&mut self) {
        if !self.current.runs.is_empty() {
            self.blocks.push(std::mem::take(&mut self.current));
        }
        self.pending_space = false;
    }
    fn add(&mut self, text: &str, kind: Kind, link: Option<usize>) {
        if self.current.runs.is_empty() {
            self.current.kind = kind;
        }
        let text = if kind == Kind::Code {
            clean(text).replace("\r\n", "\n").replace('\r', "\n")
        } else {
            let value = words(text);
            if value.is_empty() {
                self.pending_space |= text.chars().any(char::is_whitespace);
                return;
            }
            let spaced = (self.pending_space || text.starts_with(char::is_whitespace))
                && !self.current.runs.is_empty();
            self.pending_space = text.ends_with(char::is_whitespace);
            if spaced { format!(" {value}") } else { value }
        };
        if !text.is_empty() {
            self.current.runs.push(Run { text, link });
        }
    }

    fn walk(&mut self, node: NodeRef<'_, Node>, kind: Kind, mut link: Option<usize>, depth: usize) {
        if depth >= 128 {
            return;
        }
        if let Node::Text(text) = node.value() {
            self.add(text, kind, link);
            return;
        }
        let Some(el) = ElementRef::wrap(node) else {
            return;
        };
        let name = el.value().name();
        if el.attr("hidden").is_some()
            || matches!(
                name,
                "head"
                    | "script"
                    | "style"
                    | "template"
                    | "svg"
                    | "iframe"
                    | "form"
                    | "button"
                    | "noscript"
            )
        {
            return;
        }
        let style = match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Kind::Heading,
            "pre" => Kind::Code,
            "blockquote" => Kind::Quote,
            "li" => Kind::List,
            _ => kind,
        };
        let block = matches!(
            name,
            "p" | "pre"
                | "li"
                | "blockquote"
                | "article"
                | "section"
                | "main"
                | "div"
                | "header"
                | "footer"
                | "nav"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "tr"
                | "dt"
                | "dd"
                | "figcaption"
        );
        let is_main = name == "main" || el.attr("role") == Some("main");
        if block || name == "hr" || is_main {
            self.flush();
        }
        if is_main && self.main.is_none() {
            self.main = Some(self.blocks.len());
        }
        if let Some(id) = el
            .attr("id")
            .or_else(|| if name == "a" { el.attr("name") } else { None })
        {
            self.anchors.entry(id.into()).or_insert(self.blocks.len());
        }
        if name == "a"
            && let Some(url) = el
                .attr("href")
                .and_then(|link| self.base.join(link).ok())
                .filter(web_url)
        {
            link = Some(self.links.len());
            self.links.push(url);
        }
        match name {
            "img" => {
                if let Some(alt) = el.attr("alt").filter(|s| !s.trim().is_empty()) {
                    self.add(&format!("[Imagen: {alt}]"), style, link);
                }
            }
            "br" if style == Kind::Code => self.add("\n", style, link),
            "br" => self.flush(),
            _ => {
                if name == "li" {
                    self.add("• ", style, None);
                }
                if matches!(name, "td" | "th") && !self.current.runs.is_empty() {
                    self.add(" | ", style, None);
                }
                for child in node.children() {
                    self.walk(child, style, link, depth + 1);
                }
            }
        }
        if block || is_main {
            self.flush();
        }
    }

    fn finish(mut self, title: String, url: Url) -> Document {
        self.flush();
        Document {
            title,
            url,
            links: self.links,
            blocks: self.blocks,
            anchors: self.anchors,
            main: self.main,
        }
    }
}

pub struct Row {
    block: usize,
    line: usize,
    pub width: usize,
    pub kind: Kind,
    pub runs: Vec<Run>,
}
impl Row {
    fn new(block: usize, line: usize, kind: Kind) -> Self {
        Self {
            block,
            line,
            width: 0,
            kind,
            runs: vec![],
        }
    }
    fn push(&mut self, glyph: &str, width: usize, link: Option<usize>) {
        self.width += width;
        if let Some(last) = self.runs.last_mut().filter(|r| r.link == link) {
            last.text.push_str(glyph);
        } else {
            self.runs.push(Run {
                text: glyph.into(),
                link,
            });
        }
    }
}

pub struct View {
    pub document: Arc<Document>,
    pub url: Url,
    pub top: usize,
    pub selected: Option<usize>,
    pub rows: Vec<Row>,
    width: usize,
    anchor: Option<usize>,
}
impl View {
    pub fn new(document: Arc<Document>, url: Url) -> Self {
        let anchor = url
            .fragment()
            .map(|id| document.anchor(id))
            .or(document.main);
        Self {
            document,
            url,
            top: 0,
            selected: None,
            rows: vec![],
            width: 0,
            anchor,
        }
    }
    pub fn reflow(&mut self, width: usize, height: usize) {
        if width.max(1) != self.width {
            let position = self
                .rows
                .get(self.top)
                .map(|row| (row.block, row.line))
                .unwrap_or_default();
            self.width = width.max(1);
            self.rows = self.document.rows(self.width);
            self.top = self
                .rows
                .partition_point(|row| (row.block, row.line) < position);
        }
        if let Some(anchor) = self.anchor.take() {
            self.top = self
                .rows
                .iter()
                .position(|row| row.block == anchor)
                .unwrap_or_default();
        }
        self.top = self.top.min(self.rows.len().saturating_sub(height.max(1)));
    }
    pub fn scroll(&mut self, delta: isize, height: usize) {
        self.top = self
            .top
            .saturating_add_signed(delta)
            .min(self.rows.len().saturating_sub(height));
    }
    pub fn select(&mut self, reverse: bool, height: usize) {
        let mut links = Vec::new();
        for (row, line) in self.rows.iter().enumerate() {
            for id in line.runs.iter().filter_map(|run| run.link) {
                if links.last().is_none_or(|&(_, last)| last != id) {
                    links.push((row, id));
                }
            }
        }
        if links.is_empty() {
            return;
        }
        let current = links.iter().position(|&(_, id)| Some(id) == self.selected);
        let next = match (current, reverse) {
            (Some(i), true) => (i + links.len() - 1) % links.len(),
            (Some(i), false) => (i + 1) % links.len(),
            (None, true) => links
                .iter()
                .rposition(|&(row, _)| row < self.top + height)
                .unwrap_or(links.len() - 1),
            (None, false) => links
                .iter()
                .position(|&(row, _)| row >= self.top)
                .unwrap_or(0),
        };
        if let Some(&(row, id)) = links.get(next) {
            self.selected = Some(id);
            if row < self.top {
                self.top = row;
            } else if row >= self.top + height {
                self.top = row + 1 - height;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_keeps_path_query_and_fragment_and_only_accepts_web_protocols() {
        let url = address(" example.org/docs?a=1#parte ").unwrap();
        assert_eq!(url.as_str(), "https://example.org/docs?a=1#parte");
        assert!(address("http://127.0.0.1:8080/").is_ok());
        for input in [
            "buscar algo",
            "file:///etc/hosts",
            "ftp://example.org",
            "https://user:pass@example.org",
            "javascript:alert(1)",
        ] {
            assert!(address(input).is_err(), "{input}");
        }
    }

    #[test]
    fn renders_semantic_content_and_resolves_links_without_rendering_scripts() {
        let url = Url::parse("https://example.org/a/").unwrap();
        let document = Arc::new(Document::html(
            url.clone(),
            r#"
            <head><title>Documentación</title><base href="/docs/"></head>
            <main><h1>Hola</h1><p>Un <a href="next?q=1">enlace largo</a> válido.</p>
            <img alt="Diagrama"><script>NO MOSTRAR</script><div hidden>OCULTO</div>
            <pre>  let x = 1;
    let y = 2;</pre><h2 id="final">Fin</h2>
            <a href="javascript:alert(1)">Texto sin enlace</a></main>
        "#,
        ));
        assert_eq!(document.title, "Documentación");
        assert_eq!(
            document.links.iter().map(Url::as_str).collect::<Vec<_>>(),
            ["https://example.org/docs/next?q=1"]
        );
        let mut view = View::new(document, url.join("#final").unwrap());
        view.reflow(20, 1);
        assert!(view.top > 0);
        let text = view
            .rows
            .iter()
            .flat_map(|row| &row.runs)
            .map(|run| run.text.as_str())
            .collect::<Vec<_>>();
        assert!(text.contains(&"Hola"));
        assert!(text.contains(&"  let x = 1;"));
        assert!(text.contains(&"    let y = 2;"));
        assert!(text.iter().any(|line| line.contains("Diagrama")));
        assert!(
            text.iter()
                .all(|line| !line.contains("MOSTRAR") && !line.contains("OCULTO"))
        );
        assert!(view.rows[0].kind == Kind::Heading);
    }
}
