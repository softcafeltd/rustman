use std::rc::Rc;

use iced::{Color, Rectangle};

use super::{CodeEditor, measure_char_width};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decoration {
    pub start_col: usize,
    pub end_col: usize,
    pub color: Color,
}

pub type Decorator = Rc<dyn Fn(&str) -> Vec<Decoration>>;

impl CodeEditor {
    pub fn set_decorator(&self, decorator: Option<Decorator>, revision: u64) {
        let had_decorator = self.decorator.borrow().is_some();
        if self.decoration_revision.get() == revision && had_decorator == decorator.is_some() {
            return;
        }
        *self.decorator.borrow_mut() = decorator;
        self.decoration_revision.set(revision);
        self.content_cache.clear();
    }

    pub fn line_text(&self, line: usize) -> Option<&str> {
        (line < self.buffer.line_count()).then(|| self.buffer.line(line))
    }

    pub fn position_under(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        if x < self.gutter_width() {
            return None;
        }
        let index = self.visual_index_at(y + self.viewport_scroll)?;
        let lines = self.visual_lines_cached(self.viewport_width);
        let visual = lines.get(index)?;
        let x_in_text = x - self.text_start_x() + self.horizontal_scroll_offset;
        if x_in_text < 0.0 {
            return None;
        }
        let mut reached = 0.0;
        let text = self.buffer.line(visual.logical_line);
        let visible = text.chars().skip(visual.start_col).take(visual.end_col - visual.start_col);
        for (offset, c) in visible.enumerate() {
            reached += measure_char_width(c, self.full_char_width(), self.char_width());
            if x_in_text < reached {
                return Some((visual.logical_line, visual.start_col + offset));
            }
        }
        None
    }

    pub fn span_rect(&self, line: usize, start_col: usize, end_col: usize) -> Option<Rectangle> {
        let lines = self.visual_lines_cached(self.viewport_width);
        let (index, visual) = lines.iter().enumerate().find(|(_, v)| {
            v.logical_line == line && start_col >= v.start_col && start_col < v.end_col.max(v.start_col + 1)
        })?;
        let text = self.buffer.line(line);
        let end = end_col.min(visual.end_col.max(start_col + 1));
        Some(Rectangle {
            x: self.text_start_x() - self.horizontal_scroll_offset + self.columns_width(text, visual.start_col, start_col),
            y: self.line_top(index) - self.viewport_scroll,
            width: self.columns_width(text, start_col, end).max(1.0),
            height: self.line_height,
        })
    }

    fn columns_width(&self, text: &str, from: usize, to: usize) -> f32 {
        text.chars()
            .skip(from)
            .take(to.saturating_sub(from))
            .map(|c| measure_char_width(c, self.full_char_width(), self.char_width()))
            .sum()
    }

    pub(super) fn decorations_for(&self, logical_line: usize) -> Vec<Decoration> {
        match self.decorator.borrow().as_ref() {
            Some(decorator) => decorator(self.buffer.line(logical_line)),
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> CodeEditor {
        CodeEditor::new("ab {{x}}\nsecond", "txt")
    }

    #[test]
    fn a_point_maps_to_the_character_under_it_and_not_past_the_line() {
        let editor = editor();
        let left = editor.text_start_x();
        let width = editor.char_width();
        let first_line = editor.line_top(0) + 1.0;
        assert_eq!(editor.position_under(left + width * 0.5, first_line), Some((0, 0)));
        assert_eq!(editor.position_under(left + width * 3.5, first_line), Some((0, 3)));
        assert_eq!(editor.position_under(left + width * 20.0, first_line), None, "past the end");
        assert_eq!(editor.position_under(1.0, first_line), None, "gutter");
        assert_eq!(editor.position_under(left + width * 0.5, editor.line_top(1) + 1.0), Some((1, 0)));
        assert_eq!(editor.position_under(left + width * 0.5, editor.line_top(5)), None, "below the text");
    }

    #[test]
    fn a_span_rect_covers_its_columns_on_the_visible_line() {
        let editor = editor();
        let width = editor.char_width();
        let rect = editor.span_rect(0, 3, 8).expect("the span is on line 0");
        assert!((rect.x - (editor.text_start_x() + width * 3.0)).abs() < 0.01);
        assert!((rect.width - width * 5.0).abs() < 0.01);
        assert!((rect.y - editor.line_top(0)).abs() < 0.01);
        assert!(editor.span_rect(9, 0, 1).is_none());
    }

    #[test]
    fn the_decorator_is_replaced_only_when_its_revision_changes() {
        let editor = editor();
        let first: Decorator = Rc::new(|_| Vec::new());
        editor.set_decorator(Some(first.clone()), 7);
        let second: Decorator = Rc::new(|_| vec![Decoration { start_col: 0, end_col: 1, color: Color::BLACK }]);
        editor.set_decorator(Some(second), 7);
        assert!(Rc::ptr_eq(editor.decorator.borrow().as_ref().unwrap(), &first));
        let third: Decorator = Rc::new(|_| Vec::new());
        editor.set_decorator(Some(third.clone()), 8);
        assert!(Rc::ptr_eq(editor.decorator.borrow().as_ref().unwrap(), &third));
    }
}
