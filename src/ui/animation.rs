use std::time::Duration;

use iced::time::Instant;

pub fn ease_out_cubic(t: f32) -> f32 {
    let inverse = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inverse * inverse * inverse
}

pub fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

pub fn progress(start: Instant, duration: Duration, now: Instant) -> f32 {
    if duration.is_zero() {
        return 1.0;
    }
    let elapsed = now.saturating_duration_since(start);
    (elapsed.as_secs_f32() / duration.as_secs_f32()).min(1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub start: Instant,
    pub duration: Duration,
}

impl Tween {
    pub fn new(from: f32, to: f32, start: Instant, duration: Duration) -> Self {
        Self {
            from,
            to,
            start,
            duration,
        }
    }

    pub fn value(&self, now: Instant) -> f32 {
        lerp(
            self.from,
            self.to,
            ease_out_cubic(progress(self.start, self.duration, now)),
        )
    }

    pub fn done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.duration
    }
}

pub const HOVER_FADE: Duration = Duration::from_millis(140);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Fade {
    on: bool,
    tween: Option<Tween>,
}

impl Fade {
    pub fn set(&mut self, on: bool, now: Instant) -> bool {
        if on == self.on {
            return false;
        }
        let from = self.level(now);
        self.on = on;
        self.tween = Some(Tween::new(
            from,
            if on { 1.0 } else { 0.0 },
            now,
            HOVER_FADE,
        ));
        true
    }

    pub fn level(&self, now: Instant) -> f32 {
        match self.tween {
            Some(tween) => tween.value(now),
            None if self.on => 1.0,
            None => 0.0,
        }
    }

    pub fn running(&self, now: Instant) -> bool {
        self.tween.is_some_and(|tween| !tween.done(now))
    }
}

pub fn mix(a: iced::Color, b: iced::Color, t: f32) -> iced::Color {
    iced::Color {
        r: lerp(a.r, b.r, t),
        g: lerp(a.g, b.g, t),
        b: lerp(a.b, b.b, t),
        a: lerp(a.a, b.a, t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn easing_hits_both_ends_and_clamps() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(-1.0), 0.0);
        assert_eq!(ease_out_cubic(2.0), 1.0);
        assert!(
            ease_out_cubic(0.5) > 0.5,
            "ease-out is ahead of linear midway"
        );
    }

    #[test]
    fn tween_runs_from_start_to_end_then_reports_done() {
        let start = Instant::now();
        let tween = Tween::new(10.0, 20.0, start, 200 * MS);
        assert_eq!(tween.value(start), 10.0);
        assert!(!tween.done(start + 199 * MS));
        assert!(tween.done(start + 200 * MS));
        assert_eq!(tween.value(start + 500 * MS), 20.0);
        let mid = tween.value(start + 100 * MS);
        assert!(mid > 15.0 && mid < 20.0, "eased midpoint {mid}");
    }

    #[test]
    fn a_fade_eases_toward_its_target_and_reverses_from_where_it_is() {
        let now = Instant::now();
        let mut fade = Fade::default();
        assert_eq!(fade.level(now), 0.0);
        assert!(!fade.set(false, now), "already off");
        assert!(fade.set(true, now));
        assert!(fade.running(now));
        assert_eq!(fade.level(now + HOVER_FADE), 1.0);
        let mid = now + HOVER_FADE / 2;
        let level = fade.level(mid);
        fade.set(false, mid);
        assert_eq!(fade.level(mid), level);
        assert_eq!(fade.level(mid + HOVER_FADE), 0.0);
        assert!(!fade.running(mid + HOVER_FADE));
    }

    #[test]
    fn a_zero_length_tween_is_already_there() {
        let start = Instant::now();
        let tween = Tween::new(0.0, 1.0, start, Duration::ZERO);
        assert!(tween.done(start));
        assert_eq!(tween.value(start), 1.0);
    }
}
