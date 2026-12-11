//! Tray menu commands and their menu item ids.
use crate::fit::FitMode;
use crate::pacing::FpsCap;

/// What a tray menu item does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuCommand {
    ChooseFile,
    TogglePause,
    Fit(FitMode),
    Fps(FpsCap),
    TogglePauseOnFullscreen,
    TogglePauseWhenCovered,
    TogglePauseOnBattery,
    ToggleStartWithWindows,
    Exit,
}

impl MenuCommand {
    pub const ALL: [MenuCommand; 16] = [
        MenuCommand::ChooseFile,
        MenuCommand::TogglePause,
        MenuCommand::Fit(FitMode::Fill),
        MenuCommand::Fit(FitMode::Fit),
        MenuCommand::Fit(FitMode::Stretch),
        MenuCommand::Fit(FitMode::Center),
        MenuCommand::Fps(FpsCap::Source),
        MenuCommand::Fps(FpsCap::Fps15),
        MenuCommand::Fps(FpsCap::Fps24),
        MenuCommand::Fps(FpsCap::Fps30),
        MenuCommand::Fps(FpsCap::Fps60),
        MenuCommand::TogglePauseOnFullscreen,
        MenuCommand::TogglePauseWhenCovered,
        MenuCommand::TogglePauseOnBattery,
        MenuCommand::ToggleStartWithWindows,
        MenuCommand::Exit,
    ];

    /// The menu item id; never 0, which `TrackPopupMenu` returns for "nothing chosen".
    pub fn id(self) -> u32 {
        match self {
            MenuCommand::ChooseFile => 1,
            MenuCommand::TogglePause => 2,
            MenuCommand::Fit(FitMode::Fill) => 10,
            MenuCommand::Fit(FitMode::Fit) => 11,
            MenuCommand::Fit(FitMode::Stretch) => 12,
            MenuCommand::Fit(FitMode::Center) => 13,
            MenuCommand::Fps(FpsCap::Source) => 20,
            MenuCommand::Fps(FpsCap::Fps15) => 21,
            MenuCommand::Fps(FpsCap::Fps24) => 22,
            MenuCommand::Fps(FpsCap::Fps30) => 23,
            MenuCommand::Fps(FpsCap::Fps60) => 24,
            MenuCommand::TogglePauseOnFullscreen => 30,
            MenuCommand::TogglePauseWhenCovered => 31,
            MenuCommand::TogglePauseOnBattery => 32,
            MenuCommand::ToggleStartWithWindows => 33,
            MenuCommand::Exit => 99,
        }
    }

    pub fn from_id(id: u32) -> Option<MenuCommand> {
        MenuCommand::ALL.into_iter().find(|c| c.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_round_trips_through_its_id() {
        for c in MenuCommand::ALL {
            assert_eq!(MenuCommand::from_id(c.id()), Some(c));
        }
        assert_eq!(MenuCommand::from_id(0), None);
    }
}
