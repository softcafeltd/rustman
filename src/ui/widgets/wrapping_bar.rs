//! A bar with something at each end: on one line while both fit, on a line
//! each when they don't, so neither end hides the other.

use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Background, Color, Element, Event, Length, Point, Rectangle, Size, Vector};

/// The bar's measures: each line's height, the space around and between the
/// ends, and the line along the bottom.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub line_height: f32,
    pub left: f32,
    pub right: f32,
    pub gap: f32,
    pub rule: f32,
    pub rule_color: Color,
}

pub fn wrapping_bar<'a, M: 'a>(
    start: impl Into<Element<'a, M>>,
    end: Option<Element<'a, M>>,
    frame: Frame,
) -> Element<'a, M> {
    Element::new(WrappingBar {
        ends: std::iter::once(start.into()).chain(end).collect(),
        frame,
    })
}

struct WrappingBar<'a, M> {
    ends: Vec<Element<'a, M>>,
    frame: Frame,
}

/// Where each end goes and how many lines that takes. A lone end, and the
/// first of two, starts at the left; the second sits at the right.
fn places(frame: Frame, width: f32, ends: &[Size]) -> (Vec<Point>, u8) {
    let inner = width - frame.left - frame.right;
    let total: f32 = ends.iter().map(|end| end.width).sum();
    let is_split = ends.len() > 1 && total + frame.gap > inner;
    let spots = ends.iter().enumerate().map(|(i, end)| {
        let line = if is_split && i > 0 { 1.0 } else { 0.0 };
        let x = if i == 0 {
            frame.left
        } else {
            (width - frame.right - end.width).max(frame.left)
        };
        let y = line * frame.line_height + (frame.line_height - end.height) / 2.0;
        Point::new(x, y)
    });
    (spots.collect(), if is_split { 2 } else { 1 })
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for WrappingBar<'_, M> {
    fn children(&self) -> Vec<Tree> {
        self.ends.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.ends);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let frame = self.frame;
        let width = limits.max().width;
        let inner = Size::new(
            (width - frame.left - frame.right).max(0.0),
            frame.line_height,
        );
        let nodes: Vec<layout::Node> = self
            .ends
            .iter_mut()
            .zip(&mut tree.children)
            .map(|(end, tree)| {
                end.as_widget_mut()
                    .layout(tree, renderer, &layout::Limits::new(Size::ZERO, inner))
            })
            .collect();
        let sizes: Vec<Size> = nodes.iter().map(layout::Node::size).collect();
        let (spots, lines) = places(frame, width, &sizes);
        layout::Node::with_children(
            Size::new(width, frame.line_height * f32::from(lines)),
            nodes
                .into_iter()
                .zip(spots)
                .map(|(node, spot)| node.move_to(spot))
                .collect(),
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((end, tree), layout) in self
            .ends
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            end.as_widget_mut()
                .operate(tree, layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        for ((end, tree), layout) in self
            .ends
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            end.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.ends
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((end, tree), layout)| {
                end.as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let bounds = layout.bounds();
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    y: bounds.y + bounds.height - self.frame.rule,
                    height: self.frame.rule,
                    ..bounds
                },
                ..renderer::Quad::default()
            },
            Background::Color(self.frame.rule_color),
        );
        for ((end, tree), layout) in self.ends.iter().zip(&tree.children).zip(layout.children()) {
            end.as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        overlay::from_children(
            &mut self.ends,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Frame = Frame {
        line_height: 32.0,
        left: 12.0,
        right: 8.0,
        gap: 16.0,
        rule: 1.0,
        rule_color: Color::BLACK,
    };

    #[test]
    fn both_ends_share_a_line_until_they_no_longer_fit() {
        let ends = [Size::new(300.0, 28.0), Size::new(100.0, 24.0)];
        let (spots, lines) = places(FRAME, 436.0, &ends);
        assert_eq!(lines, 1);
        assert_eq!(spots, [Point::new(12.0, 2.0), Point::new(328.0, 4.0)]);

        let (spots, lines) = places(FRAME, 435.0, &ends);
        assert_eq!(lines, 2);
        assert_eq!(spots, [Point::new(12.0, 2.0), Point::new(327.0, 36.0)]);
    }

    #[test]
    fn a_lone_end_keeps_one_line_however_wide_it_is() {
        let (spots, lines) = places(FRAME, 100.0, &[Size::new(300.0, 28.0)]);
        assert_eq!((spots, lines), (vec![Point::new(12.0, 2.0)], 1));
    }
}
