use std::time::Duration;

use iced::widget::{Canvas, Space, column, container, progress_bar, row, text};
use iced::{Alignment, Border, Color, Element, Length};
use rustman_core::load::{LoadSummary, Metric, Profile, SecondStats, Threshold, ThresholdResult};

use super::chart::Chart;
use super::{counted, micros, past_runs, seconds, send, when};
use crate::message::{LoadMsg, Message, ReportFormat};
use crate::state::load::{LoadPhase, LoadState, ProfileKind};
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::{Surface, hairline};
use crate::ui::icons;
use crate::ui::theme::{
    ICON_LG, LINE_LG, RADIUS_PILL, ROW_HEIGHT, SPACE_2XL, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS,
    TEXT_LG, TEXT_MD, TEXT_SM, TEXT_XL, Tokens, UI_FONT_MEDIUM, line,
};

const CHART_HEIGHT: f32 = 150.0;
const PLAN_HEIGHT: f32 = 190.0;
const PLAN_SAMPLES: u16 = 120;
const PROGRESS: f32 = 4.0;
const FIGURES_PER_ROW: usize = 6;
const FIGURES_PER_NARROW_ROW: usize = 3;

struct Headline {
    words: &'static str,
    detail: String,
    mark: Option<(iced::widget::Text<'static>, Color)>,
}

fn planned(load: &LoadState) -> Duration {
    load.setup
        .as_ref()
        .map_or(Duration::ZERO, |setup| setup.profile.duration())
}

fn whole_seconds(load: &LoadState) -> &[SecondStats] {
    match load.series.as_slice() {
        [rest @ .., before, last] if last.second <= before.second => &load.series[..=rest.len()],
        all => all,
    }
}

fn plan_sentence(profile: &Profile) -> String {
    let lasting = seconds(u64::try_from(profile.duration().as_millis()).unwrap_or(u64::MAX));
    match profile {
        Profile::Constant { vus, .. } => {
            format!("{} for {lasting}", counted(u64::from(*vus), "user"))
        }
        Profile::Ramp { stages } => {
            let most = stages.iter().map(|stage| stage.vus).max().unwrap_or(0);
            format!("Up to {} over {lasting}", counted(u64::from(most), "user"))
        }
        Profile::Rate { rps, .. } => {
            format!(
                "{} a second for {lasting}",
                counted(u64::from(*rps), "request")
            )
        }
    }
}

fn describe(load: &LoadState, t: &'static Tokens) -> Headline {
    let status = &t.on_raised.status;
    match (load.phase, &load.summary) {
        (LoadPhase::Running, _) => Headline {
            words: "Running",
            detail: format!(
                "{} of {} s",
                load.series.last().map_or(0, |s| s.second),
                planned(load).as_secs()
            ),
            mark: None,
        },
        (LoadPhase::Finished, Some(summary)) => {
            let detail = format!(
                "{} in {}, started {}",
                counted(summary.requests, "request"),
                seconds(summary.duration_ms / 100 * 100),
                when(load.started_at)
            );
            let (words, mark) = if summary.stopped_early {
                (
                    "Stopped early",
                    Some((icons::alert_triangle(), status.warning)),
                )
            } else if summary.thresholds.is_empty() {
                ("Finished", None)
            } else if summary.passed() {
                ("Passed", Some((icons::check(), status.success)))
            } else {
                ("Failed", Some((icons::close(), status.error)))
            };
            Headline {
                words,
                detail,
                mark,
            }
        }
        _ => Headline {
            words: "Ready to run",
            detail: load.form.profile().map_or_else(
                |_| "Finish the fields on the left to see the plan".to_owned(),
                |profile| {
                    format!(
                        "{}, {}",
                        plan_sentence(&profile),
                        counted(load.requests.len() as u64, "saved request")
                    )
                },
            ),
            mark: None,
        },
    }
}

pub fn headline<'a>(load: &'a LoadState, t: &'static Tokens) -> Element<'a, Message> {
    let Headline {
        words,
        detail,
        mark,
    } = describe(load, t);
    let export = |label: &'static str, format| {
        button_on(t, Surface::Raised, label, Variant::Secondary, Size::Regular)
            .on_press(send(LoadMsg::ExportRequested(format)))
    };
    let exports = (load.summary.is_some() && !load.is_running()).then(|| {
        row![
            export("Save as HTML", ReportFormat::Html),
            export("Save as JSON", ReportFormat::Json),
        ]
        .spacing(SPACE_MD)
    });
    row![
        column![
            row![
                mark.map(|(icon, color)| icon.size(ICON_LG).color(color)),
                text(words)
                    .size(TEXT_XL)
                    .line_height(line(LINE_LG))
                    .font(UI_FONT_MEDIUM)
                    .color(t.text),
            ]
            .spacing(SPACE_MD)
            .align_y(Alignment::Center),
            text(detail).size(TEXT_SM).color(t.on_raised.text_muted),
        ]
        .spacing(SPACE_XS)
        .width(Length::Fill),
        exports,
    ]
    .spacing(SPACE_XL)
    .into()
}

fn progress<'a>(load: &LoadState, t: &'static Tokens) -> Option<Element<'a, Message>> {
    if !load.is_running() {
        return None;
    }
    let done = load.series.last().map_or(0.0, |s| s.second as f32);
    let bar = progress_bar(0.0..=planned(load).as_secs_f32().max(1.0), done)
        .girth(PROGRESS)
        .style(move |_| progress_bar::Style {
            background: t.on_raised.hover.into(),
            bar: t.accent.into(),
            border: Border {
                radius: RADIUS_PILL.into(),
                ..Border::default()
            },
        });
    Some(bar.into())
}

fn count_label(value: f32) -> String {
    if value >= 10.0 || value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

fn percent_label(value: f32) -> String {
    format!("{} %", count_label(value))
}

fn latency_label(ms: f32) -> String {
    if ms >= 1_000.0 {
        format!("{:.1} s", ms / 1_000.0)
    } else {
        format!("{ms:.0} ms")
    }
}

fn plan_chart<'a>(load: &LoadState, t: &'static Tokens) -> Option<Element<'a, Message>> {
    let profile = load.form.profile().ok()?;
    let span = profile.duration();
    let at = |sample: u16| {
        let part = f32::from(sample) / f32::from(PLAN_SAMPLES);
        let value = match &profile {
            Profile::Rate { rps, .. } => *rps,
            _ => profile.target_vus(span.mul_f32(part)),
        };
        (span.as_secs_f32() * part, value as f32)
    };
    let chart = Canvas::new(Chart {
        title: if load.form.kind == ProfileKind::Rate {
            "Planned requests per second"
        } else {
            "Planned users"
        },
        points: (0..=PLAN_SAMPLES).map(at).collect(),
        span: span.as_secs_f32(),
        live: false,
        show: count_label,
        line: t.accent,
        grid: t.on_raised.border,
        text: t.text,
        muted: t.on_raised.text_muted,
    })
    .width(Length::Fill)
    .height(PLAN_HEIGHT);
    Some(chart.into())
}

fn charts<'a>(load: &LoadState, t: &'static Tokens, narrow: bool) -> Element<'a, Message> {
    let stats = whole_seconds(load);
    let last = stats.last().map_or(0.0, |s| s.second as f32);
    let span = if load.is_running() {
        planned(load).as_secs_f32().max(last)
    } else {
        last
    };
    let make = |title, color, show, value: fn(&SecondStats) -> f32| -> Element<'a, Message> {
        Canvas::new(Chart {
            title,
            points: stats.iter().map(|s| (s.second as f32, value(s))).collect(),
            span,
            live: load.is_running(),
            show,
            line: color,
            grid: t.on_raised.border,
            text: t.text,
            muted: t.on_raised.text_muted,
        })
        .width(Length::Fill)
        .height(CHART_HEIGHT)
        .into()
    };
    let all = [
        make("Requests per second", t.accent, count_label, |s| {
            s.requests as f32
        }),
        make("p95 latency", t.accent, latency_label, |s| {
            s.p95_us as f32 / 1_000.0
        }),
        make("Errors", t.on_raised.status.error, percent_label, |s| {
            s.errors as f32 * 100.0 / s.requests.max(1) as f32
        }),
    ];
    if narrow {
        column(all).spacing(SPACE_XL).into()
    } else {
        row(all).spacing(SPACE_2XL).into()
    }
}

fn figures<'a>(
    t: &'static Tokens,
    now: &LoadSummary,
    then: Option<&LoadSummary>,
    narrow: bool,
) -> Element<'a, Message> {
    type Read = fn(&LoadSummary) -> String;
    let all: [(&'static str, Read); FIGURES_PER_ROW] = [
        ("Requests", |s| s.requests.to_string()),
        ("Per second", |s| format!("{:.1}", s.rps)),
        ("Failed", |s| {
            if s.errors == 0 {
                "0".to_owned()
            } else {
                format!("{} ({:.1} %)", s.errors, s.error_rate * 100.0)
            }
        }),
        ("p50", |s| micros(s.latency.p50_us)),
        ("p95", |s| micros(s.latency.p95_us)),
        ("p99", |s| micros(s.latency.p99_us)),
    ];
    let per_row = if narrow {
        FIGURES_PER_NARROW_ROW
    } else {
        FIGURES_PER_ROW
    };
    all.chunks(per_row)
        .fold(column![].spacing(SPACE_LG), |rows, chunk| {
            rows.push(
                chunk
                    .iter()
                    .fold(row![].spacing(SPACE_MD), |line, (label, read)| {
                        line.push(
                            column![
                                text(*label).size(TEXT_SM).color(t.on_raised.text_muted),
                                text(read(now))
                                    .size(TEXT_LG)
                                    .font(UI_FONT_MEDIUM)
                                    .color(t.text),
                                then.map(|then| {
                                    text(format!("was {}", read(then)))
                                        .size(TEXT_SM)
                                        .color(t.on_raised.text_muted)
                                }),
                            ]
                            .spacing(SPACE_XS)
                            .width(Length::Fill),
                        )
                    }),
            )
        })
        .into()
}

fn measured(result: &ThresholdResult) -> String {
    let value = result.actual;
    match Threshold::parse(&result.text).map(|threshold| threshold.metric) {
        Ok(Metric::ErrorRate | Metric::Checks) => format!("{value:.2} %"),
        Ok(Metric::Rps) => format!("{value:.1} a second"),
        Ok(_) => micros((value * 1_000.0).max(0.0) as u64),
        Err(_) => format!("{value:.2}"),
    }
}

fn verdicts<'a>(t: &'static Tokens, summary: &LoadSummary) -> Option<Element<'a, Message>> {
    if summary.thresholds.is_empty() {
        return None;
    }
    let rows = summary
        .thresholds
        .iter()
        .fold(row![].spacing(SPACE_2XL), |rows, result| {
            let (icon, color) = if result.passed {
                (icons::check(), t.on_raised.status.success)
            } else {
                (icons::close(), t.on_raised.status.error)
            };
            rows.push(
                row![
                    icon.size(TEXT_MD).color(color),
                    text(result.text.clone())
                        .size(TEXT_MD)
                        .font(UI_FONT_MEDIUM)
                        .color(t.text),
                    text(format!("measured {}", measured(result)))
                        .size(TEXT_MD)
                        .color(t.on_raised.text_muted),
                ]
                .spacing(SPACE_MD)
                .align_y(Alignment::Center),
            )
        });
    Some(rows.wrap().vertical_spacing(SPACE_MD).into())
}

fn cell<'a>(words: String, portion: u16, color: Color) -> Element<'a, Message> {
    text(words)
        .size(TEXT_SM)
        .color(color)
        .width(Length::FillPortion(portion))
        .into()
}

fn requests_table<'a>(t: &'static Tokens, summary: &LoadSummary) -> Option<Element<'a, Message>> {
    if summary.per_request.len() < 2 {
        return None;
    }
    let table_row = |cells: [String; 6], color: Color| {
        let [name, count, failed, p50, p95, p99] = cells;
        row![
            cell(name, 4, color),
            cell(count, 1, color),
            cell(failed, 1, color),
            cell(p50, 1, color),
            cell(p95, 1, color),
            cell(p99, 1, color),
        ]
        .spacing(SPACE_MD)
        .height(ROW_HEIGHT)
        .align_y(Alignment::Center)
    };
    let head = ["Request", "Count", "Failed", "p50", "p95", "p99"].map(str::to_owned);
    let rows = summary.per_request.iter().fold(
        column![table_row(head, t.on_raised.text_muted), hairline(t)],
        |rows, request| {
            rows.push(table_row(
                [
                    request.name.clone(),
                    request.requests.to_string(),
                    request.errors.to_string(),
                    micros(request.latency.p50_us),
                    micros(request.latency.p95_us),
                    micros(request.latency.p99_us),
                ],
                t.text,
            ))
        },
    );
    Some(rows.into())
}

pub fn body<'a>(load: &'a LoadState, t: &'static Tokens, narrow: bool) -> Element<'a, Message> {
    let content = match (&load.summary, load.is_running()) {
        (Some(summary), false) => {
            let then = load.compare.as_ref().map(|run| &run.summary);
            column![
                verdicts(t, summary),
                figures(t, summary, then, narrow),
                charts(load, t, narrow),
                requests_table(t, summary),
            ]
        }
        (_, true) => column![progress(load, t), charts(load, t, narrow)],
        (None, false) => column![plan_chart(load, t)],
    };
    container(
        content
            .push(past_runs::list(load, t))
            .push(Space::new())
            .spacing(SPACE_2XL),
    )
    .width(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(text: &str, actual: f64) -> ThresholdResult {
        ThresholdResult {
            text: text.to_owned(),
            actual,
            passed: true,
        }
    }

    #[test]
    fn a_measured_value_carries_its_unit() {
        assert_eq!(measured(&result("p95<500ms", 329.73)), "329.7 ms");
        assert_eq!(measured(&result("error_rate<1%", 0.5)), "0.50 %");
        assert_eq!(measured(&result("rps>20", 31.25)), "31.2 a second");
    }

    #[test]
    fn the_plan_reads_as_a_sentence() {
        let constant = Profile::Constant {
            vus: 1,
            duration_ms: 30_000,
        };
        assert_eq!(plan_sentence(&constant), "1 user for 30 s");
        let rate = Profile::Rate {
            rps: 50,
            duration_ms: 1_500,
            max_vus: 100,
        };
        assert_eq!(plan_sentence(&rate), "50 requests a second for 1.5 s");
    }

    #[test]
    fn labels_stay_short() {
        assert_eq!(latency_label(305.4), "305 ms");
        assert_eq!(latency_label(16_400.0), "16.4 s");
        assert_eq!(percent_label(0.0), "0 %");
        assert_eq!(count_label(2.5), "2.5");
    }
}
