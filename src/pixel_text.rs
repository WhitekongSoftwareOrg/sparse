use fontdue::{Font, FontSettings};
use std::sync::OnceLock;

pub fn paint(
    pixels: &mut [u8],
    width: usize,
    text: &str,
    (x, baseline): (usize, usize),
    size: f32,
    advance: usize,
    palette_start: usize,
) {
    static FONT: OnceLock<Font> = OnceLock::new();
    let font = FONT.get_or_init(|| {
        Font::from_bytes(
            include_bytes!("../assets/fonts/LiberationMono-Regular.ttf") as &[u8],
            FontSettings::default(),
        )
        .expect("embedded font")
    });
    let height = pixels.len() / width;
    for (i, c) in text.chars().enumerate() {
        let (metrics, alpha) = font.rasterize(c, size);
        let left = (x + i * advance) as isize + metrics.xmin as isize;
        let top = baseline as isize - metrics.ymin as isize - metrics.height as isize;
        for (p, &a) in alpha.iter().enumerate() {
            let px = (left + (p % metrics.width) as isize) as usize;
            let py = (top + (p / metrics.width) as isize) as usize;
            if px < width && py < height && a >= 9 {
                pixels[py * width + px] = (palette_start + (a as usize + 8) / 17) as u8;
            }
        }
    }
}

pub fn ramp(colors: &mut Vec<[u8; 3]>, ink: [u8; 3]) -> usize {
    let bg = colors[0];
    let start = colors.len();
    colors.extend((0..=15).map(|k| {
        std::array::from_fn(|i| ((u16::from(bg[i]) * (15 - k) + u16::from(ink[i]) * k) / 15) as u8)
    }));
    start
}
