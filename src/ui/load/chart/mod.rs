use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme};

use crate::message::Message;
use crate::ui::theme::TEXT_CAPTION;

const PAD_LEFT: f32 = 4.0;
const PAD_TOP: f32 = 18.0;
const PAD_BOTTOM: f32 = 4.0;
const GRID_LINES: u8 = 3;

pub struct Chart {
    pub title: &'static str,
    pub values: Vec<f32>,
    pub unit: &'static str,
    pub line: Color,
    pub grid: Color,
    pub text: Color,
    pub muted: Color,
}

fn nice_ceiling(value: f32) -> f32 {
    if value <= 0.0 {
        return 1.0;
    }
    let magnitude = 10_f32.powf(value.log10().floor());
    let scaled = value / magnitude;
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .find(|s| scaled <= *s)
        .unwrap_or(10.0);
    step * magnitude
}

fn label(value: f32, unit: &str) -> String {
    if value >= 100.0 {
        format!("{value:.0} {unit}")
    } else if value >= 10.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.2} {unit}")
    }
}

impl canvas::Program<Message> for Chart {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let Size { width, height } = bounds.size();
        let plot_height = (height - PAD_TOP - PAD_BOTTOM).max(1.0);
        let plot_width = (width - PAD_LEFT * 2.0).max(1.0);
        let ceiling = nice_ceiling(self.values.iter().copied().fold(0.0, f32::max));

        for index in 0..=GRID_LINES {
            let y = PAD_TOP + plot_height * f32::from(index) / f32::from(GRID_LINES);
            let rule = Path::line(
                Point::new(PAD_LEFT, y),
                Point::new(PAD_LEFT + plot_width, y),
            );
            frame.stroke(
                &rule,
                Stroke::default().with_color(self.grid).with_width(1.0),
            );
        }

        if self.values.len() > 1 {
            let step = plot_width / (self.values.len() - 1) as f32;
            let at = |index: usize, value: f32| {
                Point::new(
                    PAD_LEFT + step * index as f32,
                    PAD_TOP + plot_height * (1.0 - (value / ceiling).clamp(0.0, 1.0)),
                )
            };
            let path = Path::new(|builder| {
                builder.move_to(at(0, self.values[0]));
                for (index, value) in self.values.iter().enumerate().skip(1) {
                    builder.line_to(at(index, *value));
                }
            });
            frame.stroke(
                &path,
                Stroke::default().with_color(self.line).with_width(2.0),
            );
        } else if let Some(value) = self.values.first() {
            let dot = Path::circle(
                Point::new(
                    PAD_LEFT,
                    PAD_TOP + plot_height * (1.0 - (value / ceiling).clamp(0.0, 1.0)),
                ),
                2.5,
            );
            frame.fill(&dot, self.line);
        }

        frame.fill_text(Text {
            content: self.title.to_owned(),
            position: Point::new(PAD_LEFT, 0.0),
            color: self.muted,
            size: Pixels(TEXT_CAPTION),
            ..Text::default()
        });
        let latest = self
            .values
            .last()
            .map_or_else(|| "–".to_owned(), |v| label(*v, self.unit));
        frame.fill_text(Text {
            content: latest,
            position: Point::new(width - PAD_LEFT, 0.0),
            color: self.text,
            size: Pixels(TEXT_CAPTION),
            align_x: iced::alignment::Horizontal::Right.into(),
            ..Text::default()
        });
        frame.fill_text(Text {
            content: label(ceiling, self.unit),
            position: Point::new(PAD_LEFT + 2.0, PAD_TOP + 1.0),
            color: self.muted,
            size: Pixels(TEXT_CAPTION),
            ..Text::default()
        });
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_tops_out_on_a_round_number() {
        assert!((nice_ceiling(0.0) - 1.0).abs() < f32::EPSILON);
        assert!((nice_ceiling(73.0) - 100.0).abs() < 1e-3);
        assert!((nice_ceiling(120.0) - 200.0).abs() < 1e-3);
        assert!((nice_ceiling(4.2) - 5.0).abs() < 1e-3);
        assert!((nice_ceiling(500.0) - 500.0).abs() < 1e-3);
    }

    #[test]
    fn labels_keep_two_significant_places() {
        assert_eq!(label(512.4, "ms"), "512 ms");
        assert_eq!(label(12.34, "ms"), "12.3 ms");
        assert_eq!(label(1.234, "%"), "1.23 %");
    }
}
