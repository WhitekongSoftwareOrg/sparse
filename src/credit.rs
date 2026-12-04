use crate::{
    art::{SCENES, Scene},
    sixel::Grid,
    ui::Layout,
};
use ratatui::{layout::Rect, prelude::*};

const URL: &str = "github.com/bas3line/ascii";

// Positions are in pixels for Sixel and in cells for the text fallback.
// The hit area is always expressed in terminal cells.
pub struct Credit {
    title: String,
    address: &'static str,
    title_x: usize,
    title_y: usize,
    link_x: usize,
    link_y: usize,
    advance: usize,
    pub hit: Rect,
}
impl Credit {
    pub fn new(area: Rect, index: usize, grid: Option<Grid>) -> Self {
        let layout = Layout::new(area);
        let (cw, ch) = grid.map_or((1, 1), |g| (g.cw, g.ch));
        let advance = if grid.is_some() {
            (cw * 2 / 3).min(ch / 2).max(1)
        } else {
            1
        };
        let end = (area.width as usize - 1) * cw;
        let name = SCENES[index].0;
        let mut title = format!("{}{}", name[..1].to_uppercase(), &name[1..]);
        let gap = 3 * advance;
        let available = layout.art.bottom().saturating_sub(layout.field.bottom());
        let fits = |s: &str| (title.len() + s.len()) * advance + gap <= end;
        let address = if !fits(URL) && available < 2 {
            "bas3line/ascii"
        } else {
            URL
        };
        let stacked = !fits(address) && available >= 2;
        let row = layout.art.bottom() - 1 - u16::from(available > 2);
        let link_y = row as usize * ch;
        let link_x = end - address.len() * advance;
        let title_end = if stacked {
            end
        } else if fits(address) {
            link_x - gap
        } else {
            link_x - advance
        };
        if title.len() * advance > title_end {
            title.truncate(title_end / advance);
        }
        let title_x = title_end - title.len() * advance;
        let title_y = link_y - usize::from(stacked) * ch;
        let start = (link_x / cw) as u16;
        let hit = Rect::new(start, row, area.width - 1 - start, 1);
        Self {
            title,
            address,
            title_x,
            title_y,
            link_x,
            link_y,
            advance,
            hit,
        }
    }

    pub fn text(&self, f: &mut Frame, scene: &Scene, hover: bool) {
        let accent = crate::ui::rgb(scene.accent);
        let link = if hover {
            self.address.fg(accent).underlined()
        } else {
            self.address.fg(Color::Rgb(170, 183, 196))
        };
        // Clear the surrounding dots so the credit stays legible on bright scenes.
        for (x, y, len) in [
            (self.title_x, self.title_y, self.title.len()),
            (self.link_x, self.link_y, self.address.len()),
        ] {
            let left = x.saturating_sub(1);
            let rect = Rect::new(left as u16, y as u16, (x + len + 1 - left) as u16, 1);
            f.render_widget(ratatui::widgets::Clear, rect);
            f.render_widget(ratatui::widgets::Block::default().bg(scene.ground), rect);
        }
        f.buffer_mut().set_string(
            self.title_x as u16,
            self.title_y as u16,
            &self.title,
            Style::new().fg(accent).bg(scene.ground),
        );
        f.render_widget(link.bg(scene.ground), self.hit);
    }

    pub fn paint(
        &self,
        pixels: &mut [u8],
        grid: Grid,
        colors: &mut Vec<[u8; 3]>,
        scene: &Scene,
        hover: bool,
    ) {
        // Foot has one native font size. Rasterize just the small attribution
        // with an embedded monospace face, leaving the editor and actions native.
        let w = grid.area.width as usize * grid.cw;
        let h = pixels.len() / w;
        let size = (self.advance as f32 / 0.6).min(grid.ch as f32 * 0.78);
        let baseline = (grid.ch as f32 * 0.5 + size * 0.31).round() as usize;
        let link = if hover { scene.accent } else { [182, 195, 208] };
        for (s, x, y, ink, underline) in [
            (
                self.title.as_str(),
                self.title_x,
                self.title_y,
                scene.accent,
                false,
            ),
            (self.address, self.link_x, self.link_y, link, hover),
        ] {
            let end = x + s.len() * self.advance;
            let base = crate::pixel_text::ramp(colors, ink);
            // Keep moving highlights clear of the lettering.
            for row in y..(y + grid.ch).min(h) {
                pixels[row * w + x.saturating_sub(self.advance)
                    ..row * w + (end + self.advance).min(w)]
                    .fill(0);
            }
            crate::pixel_text::paint(pixels, w, s, (x, y + baseline), size, self.advance, base);
            if underline {
                let row = y + (baseline + 2).min(grid.ch - 1);
                pixels[row * w + x..row * w + end].fill((base + 15) as u8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_address_is_a_target_on_the_artwork() {
        for (w, h) in [(30, 7), (30, 15), (80, 24), (182, 53)] {
            let area = Rect::new(0, 0, w, h);
            let layout = Layout::new(area);
            for grid in [
                None,
                Some(Grid {
                    area,
                    cw: 14,
                    ch: 27,
                }),
            ] {
                let cw = grid.map_or(1, |g| g.cw);
                let ch = grid.map_or(1, |g| g.ch);
                for i in 0..SCENES.len() {
                    let c = Credit::new(area, i, grid);
                    assert!(c.hit.y < layout.bar.y && c.hit.y >= layout.field.bottom());
                    assert!(c.title_y >= layout.field.bottom() as usize * ch);
                    assert!(
                        !c.hit
                            .contains(((c.title_x / cw) as u16, (c.title_y / ch) as u16).into())
                    );
                    assert_eq!(c.hit.right(), w - 1);
                    assert_eq!(c.hit.x as usize, c.link_x / cw);
                }
            }
        }
    }
}
