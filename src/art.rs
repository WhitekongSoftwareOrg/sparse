use flate2::read::GzDecoder;
use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use std::io::{self, Read};

pub const SCENES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/scenes.rs"));
pub const W: usize = 200;
pub const H: usize = 100;
const N: usize = W * H;
const FADE: usize = 10;

pub const DOTS: [char; 4] = [' ', '·', '•', '●'];
// Fixed thresholds keep fractional dot sizes stable while the scene moves.
pub const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

pub struct Scene {
    pub ground: Color,
    pub accent: [u8; 3],
    palette: Vec<[f32; 3]>,
    frames: Vec<u8>,
}
impl Scene {
    pub fn load(index: usize) -> io::Result<Self> {
        let mut data = Vec::new();
        GzDecoder::new(SCENES[index].1).read_to_end(&mut data)?;
        if data.len() < 768 + N * (2 * FADE + 1) || !(data.len() - 768).is_multiple_of(N) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Escena incompleta",
            ));
        }
        // The importer packs the palette index in the high six bits and
        // the original glyph in the low two. Slot 3 holds unmodified ink.
        let ground = Color::Rgb(data[0], data[1], data[2]);
        let palette: Vec<[f32; 3]> = data[..768]
            .chunks_exact(12)
            .map(|p| [p[9] as f32, p[10] as f32, p[11] as f32])
            .collect();
        let mut frames = data.split_off(768);
        for i in N..frames.len() {
            frames[i] ^= frames[i - N];
        }
        // Choose a stable highlight from visible inks. Ignore unused palette
        // entries and prefer a saturated light over a large area of shadow.
        let mut counts = [0u32; 64];
        for &code in &frames[..N] {
            counts[(code >> 2) as usize] += u32::from(code & 3);
        }
        let score = |i: usize| {
            let [r, g, b] = palette[i];
            let hi = r.max(g).max(b);
            let chroma = hi - r.min(g).min(b);
            (hi * 0.35 + chroma) * hi * (counts[i] as f32).powf(0.33)
        };
        let best = (0..64)
            .max_by(|&a, &b| score(a).total_cmp(&score(b)))
            .unwrap();
        let peak = palette[best].iter().copied().fold(1., f32::max);
        let accent = palette[best].map(|v| (95. + 155. * v / peak).round() as u8);
        Ok(Self {
            ground,
            accent,
            palette,
            frames,
        })
    }

    pub fn colors(&self) -> Vec<[u8; 3]> {
        let Color::Rgb(r, g, b) = self.ground else {
            unreachable!()
        };
        std::iter::once([r, g, b])
            .chain(self.palette.iter().map(|p| p.map(|v| v as u8)))
            .collect()
    }

    // Shared timing for both renderers.
    pub fn frames_at(&self, tick: usize) -> (&[u8], &[u8], f32) {
        // Crossfade the last second into the first to hide the loop boundary.
        let period = self.frames.len() / N - FADE;
        let t = tick % period;
        let fade = t.saturating_sub(period - FADE) as f32 / FADE as f32;
        let a = &self.frames[(t + FADE) * N..];
        let b = &self.frames[t.saturating_sub(period - FADE) * N..];
        (&a[..N], &b[..N], fade)
    }

    pub fn draw(&self, buf: &mut Buffer, area: Rect, tick: usize) {
        let (a, b, fade) = self.frames_at(tick);
        let xs = spans(W, area.width as usize);
        let ys = spans(H, area.height as usize);
        for (y, rows) in ys.iter().enumerate() {
            for (x, cols) in xs.iter().enumerate() {
                // Average coverage separately from ink. Empty space must
                // shrink a dot without darkening the original foreground.
                let mut size = 0.;
                let mut rgb = [0.; 3];
                let mut add = |code: u8, weight: f32| {
                    let amount = (code & 3) as f32 * weight;
                    size += amount;
                    let ink = self.palette[(code >> 2) as usize];
                    for c in 0..3 {
                        rgb[c] += ink[c] * amount;
                    }
                };
                for &(v, dy) in rows {
                    for &(u, dx) in cols {
                        let i = v * W + u;
                        add(a[i], dx * dy * (1. - fade));
                        if fade > 0. {
                            add(b[i], dx * dy * fade);
                        }
                    }
                }
                let threshold = (BAYER[y % 4][x % 4] as f32 + 0.5) / 16.;
                let dot = (size + threshold) as usize;
                let ink = if dot == 0 {
                    self.ground
                } else {
                    let [r, g, b] = rgb.map(|v| (v / size).round() as u8);
                    Color::Rgb(r, g, b)
                };
                buf[(area.x + x as u16, area.y + y as u16)]
                    .set_char(DOTS[dot])
                    .set_fg(ink)
                    .set_bg(self.ground);
            }
        }
    }
}

// Fraction of each source cell covered by a terminal column or row.
fn spans(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    (0..dst)
        .map(|i| {
            let (a, b) = (i * src, (i + 1) * src);
            (a / dst..b.div_ceil(dst))
                .map(|j| {
                    let overlap = b.min((j + 1) * dst) - a.max(j * dst);
                    (j, overlap as f32 / src as f32)
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_grid_preserves_each_glyph_and_ink() {
        let area = Rect::new(0, 0, W as u16, H as u16);
        for (index, (name, bytes)) in SCENES.iter().enumerate() {
            let scene = Scene::load(index).unwrap();
            let mut raw = Vec::new();
            GzDecoder::new(*bytes).read_to_end(&mut raw).unwrap();
            let mut buf = Buffer::empty(area);
            scene.draw(&mut buf, area, 0);
            for (i, cell) in buf.content.iter().enumerate() {
                let code = (0..=FADE).fold(0, |value, t| value ^ raw[768 + t * N + i]);
                let glyph = [" ", "·", "•", "●"][(code % 4) as usize];
                assert_eq!(cell.symbol(), glyph, "{name} at {i}");
                assert_eq!(cell.bg, Color::Rgb(raw[0], raw[1], raw[2]));
                if code != 0 {
                    let offset = (code as usize / 4) * 12 + 9;
                    assert_eq!(
                        cell.fg,
                        Color::Rgb(raw[offset], raw[offset + 1], raw[offset + 2]),
                        "{name} at {i}"
                    );
                }
            }
        }
    }

    #[test]
    fn entire_gallery_renders_and_loops() {
        assert_eq!(SCENES.len(), 34);
        assert!(SCENES.iter().any(|s| s.0 == "aurora fjord"));
        let area = Rect::new(0, 0, 81, 23);
        for (i, (name, _)) in SCENES.iter().enumerate() {
            let scene = Scene::load(i).unwrap();
            let mut first = Buffer::empty(area);
            scene.draw(&mut first, area, 0);
            let mut other = Buffer::empty(area);
            scene.draw(&mut other, area, 47);
            assert!(first != other, "{name}");
            scene.draw(&mut other, area, 149);
            scene.draw(&mut other, area, 150);
            assert!(first == other);
        }
    }
}
