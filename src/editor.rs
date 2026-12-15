use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub struct Editor {
    text: String,
    cursor: usize,
}

impl Editor {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn replace(&mut self, text: &str) {
        self.text.clear();
        self.cursor = 0;
        self.insert(text);
    }

    pub fn insert(&mut self, s: &str) {
        let clean: String = s
            .chars()
            .map(|c| {
                if matches!(c, '\n' | '\r' | '\t') {
                    ' '
                } else {
                    c
                }
            })
            .filter(|c| !c.is_control())
            .collect();
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        // Inserting a combining character can join neighbouring graphemes.
        self.cursor = self
            .text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i >= self.cursor)
            .unwrap_or(self.text.len());
    }
    pub fn left(&mut self) {
        self.cursor = self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i);
    }
    pub fn right(&mut self) {
        self.cursor += self.text[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(0, str::len);
    }
    pub fn home(&mut self) {
        self.cursor = 0;
    }
    pub fn end(&mut self) {
        self.cursor = self.text.len();
    }
    pub fn backspace(&mut self) {
        let end = self.cursor;
        self.left();
        self.text.drain(self.cursor..end);
    }
    pub fn delete(&mut self) {
        let start = self.cursor;
        self.right();
        self.text.drain(start..self.cursor);
        self.cursor = start;
    }
    pub fn clear_left(&mut self) {
        self.text.drain(..self.cursor);
        self.cursor = 0;
    }

    fn viewport(&self, width: u16) -> (usize, u16) {
        let (mut start, mut col) = (self.cursor, 0);
        for (i, g) in self.text[..self.cursor].grapheme_indices(true).rev() {
            let w = g.width() as u16;
            if col + w >= width {
                break;
            }
            start = i;
            col += w;
        }
        (start, col)
    }
    pub fn view(&self, width: u16) -> (&str, u16) {
        let (start, col) = self.viewport(width);
        (&self.text[start..], col)
    }
    pub fn click(&mut self, width: u16, mut offset: u16) {
        let (start, _) = self.viewport(width);
        self.cursor = start;
        for g in self.text[start..].graphemes(true) {
            let w = g.width() as u16;
            if w > offset {
                break;
            }
            offset -= w;
            self.cursor += g.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_by_display_column() {
        let mut e = Editor::default();
        e.insert("a界e\u{301}!");
        assert_eq!(e.view(4), ("e\u{301}!", 2));
        e.click(10, 3);
        e.delete();
        e.insert("ñ");
        assert_eq!(e.view(10), ("a界ñ!", 4));
        e.backspace();
        assert_eq!(e.view(10), ("a界!", 3));
    }
    #[test]
    fn paste_is_one_line_without_escape_codes() {
        let mut e = Editor::default();
        e.insert("sí\nhola\x1b");
        assert_eq!(e.view(20), ("sí hola", 7));
    }
}
