//! Pause state: one manual pause plus automatic conditions, each gated by its tray toggle.

/// A condition the app detects by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoReason {
    Fullscreen,
    Covered,
    Locked,
    OnBattery,
}

/// Why playback is paused, in priority order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    Manual,
    Locked,
    Fullscreen,
    Covered,
    OnBattery,
}

/// The tray toggles for the automatic conditions. Locked has no toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PauseToggles {
    pub fullscreen: bool,
    pub covered: bool,
    pub battery: bool,
}

/// The manual pause, the active automatic conditions and the toggles that gate them.
#[derive(Clone, Debug)]
pub struct PauseState {
    toggles: PauseToggles,
    manual: bool,
    fullscreen: bool,
    covered: bool,
    locked: bool,
    on_battery: bool,
}

impl PauseState {
    pub fn new(toggles: PauseToggles) -> Self {
        PauseState {
            toggles,
            manual: false,
            fullscreen: false,
            covered: false,
            locked: false,
            on_battery: false,
        }
    }

    pub fn set_manual(&mut self, paused: bool) {
        self.manual = paused;
    }

    pub fn is_manual(&self) -> bool {
        self.manual
    }

    pub fn set_condition(&mut self, reason: AutoReason, active: bool) {
        match reason {
            AutoReason::Fullscreen => self.fullscreen = active,
            AutoReason::Covered => self.covered = active,
            AutoReason::Locked => self.locked = active,
            AutoReason::OnBattery => self.on_battery = active,
        }
    }

    pub fn set_toggles(&mut self, toggles: PauseToggles) {
        self.toggles = toggles;
    }

    /// The highest-priority reason that currently holds, or `None` when playing.
    pub fn reason(&self) -> Option<PauseReason> {
        let t = self.toggles;
        [
            (self.manual, PauseReason::Manual),
            (self.locked, PauseReason::Locked),
            (self.fullscreen && t.fullscreen, PauseReason::Fullscreen),
            (self.covered && t.covered, PauseReason::Covered),
            (self.on_battery && t.battery, PauseReason::OnBattery),
        ]
        .into_iter()
        .find_map(|(active, reason)| active.then_some(reason))
    }

    pub fn should_play(&self) -> bool {
        self.reason().is_none()
    }
}

/// Longest tooltip in UTF-16 units: `szTip` holds 128 including the terminator.
const MAX_TIP_UNITS: usize = 127;

/// The tray tooltip for `state`, with `file_name` cut on a char boundary to fit.
pub fn status_text(state: &PauseState, file_name: Option<&str>) -> String {
    let text = match state.reason() {
        Some(PauseReason::Manual) => "NapWallpaper - paused",
        Some(PauseReason::Locked) => "NapWallpaper - paused (session locked)",
        Some(PauseReason::Fullscreen) => "NapWallpaper - paused (fullscreen app)",
        Some(PauseReason::Covered) => "NapWallpaper - paused (desktop covered)",
        Some(PauseReason::OnBattery) => "NapWallpaper - paused (on battery)",
        None => match file_name {
            None => "NapWallpaper - no wallpaper selected",
            Some(name) => {
                let mut tip = String::from("NapWallpaper - playing ");
                let mut units = tip.encode_utf16().count();
                for c in name.chars() {
                    units += c.len_utf16();
                    if units > MAX_TIP_UNITS {
                        break;
                    }
                    tip.push(c);
                }
                return tip;
            }
        },
    };
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ON: PauseToggles = PauseToggles { fullscreen: true, covered: true, battery: true };
    const ALL_OFF: PauseToggles = PauseToggles { fullscreen: false, covered: false, battery: false };

    #[test]
    fn plays_when_nothing_is_active() {
        assert!(PauseState::new(ALL_ON).should_play());
    }

    #[test]
    fn auto_pause_resumes_when_condition_clears() {
        let mut s = PauseState::new(ALL_ON);
        s.set_condition(AutoReason::Covered, true);
        assert_eq!(s.reason(), Some(PauseReason::Covered));
        s.set_condition(AutoReason::Covered, false);
        assert!(s.should_play());
    }

    #[test]
    fn manual_pause_survives_conditions_clearing() {
        let mut s = PauseState::new(ALL_ON);
        s.set_manual(true);
        s.set_condition(AutoReason::Fullscreen, true);
        s.set_condition(AutoReason::Fullscreen, false);
        assert_eq!(s.reason(), Some(PauseReason::Manual));
        s.set_manual(false);
        assert!(s.should_play());
    }

    #[test]
    fn resume_while_auto_paused_waits_for_the_condition() {
        let mut s = PauseState::new(ALL_ON);
        s.set_condition(AutoReason::OnBattery, true);
        s.set_manual(false);
        assert_eq!(s.reason(), Some(PauseReason::OnBattery));
    }

    #[test]
    fn disabled_toggles_ignore_their_condition() {
        let mut s = PauseState::new(ALL_ON);
        s.set_condition(AutoReason::Covered, true);
        s.set_toggles(PauseToggles { covered: false, ..ALL_ON });
        assert!(s.should_play());
    }

    #[test]
    fn lock_always_pauses() {
        let mut s = PauseState::new(ALL_OFF);
        s.set_condition(AutoReason::Locked, true);
        assert_eq!(s.reason(), Some(PauseReason::Locked));
    }

    #[test]
    fn reason_priority() {
        let mut s = PauseState::new(ALL_ON);
        s.set_condition(AutoReason::OnBattery, true);
        s.set_condition(AutoReason::Covered, true);
        s.set_condition(AutoReason::Fullscreen, true);
        assert_eq!(s.reason(), Some(PauseReason::Fullscreen));
        s.set_condition(AutoReason::Locked, true);
        assert_eq!(s.reason(), Some(PauseReason::Locked));
    }

    #[test]
    fn status_text_copy() {
        let mut s = PauseState::new(ALL_ON);
        assert_eq!(status_text(&s, None), "NapWallpaper - no wallpaper selected");
        assert_eq!(status_text(&s, Some("rain.mp4")), "NapWallpaper - playing rain.mp4");
        s.set_condition(AutoReason::Covered, true);
        assert_eq!(status_text(&s, Some("rain.mp4")), "NapWallpaper - paused (desktop covered)");
        s.set_condition(AutoReason::Fullscreen, true);
        assert_eq!(status_text(&s, Some("rain.mp4")), "NapWallpaper - paused (fullscreen app)");
        s.set_condition(AutoReason::Locked, true);
        assert_eq!(status_text(&s, Some("rain.mp4")), "NapWallpaper - paused (session locked)");
        s.set_manual(true);
        assert_eq!(status_text(&s, Some("rain.mp4")), "NapWallpaper - paused");
        let mut b = PauseState::new(ALL_ON);
        b.set_condition(AutoReason::OnBattery, true);
        assert_eq!(status_text(&b, Some("x.gif")), "NapWallpaper - paused (on battery)");
    }

    #[test]
    fn long_names_fit_the_tooltip() {
        let name = "é".repeat(300);
        let s = PauseState::new(ALL_ON);
        assert!(status_text(&s, Some(&name)).encode_utf16().count() <= 127);
    }
}
