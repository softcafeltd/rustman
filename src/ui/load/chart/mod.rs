use iced::mouse;
use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Event, Pixels, Point, Rectangle, Renderer, Size, Theme};

use crate::message::Message;
use crate::ui::theme::{TEXT_CAPTION, TEXT_SM};

const PAD_TOP: f32 = 26.0;
const PAD_BOTTOM: f32 = 18.0;
const GRID_LINES: u8 = 2;
const WASH: f32 = 0.10;
const HEADROOM: f32 = 1.1;
const SPIKE: f32 = 4.0;
const FEWEST_TO_JUDGE_A_SPIKE: usize = 5;

pub struct Chart {
    pub title: &'static str,
    pub points: Vec<(f32, f32)>,
    pub span: f32,
    pub live: bool,
    pub show: fn(f32) -> String,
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

fn ceiling_of(points: &[(f32, f32)]) -> f32 {
    let mut values: Vec<f32> = points.iter().map(|(_, value)| *value).collect();
    values.sort_by(f32::total_cmp);
    let highest = values.last().copied().unwrap_or(0.0);
    let usual = values
        .get(values.len().saturating_sub(1) * 9 / 10)
        .copied()
        .unwrap_or(0.0);
    let has_spike =
        values.len() >= FEWEST_TO_JUDGE_A_SPIKE && usual > 0.0 && highest > usual * SPIKE;
    nice_ceiling(if has_spike { usual } else { highest } * HEADROOM)
}

impl Chart {
    fn caption(&self, hovered: Option<usize>) -> String {
        if let Some((second, value)) = hovered.and_then(|index| self.points.get(index)) {
            return format!("{} at {second:.0} s", (self.show)(*value));
        }
        if self.live {
            return self
                .points
                .last()
                .map_or_else(String::new, |(_, value)| (self.show)(*value));
        }
        let Some((second, value)) = self.points.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            return String::new();
        };
        if *value > ceiling_of(&self.points) {
            format!("peak {} at {second:.0} s, off scale", (self.show)(*value))
        } else {
            format!("peak {}", (self.show)(*value))
        }
    }

    fn x_of(&self, second: f32, width: f32) -> f32 {
        width * (second / self.span.max(1.0)).clamp(0.0, 1.0)
    }

    fn nearest(&self, x: f32, width: f32) -> Option<usize> {
        let distance = |index: &usize| (self.x_of(self.points[*index].0, width) - x).abs();
        (0..self.points.len()).min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }
}

impl canvas::Program<Message> for Chart {
    type State = Option<usize>;

    fn update(
        &self,
        hovered: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if !matches!(event, Event::Mouse(_)) {
            return None;
        }
        let now = cursor
            .position_in(bounds)
            .and_then(|at| self.nearest(at.x, bounds.width));
        (*hovered != now).then(|| {
            *hovered = now;
            Action::request_redraw()
        })
    }

    fn draw(
        &self,
        hovered: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let Size { width, height } = bounds.size();
        let floor = height - PAD_BOTTOM;
        let plot_height = (floor - PAD_TOP).max(1.0);
        let ceiling = ceiling_of(&self.points);
        let rule = Stroke::default().with_color(self.grid).with_width(1.0);

        for index in 0..=GRID_LINES {
            let y = PAD_TOP + plot_height * f32::from(index) / f32::from(GRID_LINES);
            frame.stroke(&Path::line(Point::new(0.0, y), Point::new(width, y)), rule);
        }

        let places: Vec<Point> = self
            .points
            .iter()
            .map(|(second, value)| {
                Point::new(
                    self.x_of(*second, width),
                    floor - plot_height * (value / ceiling).clamp(0.0, 1.0),
                )
            })
            .collect();
        if let [first, .., last] = places.as_slice() {
            let trace = |builder: &mut canvas::path::Builder| {
                for place in &places[1..] {
                    builder.line_to(*place);
                }
            };
            let wash = Path::new(|builder| {
                builder.move_to(Point::new(first.x, floor));
                builder.line_to(*first);
                trace(builder);
                builder.line_to(Point::new(last.x, floor));
                builder.close();
            });
            frame.fill(
                &wash,
                Color {
                    a: WASH,
                    ..self.line
                },
            );
            let path = Path::new(|builder| {
                builder.move_to(*first);
                trace(builder);
            });
            frame.stroke(
                &path,
                Stroke::default()
                    .with_color(self.line)
                    .with_width(2.0)
                    .with_line_join(canvas::LineJoin::Round),
            );
        } else if let [only] = places.as_slice() {
            frame.fill(&Path::circle(*only, 3.0), self.line);
        }

        if let Some(place) = hovered.and_then(|index| places.get(index)) {
            frame.stroke(
                &Path::line(Point::new(place.x, PAD_TOP), Point::new(place.x, floor)),
                Stroke::default().with_color(self.muted).with_width(1.0),
            );
            frame.fill(&Path::circle(*place, 4.0), self.line);
        }

        let mut write = |content: String, x: f32, y: f32, color: Color, size: f32| {
            let align_x = if x > 0.0 {
                iced::alignment::Horizontal::Right
            } else {
                iced::alignment::Horizontal::Left
            };
            frame.fill_text(Text {
                content,
                position: Point::new(x, y),
                color,
                size: Pixels(size),
                align_x: align_x.into(),
                ..Text::default()
            });
        };
        write(self.title.to_owned(), 0.0, 0.0, self.muted, TEXT_SM);
        write(self.caption(*hovered), width, 0.0, self.text, TEXT_SM);
        write(
            (self.show)(ceiling),
            width,
            PAD_TOP + 2.0,
            self.muted,
            TEXT_CAPTION,
        );
        write("0 s".to_owned(), 0.0, floor + 4.0, self.muted, TEXT_CAPTION);
        write(
            format!("{:.0} s", self.span),
            width,
            floor + 4.0,
            self.muted,
            TEXT_CAPTION,
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(values: &[f32], live: bool) -> Chart {
        Chart {
            title: "",
            points: values
                .iter()
                .enumerate()
                .map(|(index, value)| (index as f32 + 1.0, *value))
                .collect(),
            span: values.len() as f32,
            live,
            show: |value| format!("{value:.0}"),
            line: Color::BLACK,
            grid: Color::BLACK,
            text: Color::BLACK,
            muted: Color::BLACK,
        }
    }

    #[test]
    fn the_scale_tops_out_on_a_round_number() {
        assert!((nice_ceiling(0.0) - 1.0).abs() < f32::EPSILON);
        assert!((nice_ceiling(73.0) - 100.0).abs() < 1e-3);
        assert!((nice_ceiling(120.0) - 200.0).abs() < 1e-3);
        assert!((nice_ceiling(4.2) - 5.0).abs() < 1e-3);
        assert!((nice_ceiling(500.0) - 500.0).abs() < 1e-3);
    }

    #[test]
    fn one_spike_leaves_the_scale_to_the_rest_and_is_named() {
        let mut values = vec![300.0; 20];
        values[0] = 16_000.0;
        let spiky = chart(&values, false);
        assert!((ceiling_of(&spiky.points) - 500.0).abs() < 1e-3);
        assert_eq!(spiky.caption(None), "peak 16000 at 1 s, off scale");
        let steady = chart(&[280.0, 300.0, 310.0, 290.0, 305.0], false);
        assert_eq!(steady.caption(None), "peak 310");
        assert_eq!(chart(&[], false).caption(None), "");
    }

    #[test]
    fn the_caption_follows_the_run_and_then_the_pointer() {
        let running = chart(&[1.0, 9.0, 4.0], true);
        assert_eq!(running.caption(None), "4");
        assert_eq!(running.caption(Some(1)), "9 at 2 s");
        assert_eq!(running.nearest(0.0, 300.0), Some(0));
        assert_eq!(running.nearest(290.0, 300.0), Some(2));
    }
}
