use crate::{art::DOTS, browser::Viewport, sixel::Grid};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ratatui::{Frame as TerminalFrame, layout::Rect, style::Color};
use std::io::{self, Cursor};
use std::sync::Arc;

pub struct Frame {
    width: usize,
    height: usize,
    light: bool,
    luminance: Vec<u8>,
}

impl Viewport {
    pub fn from_body(body: Rect, grid: Option<Grid>) -> Option<Self> {
        if body.width == 0 || body.height == 0 {
            return None;
        }
        let (cw, ch) = grid.map_or((10, 20), |grid| (grid.cw, grid.ch));
        Some(Self {
            width: (body.width as usize * cw).clamp(320, 1800),
            height: (body.height as usize * ch).clamp(160, 1050),
        })
    }

    pub fn point(self, body: Rect, x: u16, y: u16) -> (usize, usize) {
        (
            (2 * (x - body.x) as usize + 1) * self.width / (2 * body.width as usize),
            (2 * (y - body.y) as usize + 1) * self.height / (2 * body.height as usize),
        )
    }
}

impl Frame {
    pub fn decode(encoded: &str) -> io::Result<Self> {
        let data = STANDARD.decode(encoded).map_err(io::Error::other)?;
        let mut decoder = png::Decoder::new(Cursor::new(data));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(io::Error::other)?;
        let mut image = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut image).map_err(io::Error::other)?;
        let luminance = image[..info.buffer_size()]
            .chunks_exact(info.color_type.samples())
            .map(|pixel| {
                if pixel.len() >= 3 {
                    ((pixel[0] as u16 * 54 + pixel[1] as u16 * 183 + pixel[2] as u16 * 19) / 256)
                        as u8
                } else {
                    pixel[0]
                }
            })
            .collect::<Vec<_>>();
        let mut samples = luminance.iter().step_by(97).copied().collect::<Vec<_>>();
        samples.sort_unstable();
        let light = samples.get(samples.len() / 2).copied().unwrap_or(0) > 144;
        Ok(Self {
            width: info.width as usize,
            height: info.height as usize,
            light,
            luminance,
        })
    }

    fn ink(&self, x: usize, y: usize) -> u8 {
        let v = self.luminance[y * self.width + x];
        if self.light { 255 - v } else { v }
    }

    pub fn shades(&self, width: usize, height: usize) -> Vec<u8> {
        let mut pixels = vec![0; width * height];
        for y in 0..height {
            for x in 0..width {
                let ink = self.ink(x * self.width / width, y * self.height / height) as usize;
                // Keep near-white lettering crisp. Shade midtones as a fine dot pattern.
                let shade = 31 * ink / 255;
                pixels[y * width + x] = if shade > 0 && shade < 28 && (x + y).is_multiple_of(2) {
                    shade.saturating_sub(2) as u8
                } else {
                    shade as u8
                };
            }
        }
        pixels
    }

    pub fn draw_text(&self, f: &mut TerminalFrame, body: Rect, fg: Color, bg: Color) {
        for row in 0..body.height {
            for col in 0..body.width {
                let x = col as usize * self.width / body.width as usize;
                let y = row as usize * self.height / body.height as usize;
                let right = ((col as usize + 1) * self.width / body.width as usize).max(x + 1);
                let bottom = ((row as usize + 1) * self.height / body.height as usize).max(y + 1);
                let mut sum = 0u32;
                for sy in y..bottom {
                    for sx in x..right {
                        sum += u32::from(self.ink(sx, sy));
                    }
                }
                let mean = sum / ((right - x) * (bottom - y)) as u32;
                let level = ((mean * 5 + 55) / 255).min(3) as usize;
                f.buffer_mut()[(body.x + col, body.y + row)]
                    .set_char(DOTS[level])
                    .set_fg(fg)
                    .set_bg(bg);
            }
        }
    }
}

struct PaintedFrame {
    frame: Arc<Frame>,
    grid: Grid,
    body: Rect,
    ground: [u8; 3],
    accent: [u8; 3],
}
#[derive(Default)]
pub struct Painter {
    last: Option<PaintedFrame>,
}
impl Painter {
    pub fn paint(
        &mut self,
        frame: &Arc<Frame>,
        grid: Grid,
        body: Rect,
        ground: [u8; 3],
        accent: [u8; 3],
    ) -> Vec<u8> {
        if self.last.as_ref().is_some_and(|last| {
            Arc::ptr_eq(&last.frame, frame)
                && last.grid == grid
                && last.body == body
                && last.ground == ground
                && last.accent == accent
        }) {
            return vec![];
        }
        self.last = Some(PaintedFrame {
            frame: frame.clone(),
            grid,
            body,
            ground,
            accent,
        });
        let (width, height) = (
            body.width as usize * grid.cw,
            body.height as usize * grid.ch,
        );
        if width == 0 || height == 0 {
            return vec![];
        }
        let pixels = frame.shades(width, height);
        let palette = (0..=31)
            .map(|k| {
                std::array::from_fn(|i| {
                    ((ground[i] as usize * (31 - k) + accent[i] as usize * k) / 31) as u8
                })
            })
            .collect::<Vec<_>>();
        crate::sixel::paint_web(grid, body, &pixels, &palette)
    }
}
