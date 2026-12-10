//! Frame pacing: FPS cap, tick intervals and a pausable playback clock.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// The user's frame-rate cap. `Source` follows the source and the display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FpsCap {
    #[default]
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "15")]
    Fps15,
    #[serde(rename = "24")]
    Fps24,
    #[serde(rename = "30")]
    Fps30,
    #[serde(rename = "60")]
    Fps60,
}

impl FpsCap {
    pub fn fps(self) -> Option<u32> {
        match self {
            FpsCap::Source => None,
            FpsCap::Fps15 => Some(15),
            FpsCap::Fps24 => Some(24),
            FpsCap::Fps30 => Some(30),
            FpsCap::Fps60 => Some(60),
        }
    }
}

/// Time between video ticks: the lower of the cap and the display refresh.
/// A refresh rate below 2 Hz is unknown and counts as 60.
pub fn video_tick_interval(cap: FpsCap, refresh_hz: u32) -> Duration {
    let refresh = if refresh_hz >= 2 { refresh_hz } else { 60 };
    let rate = cap.fps().map_or(refresh, |fps| fps.min(refresh));
    Duration::from_nanos(1_000_000_000 / u64::from(rate))
}

/// Shortest allowed time between two presented frames; zero means no cap.
pub fn min_frame_gap(cap: FpsCap) -> Duration {
    cap.fps().map_or(Duration::ZERO, |fps| Duration::from_nanos(1_000_000_000 / u64::from(fps)))
}

/// Playback time at which to show the next GIF frame: when it is due, but not sooner than
/// the cap allows after the last present.
pub fn gif_wake_after(next_due: Duration, last_present: Duration, cap: FpsCap) -> Duration {
    next_due.max(last_present + min_frame_gap(cap))
}

/// Playback time that only advances while running.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlaybackClock {
    accumulated: Duration,
    running_since: Option<Instant>,
}

impl PlaybackClock {
    /// A stopped clock at zero.
    pub fn new() -> PlaybackClock {
        PlaybackClock::default()
    }

    pub fn resume(&mut self, now: Instant) {
        if self.running_since.is_none() {
            self.running_since = Some(now);
        }
    }

    pub fn pause(&mut self, now: Instant) {
        if let Some(since) = self.running_since.take() {
            self.accumulated += now.saturating_duration_since(since);
        }
    }

    /// Back to zero, running or stopped.
    pub fn reset(&mut self, now: Instant, running: bool) {
        self.accumulated = Duration::ZERO;
        self.running_since = running.then_some(now);
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        self.accumulated + self.running_since.map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn source_rate_follows_display_refresh() {
        assert_eq!(video_tick_interval(FpsCap::Source, 60), Duration::from_nanos(16_666_666));
        assert_eq!(video_tick_interval(FpsCap::Source, 120), Duration::from_nanos(8_333_333));
    }

    #[test]
    fn cap_below_refresh_wins() {
        assert_eq!(video_tick_interval(FpsCap::Fps30, 120), Duration::from_nanos(33_333_333));
    }

    #[test]
    fn refresh_below_cap_wins() {
        assert_eq!(video_tick_interval(FpsCap::Fps60, 48), Duration::from_nanos(20_833_333));
    }

    #[test]
    fn unknown_refresh_counts_as_60() {
        for hz in [0, 1] {
            assert_eq!(video_tick_interval(FpsCap::Source, hz), Duration::from_nanos(16_666_666));
        }
    }

    #[test]
    fn min_gap_is_zero_for_source_rate() {
        assert_eq!(min_frame_gap(FpsCap::Source), Duration::ZERO);
        assert_eq!(min_frame_gap(FpsCap::Fps15), Duration::from_nanos(66_666_666));
    }

    #[test]
    fn gif_wake_respects_frame_delay_and_cap() {
        assert_eq!(gif_wake_after(ms(20), ms(0), FpsCap::Source), ms(20));
        assert_eq!(gif_wake_after(ms(20), ms(0), FpsCap::Fps15), Duration::from_nanos(66_666_666));
        assert_eq!(gif_wake_after(ms(500), ms(0), FpsCap::Fps15), ms(500));
    }

    #[test]
    fn clock_stops_while_paused() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new();
        assert_eq!(c.elapsed(t0), Duration::ZERO);
        c.resume(t0);
        c.pause(t0 + ms(500));
        assert_eq!(c.elapsed(t0 + ms(5000)), ms(500));
        c.resume(t0 + ms(6000));
        assert_eq!(c.elapsed(t0 + ms(6250)), ms(750));
    }
}
