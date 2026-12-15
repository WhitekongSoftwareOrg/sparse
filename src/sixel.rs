// Animated scenery and static controls share a dot lattice. Native text cells
// are excluded from both sets of images so editing never disturbs the artwork.
use crate::{
    art::{BAYER, H, Scene, W},
    pixel_text,
    ui::{self, Layout},
};
use ratatui::{layout::Rect, style::Color};
use std::io::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub area: Rect,
    pub cw: usize,
    pub ch: usize,
}

impl Grid {
    pub fn from_size(size: crossterm::terminal::WindowSize) -> Option<Self> {
        let (cols, rows) = (size.columns, size.rows);
        if cols < 30 || rows < 15 {
            return None;
        }
        let cw = usize::from(size.width / cols);
        let ch = usize::from(size.height / rows);
        // A missing or implausible pixel geometry cannot safely place images.
        if !(2..=256).contains(&cw)
            || !(4..=512).contains(&ch)
            || usize::from(size.width) * usize::from(size.height) > 40_000_000
        {
            return None;
        }
        Some(Self {
            area: Rect::new(0, 0, cols, rows),
            cw,
            ch,
        })
    }
    fn tiles(self, l: &Layout, f: Rect) -> Vec<Rect> {
        let w = l.art.width;
        let regions = [
            Rect::new(0, l.header.bottom(), w, f.y - l.header.bottom()),
            Rect::new(0, f.y, f.x, f.height),
            Rect::new(f.right(), f.y, w - f.right(), f.height),
            Rect::new(0, f.bottom(), w, l.art.height - f.bottom()),
        ];
        let mut result = Vec::new();
        let dx = (512 / self.cw).max(1) as u16;
        let dy = (320 / self.ch).max(1) as u16;
        for r in regions {
            for y in (r.y..r.bottom()).step_by(dy.into()) {
                for x in (r.x..r.right()).step_by(dx.into()) {
                    result.push(Rect::new(
                        x,
                        y,
                        dx.min(r.right() - x),
                        dy.min(r.bottom() - y),
                    ));
                }
            }
        }
        result
    }
}

// Each original palette color has three edge coverage levels. All 193
// registers fit in a standard 256-color Sixel palette.
fn shades(colors: &[[u8; 3]]) -> Vec<[u8; 3]> {
    let mut result = vec![colors[0]];
    for ink in &colors[1..] {
        for k in 1..=3 {
            result.push(std::array::from_fn(|i| {
                ((u16::from(colors[0][i]) * (3 - k) + u16::from(ink[i]) * k + 1) / 3) as u8
            }));
        }
    }
    result
}

// Interpolate the original dot weights on a finer grid. Pick the strongest
// contributing ink to keep fine highlights in the limited Sixel palette.
fn axis(src: usize, dst: usize) -> Vec<[(usize, f32); 2]> {
    (0..dst)
        .map(|i| {
            let p = ((i as f32 + 0.5) * src as f32 / dst as f32 - 0.5).clamp(0., (src - 1) as f32);
            let j = p as usize;
            [(j, 1. - p.fract()), ((j + 1).min(src - 1), p.fract())]
        })
        .collect()
}

fn dimensions(w: usize, h: usize, density: usize) -> (usize, usize) {
    // Leave room for distinguishable small, medium and large dots.
    let scale = (density as f32)
        .min(w as f32 / (W * 4) as f32)
        .min(h as f32 / (H * 4) as f32);
    let (nx, ny) = (
        ((W as f32 * scale).round() as usize).max(1),
        ((H as f32 * scale).round() as usize).max(1),
    );
    (nx, ny)
}

fn raster(scene: &Scene, tick: usize, w: usize, h: usize, density: usize) -> Vec<u8> {
    let (a, b, fade) = scene.frames_at(tick);
    let mut pixels = vec![0; w * h];
    let (nx, ny) = dimensions(w, h, density);
    let (sx, sy) = (w as f32 / nx as f32, h as f32 / ny as f32);
    let pitch = sx.min(sy);
    let xs = axis(W, nx);
    let ys = axis(H, ny);
    for (y, rows) in ys.iter().enumerate() {
        for (x, cols) in xs.iter().enumerate() {
            let (mut weight, mut strongest, mut ink) = (0., 0., 0u8);
            for &(v, dy) in rows {
                for &(u, dx) in cols {
                    let i = v * W + u;
                    for (code, t) in [(a[i], 1. - fade), (b[i], fade)] {
                        let k = dx * dy * t * (code & 3) as f32;
                        weight += k;
                        if k > strongest {
                            strongest = k;
                            ink = code >> 2;
                        }
                    }
                }
            }
            let level = (weight + (BAYER[y % 4][x % 4] as f32 + 0.5) / 16.) as usize;
            if level == 0 {
                continue;
            }
            let cx = (x as f32 + 0.5) * sx - 0.5;
            let cy = (y as f32 + 0.5) * sy - 0.5;
            stamp(&mut pixels, w, (cx, cy), pitch, level, ink * 3);
        }
    }
    pixels
}

fn stamp(
    pixels: &mut [u8],
    w: usize,
    (cx, cy): (f32, f32),
    pitch: f32,
    level: usize,
    register: u8,
) {
    let h = pixels.len() / w;
    let radius = pitch * [0., 0.16, 0.32, 0.48][level];
    let bound = radius + 0.5;
    for py in (cy - bound).ceil() as usize..=((cy + bound) as usize).min(h - 1) {
        let dy = py as f32 - cy;
        for px in (cx - bound).ceil() as usize..=((cx + bound) as usize).min(w - 1) {
            let dx = px as f32 - cx;
            let coverage = ((bound - (dx * dx + dy * dy).sqrt()).clamp(0., 1.) * 3.).round() as u8;
            if coverage > 0 {
                pixels[py * w + px] = register + coverage;
            }
        }
    }
}

// Split each control into horizontal strips around the native text. Changes
// in the notice length therefore never leave stale graphics over letters.
fn strips(rect: Rect, holes: &[Rect]) -> Vec<Rect> {
    let mut result = vec![];
    for y in rect.y..rect.bottom() {
        let mut x = rect.x;
        for hole in holes
            .iter()
            .filter(|r| r.y == y && r.x >= rect.x && r.right() <= rect.right())
        {
            if hole.x > x {
                result.push(Rect::new(x, y, hole.x - x, 1));
            }
            x = hole.right();
        }
        if x < rect.right() {
            result.push(Rect::new(x, y, rect.right() - x, 1));
        }
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Controls {
    pub focused: bool,
    pub hover: bool,
    pub notice: Option<u8>,
    pub tabs: usize,
    pub active: usize,
    pub help: Option<usize>,
    pub page: bool,
}

fn controls(out: &mut Vec<u8>, grid: Grid, scene: &Scene, density: usize, state: Controls) {
    let l = Layout::new(grid.area);
    let inks = ui::inks(scene);
    let chrome = l.chrome(state.tabs, state.active, state.help);
    let labels = l.labels(&chrome, state.notice, ui::rgb(inks[0]));
    let mut holes: Vec<_> = labels
        .iter()
        .filter(|label| label.rect.y > 0 && label.rect.y < l.bar.y)
        .map(|label| label.rect)
        .collect();
    holes.sort_by_key(|r| r.x);
    let w = grid.cw * l.art.width as usize;
    let h = grid.ch * l.art.height as usize;
    let (nx, ny) = dimensions(w, h, density);
    let (sx, sy) = (w as f32 / nx as f32, h as f32 / ny as f32);
    let pattern = ui::Pattern {
        layout: &l,
        focused: state.focused,
        chrome: &chrome,

        dx: sx / grid.cw as f32,
        dy: sy / grid.ch as f32,
    };
    for rect in [l.header, l.bar]
        .into_iter()
        .chain(state.help.map(|_| l.help()))
    {
        let mut colors = shades(&[scene.colors()[0], inks[0], inks[1], inks[2]]);
        let left = rect.x as usize * grid.cw;
        let top = rect.y as usize * grid.ch;
        let width = rect.width as usize * grid.cw;
        let height = rect.height as usize * grid.ch;
        let mut pixels = vec![0; width * height];
        for j in (top as f32 / sy).floor() as usize..((top + height) as f32 / sy).ceil() as usize {
            let y = (j as f32 + 0.5) * sy;
            for i in
                (left as f32 / sx).floor() as usize..((left + width) as f32 / sx).ceil() as usize
            {
                let x = (i as f32 + 0.5) * sx;
                if let Some((level, ink)) = pattern.dot(x / grid.cw as f32, y / grid.ch as f32) {
                    stamp(
                        &mut pixels,
                        width,
                        (x - left as f32 - 0.5, y - top as f32 - 0.5),
                        sx.min(sy),
                        level,
                        ink as u8 * 3,
                    );
                }
            }
        }
        if rect == l.header || rect == l.bar {
            // Reserve the cell-size font for the editor. Compact chrome is
            // typeset with the same embedded typeface as the scene credit.
            let advance = (grid.cw * 3 / 5).min(grid.ch / 3).max(1);
            let size = advance as f32 / 0.6;
            let baseline = (grid.ch as f32 * 0.47 + size * 0.31).round() as usize;
            let mut ramps = Vec::new();
            for label in labels.iter().filter(|label| label.rect.y == rect.y) {
                let mut x = (label.rect.x - rect.x) as usize * grid.cw;
                let end = label.rect.right() as usize * grid.cw;
                for span in &label.line.spans {
                    let Some(Color::Rgb(r, g, b)) = span.style.fg else {
                        continue;
                    };
                    let ink = [r, g, b];
                    let base = if let Some((_, base)) = ramps.iter().find(|(rgb, _)| *rgb == ink) {
                        *base
                    } else {
                        let base = pixel_text::ramp(&mut colors, ink);
                        ramps.push((ink, base));
                        base
                    };
                    let room = end.saturating_sub(x) / advance;
                    let content: String = span.content.chars().take(room).collect();
                    pixel_text::paint(
                        &mut pixels,
                        width,
                        &content,
                        (x, baseline),
                        size,
                        advance,
                        base,
                    );
                    x += content.chars().count() * advance;
                }
            }
        }
        for strip in strips(rect, &holes) {
            let y = (strip.y - rect.y) as usize * grid.ch;
            let mut col = strip.x;
            while col < strip.right() {
                let cells = (strip.right() - col).min((512 / grid.cw) as u16);
                let x = (col - rect.x) as usize * grid.cw;
                let tw = cells as usize * grid.cw;
                let mut tile = Vec::with_capacity(tw * grid.ch);
                for row in y..y + grid.ch {
                    tile.extend_from_slice(&pixels[row * width + x..row * width + x + tw]);
                }
                write!(out, "\x1b[{};{}H", strip.y + 1, col + 1).unwrap();
                encode(out, &tile, tw, grid.ch, &colors);
                col += cells;
            }
        }
    }
}

fn paint_search(
    pixels: &mut [u8],
    grid: Grid,
    scene: &Scene,
    palette: &mut Vec<[u8; 3]>,
    density: usize,
    state: Controls,
) -> Vec<Rect> {
    let layout = Layout::new(grid.area);
    let chrome = layout.chrome(state.tabs, state.active, None);
    let inks = ui::inks(scene);
    let labels = layout.labels(&chrome, state.notice, ui::rgb(inks[0]));
    let title = labels[0].rect;
    let field = layout.field;
    let w = layout.art.width as usize * grid.cw;
    let h = layout.art.height as usize * grid.ch;
    let (nx, ny) = dimensions(w, h, density);
    let (sx, sy) = (w as f32 / nx as f32, h as f32 / ny as f32);
    let pattern = ui::Pattern {
        layout: &layout,
        focused: state.focused,
        chrome: &chrome,
        dx: sx / grid.cw as f32,
        dy: sy / grid.ch as f32,
    };
    let (left, right) = (field.x as usize * grid.cw, field.right() as usize * grid.cw);
    let (top, bottom) = (
        field.y as usize * grid.ch,
        field.bottom() as usize * grid.ch,
    );
    for y in top..bottom {
        for x in left..right {
            let distance = pattern.distance(
                field,
                (x as f32 + 0.5) / grid.cw as f32,
                (y as f32 + 0.5) / grid.ch as f32,
                2.1,
            );
            // Feather the transition with the same ordered dither as the art.
            let threshold = (BAYER[y % 4][x % 4] as f32 + 0.5) / 16.;
            if (0.25 - distance) / 1.30 > threshold {
                pixels[y * w + x] = 0;
            }
        }
    }
    let base = (palette.len() - 1) as u8;
    let shades = shades(&[palette[0], inks[0], inks[1], inks[2]]);
    palette.extend_from_slice(&shades[1..]);
    for row in (top as f32 / sy).floor() as usize..(bottom as f32 / sy).ceil() as usize {
        let y = (row as f32 + 0.5) * sy;
        for col in (left as f32 / sx).floor() as usize..(right as f32 / sx).ceil() as usize {
            let x = (col as f32 + 0.5) * sx;
            if let Some((level, ink)) = pattern.dot(x / grid.cw as f32, y / grid.ch as f32) {
                stamp(
                    pixels,
                    w,
                    (x - 0.5, y - 0.5),
                    sx.min(sy),
                    level,
                    base + ink as u8 * 3,
                );
            }
        }
    }
    strips(field, &[title, layout.input])
}
fn run(out: &mut Vec<u8>, count: usize, mask: u8) {
    if count > 3 {
        write!(out, "!{count}").unwrap();
        out.push(63 + mask);
    } else {
        out.extend(std::iter::repeat_n(63 + mask, count));
    }
}

// Sixel stores six vertical pixels per byte. Group the non-empty columns
// by color, then run-length encode both the gaps and repeated masks.
fn encode(out: &mut Vec<u8>, pixels: &[u8], w: usize, h: usize, colors: &[[u8; 3]]) {
    write!(out, "\x1bP0;1;0q\"1;1;{w};{h}").unwrap();
    let mut defined = [false; 256];
    let mut planes: Vec<Vec<(usize, u8)>> = (0..colors.len()).map(|_| vec![]).collect();
    for y in (0..h).step_by(6) {
        if y > 0 {
            out.push(b'-');
        }
        let rows = (h - y).min(6);
        for x in 0..w {
            for j in 0..rows {
                let c = pixels[(y + j) * w + x] as usize;
                if c == 0 {
                    continue;
                }
                let plane = &mut planes[c];
                if let Some((last, bits)) = plane.last_mut()
                    && *last == x
                {
                    *bits |= 1 << j;
                } else {
                    plane.push((x, 1 << j));
                }
            }
        }
        for (c, plane) in planes.iter_mut().enumerate() {
            if c != 0 && plane.is_empty() {
                continue;
            }
            if c != 0 {
                out.push(b'$');
            }
            write!(out, "#{c}").unwrap();
            if !defined[c] {
                let [r, g, b] = colors[c].map(|v| (u16::from(v) * 100 + 127) / 255);
                write!(out, ";2;{r};{g};{b}").unwrap();
                // Defining a register alone does not select it in every terminal.
                write!(out, "#{c}").unwrap();
                defined[c] = true;
            }
            if c == 0 {
                run(out, w, (1 << rows) - 1);
                continue;
            }
            let mut pos = 0;
            let mut i = 0;
            while i < plane.len() {
                let (x, mask) = plane[i];
                run(out, x - pos, 0);
                pos = x + 1;
                i += 1;
                while i < plane.len() && plane[i] == (pos, mask) {
                    pos += 1;
                    i += 1;
                }
                run(out, pos - x, mask);
            }
            plane.clear();
        }
    }
    out.extend_from_slice(b"\x1b\\");
}

#[derive(Default)]
pub struct Renderer {
    last: Option<(Grid, usize, usize, usize, bool, Rect)>,
    controls: Option<Controls>,
    tiles: Vec<Vec<u8>>,
}
impl Renderer {
    pub fn draw(
        &mut self,
        grid: Grid,
        scene: &Scene,
        index: usize,
        tick: usize,
        density: usize,
        state: Controls,
    ) -> Vec<u8> {
        let layout = Layout::new(grid.area);
        let center = if state.page {
            crate::reader::Reader::new(&layout).panel
        } else {
            layout.center(state.help.is_some())
        };
        let key = (grid, index, tick, density, state.hover, center);
        let mut out = vec![];
        if self.last.is_none_or(|(g, i, _, d, _, old_center)| {
            g != grid || i != index || d != density || old_center != center
        }) {
            self.tiles.clear();
            self.controls = None;
        }
        let chrome = Controls {
            hover: false,
            ..state
        };
        let search_changed = self
            .controls
            .is_some_and(|old| old.notice != state.notice || old.focused != state.focused)
            && state.help.is_none()
            && !state.page;
        if self.controls != Some(chrome) {
            controls(&mut out, grid, scene, density, state);
            self.controls = Some(chrome);
        }
        if self.last == Some(key) && !search_changed {
            return out;
        }
        self.last = Some(key);
        let w = grid.cw * layout.art.width as usize;
        let h = grid.ch * layout.art.height as usize;
        let mut pixels = raster(scene, tick, w, h, density);
        let mut colors = shades(&scene.colors());
        crate::credit::Credit::new(grid.area, index, Some(grid)).paint(
            &mut pixels,
            grid,
            &mut colors,
            scene,
            state.hover,
        );
        let mut tiles = grid.tiles(&layout, center);
        if state.help.is_none() && !state.page {
            if search_changed {
                self.tiles.truncate(tiles.len());
            }
            let dx = (512 / grid.cw).max(1) as u16;
            for strip in paint_search(&mut pixels, grid, scene, &mut colors, density, state) {
                for col in (strip.x..strip.right()).step_by(dx.into()) {
                    tiles.push(Rect::new(col, strip.y, dx.min(strip.right() - col), 1));
                }
            }
        }
        for (i, tile) in tiles.into_iter().enumerate() {
            let x = tile.x as usize * grid.cw;
            let y = tile.y as usize * grid.ch;
            let tw = tile.width as usize * grid.cw;
            let th = tile.height as usize * grid.ch;
            if self.tiles.len() == i {
                self.tiles.push(vec![]);
            }
            let old = &mut self.tiles[i];
            let mut changed = old.is_empty();
            old.resize(tw * th, 0);
            for row in 0..th {
                let start = (y + row) * w + x;
                let src = &pixels[start..start + tw];
                let dst = &mut old[row * tw..(row + 1) * tw];
                if src != dst {
                    changed = true;
                    dst.copy_from_slice(src);
                }
            }
            if changed {
                write!(out, "\x1b[{};{}H", tile.y + 1, tile.x + 1).unwrap();
                encode(&mut out, old, tw, th, &colors);
            }
        }
        out
    }
}

// Keep page tiles within the reader body, clear of native URL and toolbar text.
pub(crate) fn paint_web(grid: Grid, body: Rect, pixels: &[u8], palette: &[[u8; 3]]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut tile = Vec::new();
    let width = body.width as usize * grid.cw;
    let step_x = (512 / grid.cw).max(1) as u16;
    let step_y = (300 / grid.ch).max(1) as u16;
    for y in (0..body.height).step_by(step_y.into()) {
        for x in (0..body.width).step_by(step_x.into()) {
            let h = (body.height - y).min(step_y) as usize * grid.ch;
            let w = (body.width - x).min(step_x) as usize * grid.cw;
            let offset = x as usize * grid.cw;
            tile.clear();
            for row in y as usize * grid.ch..y as usize * grid.ch + h {
                let i = row * width + offset;
                tile.extend_from_slice(&pixels[i..i + w]);
            }
            write!(out, "\x1b[{};{}H", body.y + y + 1, body.x + x + 1).unwrap();
            encode(&mut out, &tile, w, h, palette);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::terminal::WindowSize;

    #[test]
    fn missing_pixel_geometry_falls_back_to_text() {
        assert!(
            Grid::from_size(WindowSize {
                columns: 80,
                rows: 24,
                width: 0,
                height: 0
            })
            .is_none()
        );
    }

    #[test]
    fn tiles_cover_only_the_background_once() {
        for (w, h) in [(30, 7), (80, 24), (182, 53), (320, 100)] {
            let grid = Grid {
                area: Rect::new(0, 0, w, h),
                cw: 14,
                ch: 27,
            };
            let l = Layout::new(grid.area);
            for center in [l.field, l.help(), crate::reader::Reader::new(&l).panel] {
                let tiles = grid.tiles(&l, center);
                for y in 0..h {
                    for x in 0..w {
                        let p = (x, y).into();
                        let expected =
                            l.art.contains(p) && !l.header.contains(p) && !center.contains(p);
                        assert_eq!(
                            tiles.iter().filter(|r| r.contains(p)).count(),
                            usize::from(expected)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn decorations_leave_native_text_and_last_row_uncovered() {
        for w in 30..=200 {
            let l = Layout::new(Rect::new(0, 0, w, 32));
            for notice in [None, Some(3), Some(4)] {
                let mut holes: Vec<_> = l
                    .labels(&l.chrome(2, 0, None), notice, ratatui::style::Color::White)
                    .iter()
                    .map(|label| label.rect)
                    .collect();
                holes.push(l.input);
                holes.sort_by_key(|r| r.x);
                for rect in [l.header, l.field, l.bar] {
                    let tiles = strips(rect, &holes);
                    for y in rect.y..rect.bottom() {
                        assert!(y < 31);
                        for x in rect.x..rect.right() {
                            let count = tiles
                                .iter()
                                .chain(&holes)
                                .filter(|r| r.contains((x, y).into()))
                                .count();
                            assert_eq!(count, 1, "width {w}, cell {x},{y}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn search_mask_keeps_the_scene_in_the_rectangle_corners() {
        let grid = Grid {
            area: Rect::new(0, 0, 120, 40),
            cw: 14,
            ch: 27,
        };
        let scene = Scene::load(2).unwrap();
        let layout = Layout::new(grid.area);
        let width = grid.cw * layout.art.width as usize;
        let mut pixels = vec![1; width * grid.ch * layout.art.height as usize];
        let mut colors = shades(&scene.colors());
        let state = Controls {
            focused: true,
            hover: false,
            notice: None,
            tabs: 1,
            active: 0,
            help: None,
            page: false,
        };
        paint_search(&mut pixels, grid, &scene, &mut colors, 2, state);
        let at = |x: u16, y: u16| pixels[y as usize * grid.ch * width + x as usize * grid.cw];
        assert_eq!(at(layout.field.x, layout.field.y), 1);
        assert_eq!(at(layout.field.right() - 1, layout.field.y), 1);
        assert_eq!(at(layout.input.x + 2, layout.input.y + 1), 0);
    }

    #[test]
    fn encoder_selects_each_ink_and_handles_partial_bands() {
        let mut bytes = vec![];
        let mut pixels = vec![0; 28];
        pixels[0] = 1;
        pixels[4] = 1;
        pixels[27] = 1;
        encode(&mut bytes, &pixels, 4, 7, &[[0, 0, 0], [255, 0, 0]]);
        assert_eq!(
            bytes,
            b"\x1bP0;1;0q\"1;1;4;7#0;2;0;0;0#0!4~$#1;2;100;0;0#1B-#0!4@$#1???@\x1b\\"
        );
    }

    #[test]
    fn animation_and_density_are_independent_of_text_layout() {
        let scene = Scene::load(2).unwrap();
        let a = raster(&scene, 0, 1600, 800, 1);
        let b = raster(&scene, 0, 1600, 800, 2);
        assert!(a != b);
        assert!(b == raster(&scene, 150, 1600, 800, 2));
        let state = Controls {
            focused: true,
            hover: false,
            notice: None,
            tabs: 1,
            active: 0,
            help: None,
            page: false,
        };
        let mut renderer = Renderer::default();
        let grid = Grid {
            area: Rect::new(0, 0, 80, 24),
            cw: 10,
            ch: 20,
        };
        assert!(!renderer.draw(grid, &scene, 2, 0, 2, state).is_empty());
        assert!(renderer.draw(grid, &scene, 2, 0, 2, state).is_empty());
        let changed = Controls {
            focused: false,
            hover: false,
            notice: Some(3),
            ..state
        };
        assert!(!renderer.draw(grid, &scene, 2, 0, 2, changed).is_empty());
        assert!(!renderer.draw(grid, &scene, 2, 0, 2, state).is_empty());
        assert!(!renderer.draw(grid, &scene, 2, 15, 2, state).is_empty());
    }
}
