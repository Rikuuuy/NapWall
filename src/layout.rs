//! What to do after Explorer or the display layout changed.
use crate::platform::monitor::MonitorInfo;

/// How to bring the wallpaper windows back in line with the desktop.
#[derive(Debug, PartialEq)]
pub enum LayoutAction {
    /// The host and every window are still there: move and resize the windows.
    Reposition,
    /// The host or a window is gone: tear everything down and attach again.
    Reattach,
}

/// `Reposition` only when the host is still valid and every wall's window is alive.
pub fn layout_action(host_valid: bool, windows_alive: bool) -> LayoutAction {
    if host_valid && windows_alive { LayoutAction::Reposition } else { LayoutAction::Reattach }
}

/// One monitor's change between two enumerations, by GDI device name.
#[derive(Debug, PartialEq)]
pub enum MonitorChange {
    Added(String),
    Removed(String),
    Resized(String),
}

/// Compares the monitors the walls were made for with the current ones, matched by `device`:
/// `Removed` in `attached` order, then `Added` and `Resized` (rect or refresh changed) in
/// `current` order. A change in `work` or `primary` alone is not a change.
pub fn monitor_changes(attached: &[MonitorInfo], current: &[MonitorInfo]) -> Vec<MonitorChange> {
    let find = |list: &[MonitorInfo], device: &str| list.iter().position(|m| m.device == device);
    let mut out: Vec<MonitorChange> = attached
        .iter()
        .filter(|a| find(current, &a.device).is_none())
        .map(|a| MonitorChange::Removed(a.device.clone()))
        .collect();
    out.extend(
        current
            .iter()
            .filter(|c| find(attached, &c.device).is_none())
            .map(|c| MonitorChange::Added(c.device.clone())),
    );
    out.extend(current.iter().filter_map(|c| {
        let a = &attached[find(attached, &c.device)?];
        (a.rect != c.rect || a.refresh_hz != c.refresh_hz).then(|| MonitorChange::Resized(c.device.clone()))
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rect;

    #[test]
    fn valid_host_and_live_window_only_reposition() {
        assert_eq!(layout_action(true, true), LayoutAction::Reposition);
    }
    #[test]
    fn dead_host_or_dead_window_reattaches() {
        assert_eq!(layout_action(false, true), LayoutAction::Reattach);
        assert_eq!(layout_action(true, false), LayoutAction::Reattach);
        assert_eq!(layout_action(false, false), LayoutAction::Reattach);
    }
    fn mon(device: &str, rect: Rect, hz: u32) -> MonitorInfo {
        MonitorInfo { device: device.into(), primary: rect.left == 0 && rect.top == 0, rect, work: rect, refresh_hz: hz }
    }
    fn laptop() -> MonitorInfo { mon(r"\\.\DISPLAY1", Rect::new(-2880, 0, 0, 1800), 120) }
    fn external() -> MonitorInfo { mon(r"\\.\DISPLAY2", Rect::new(0, 0, 1920, 1080), 60) }
    #[test]
    fn owner_layout_unchanged_gives_no_changes() {
        assert_eq!(monitor_changes(&[laptop(), external()], &[laptop(), external()]), vec![]);
    }
    #[test]
    fn work_area_change_alone_gives_no_changes() {
        let mut e = external();
        e.work = Rect::new(0, 0, 1920, 1032);
        assert_eq!(monitor_changes(&[laptop(), external()], &[laptop(), e]), vec![]);
    }
    #[test]
    fn unplugged_monitor_is_removed() {
        // External unplugged: the laptop panel becomes primary at the origin.
        let alone = mon(r"\\.\DISPLAY1", Rect::new(0, 0, 2880, 1800), 120);
        assert_eq!(
            monitor_changes(&[laptop(), external()], &[alone]),
            vec![MonitorChange::Removed(r"\\.\DISPLAY2".into()), MonitorChange::Resized(r"\\.\DISPLAY1".into())]
        );
    }
    #[test]
    fn replugged_monitor_is_added() {
        let alone = mon(r"\\.\DISPLAY1", Rect::new(0, 0, 2880, 1800), 120);
        assert_eq!(
            monitor_changes(&[alone], &[laptop(), external()]),
            vec![MonitorChange::Added(r"\\.\DISPLAY2".into()), MonitorChange::Resized(r"\\.\DISPLAY1".into())]
        );
    }
    #[test]
    fn same_device_with_new_rect_is_resized() {
        let e = mon(r"\\.\DISPLAY2", Rect::new(0, 0, 2560, 1440), 60);
        assert_eq!(monitor_changes(&[laptop(), external()], &[laptop(), e]), vec![MonitorChange::Resized(r"\\.\DISPLAY2".into())]);
    }
    #[test]
    fn refresh_change_is_resized() {
        let l = mon(r"\\.\DISPLAY1", Rect::new(-2880, 0, 0, 1800), 60);
        assert_eq!(monitor_changes(&[laptop(), external()], &[l, external()]), vec![MonitorChange::Resized(r"\\.\DISPLAY1".into())]);
    }
    #[test]
    fn no_monitors_removes_every_window() {
        assert_eq!(
            monitor_changes(&[laptop(), external()], &[]),
            vec![MonitorChange::Removed(r"\\.\DISPLAY1".into()), MonitorChange::Removed(r"\\.\DISPLAY2".into())]
        );
    }
}
