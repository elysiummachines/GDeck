//! Remembering where the window was, and putting it back there.
//!
//! [`window`](crate::window) picks a size for a first run. This picks a
//! position and size for every run after that, so the window comes back on
//! the monitor it was left on.
//!
//! Three things make this harder than writing two numbers to a file.
//!
//! **It cannot live in the config.** `config.ini` is sealed with DPAPI and
//! the interface shows a panel when the file on disk stops matching the
//! seal. Moving a window would break that seal, so geometry gets its own
//! file beside it. A window position is not a security relevant setting and
//! has no business being inside one.
//!
//! **A saved position can point at a monitor that is no longer there.**
//! Restoring one blindly puts the window somewhere Windows cannot show and
//! the app looks like it failed to start. So the position is checked against
//! the monitors that are actually connected before it is used. Checked, not
//! clamped into the nearest one: clamping is what makes a window saved to the
//! left of the primary come back on the primary, which is the bug this whole
//! module exists to avoid.
//!
//! **Logical points are not a fixed unit on a mixed DPI desktop.** egui
//! reports the window rectangle in points scaled by whichever monitor the
//! window is on, so the same point value means different pixels on a 100%
//! monitor and a 125% one. Positions are therefore stored in physical
//! pixels, which are the same unit everywhere, and converted back only at
//! the moment the window is placed.
//!
//! The arithmetic is kept separate from the Windows calls so it can be
//! tested against monitor layouts this machine does not have.

#![allow(non_snake_case)]

use core::ffi::c_void;
use std::path::PathBuf;

/// The file, beside `config.ini` in the store directory.
const FILE: &str = "window.ini";

/// How much of the window has to land on a connected monitor for the saved
/// position to be worth using, in physical pixels.
///
/// Enough title bar to see that the window is there and to get a cursor on
/// it. Smaller than this and the honest answer is that the position is lost,
/// so it is better to open somewhere visible than to restore something the
/// person then has to hunt for.
const VISIBLE_ENOUGH: [f32; 2] = [120.0, 30.0];

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MonitorInfo {
    cb_size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
}

type MonitorEnumProc =
    unsafe extern "system" fn(monitor: isize, hdc: isize, rect: *mut Rect, data: isize) -> i32;
type WindowEnumProc = unsafe extern "system" fn(window: isize, data: isize) -> i32;

/// `GetWindow`: the window that owns this one, if any.
const GW_OWNER: u32 = 4;
/// `SetWindowPos`: leave the size, the z order and the focus alone.
const SWP_MOVE_ONLY: u32 = 0x0001 | 0x0004 | 0x0010;

#[link(name = "user32")]
extern "system" {
    fn EnumDisplayMonitors(
        hdc: *mut c_void,
        clip: *const Rect,
        callback: MonitorEnumProc,
        data: isize,
    ) -> i32;
    fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    fn GetDpiForSystem() -> u32;
    fn EnumWindows(callback: WindowEnumProc, data: isize) -> i32;
    fn GetWindowThreadProcessId(window: isize, process_id: *mut u32) -> u32;
    fn IsWindowVisible(window: isize) -> i32;
    fn GetWindow(window: isize, relationship: u32) -> isize;
    fn GetWindowRect(window: isize, rect: *mut Rect) -> i32;
    fn SetWindowPos(
        window: isize,
        after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
}

/// Smaller than this is not the deck.
///
/// Measured: this process owns more than one unowned visible top level
/// window. The first one enumerated sits at (0,0) with no size and never
/// moves, and taking it meant every saved position was 0,0. The real window
/// also passes through 16x16 at (0,0) while it is being created, so a size
/// floor serves twice: it rejects the decoy outright, and it stops the real
/// one being measured before it has been placed.
const SMALLEST_REAL_WINDOW: i32 = 200;

struct Hunt {
    process: u32,
    found: Option<isize>,
    area: i64,
}

unsafe extern "system" fn pick_window(window: isize, data: isize) -> i32 {
    let hunt = &mut *(data as *mut Hunt);

    let mut owner = 0u32;
    GetWindowThreadProcessId(window, &mut owner);
    // Ours, on screen, and not a dialog or the tray's message window, both
    // of which are owned by something else.
    if owner != hunt.process || IsWindowVisible(window) == 0 || GetWindow(window, GW_OWNER) != 0 {
        return 1;
    }

    let mut rect = Rect::default();
    if GetWindowRect(window, &mut rect) == 0 {
        return 1;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width < SMALLEST_REAL_WINDOW || height < SMALLEST_REAL_WINDOW {
        return 1;
    }

    // Largest wins, rather than first. Enumeration order is not a promise,
    // and the deck is by a long way the biggest thing this process owns.
    let area = width as i64 * height as i64;
    if area > hunt.area {
        hunt.area = area;
        hunt.found = Some(window);
    }
    1
}

/// This process's own top level window, if it has one on screen yet.
///
/// eframe does expose a handle, but only through the `raw-window-handle`
/// trait, which would mean a direct dependency on that crate to call one
/// function. Every other Windows call in this crate is made by hand, so this
/// one is too.
pub fn window_handle() -> Option<isize> {
    let mut hunt = Hunt {
        process: unsafe { GetCurrentProcessId() },
        found: None,
        area: 0,
    };
    unsafe { EnumWindows(pick_window, &mut hunt as *mut Hunt as isize) };
    hunt.found
}

/// Where the window's frame is, in physical pixels.
///
/// Asked of Windows rather than worked out from what egui reports. egui
/// divides the rectangle by a scale factor, and on a desktop mixing a 100%
/// monitor with a 125% one the result is neither pixels nor a clean scaling
/// of them: measured on this machine, a window at physical x 501 came back
/// as 441, which is `(501 - 203) / 1.25 + 203`, the monitor's own origin
/// folded in. Multiplying by `pixels_per_point` does not undo that. Windows
/// answers in pixels and the answer is the same on every monitor.
pub fn window_position(window: isize) -> Option<[f32; 2]> {
    let mut rect = Rect::default();
    if unsafe { GetWindowRect(window, &mut rect) } == 0 {
        return None;
    }
    Some([rect.left as f32, rect.top as f32])
}

/// Put the frame at a physical pixel position, leaving its size alone.
pub fn move_window(window: isize, to: [f32; 2]) {
    unsafe {
        SetWindowPos(window, 0, to[0] as i32, to[1] as i32, 0, 0, SWP_MOVE_ONLY);
    }
}

/// Physical pixels per logical point on the primary monitor.
///
/// The best available guess at the scale winit will use when it converts the
/// position on `ViewportBuilder`, which it has to do before there is a window
/// to ask. [`crate::App::place_window`] corrects it afterwards if the guess
/// was wrong, so this only has to be close enough to land on the right
/// monitor.
pub fn system_scale() -> f32 {
    match unsafe { GetDpiForSystem() } {
        0 => 1.0,
        dpi => dpi as f32 / 96.0,
    }
}

/// A rectangle in physical pixels: x, y, width, height.
pub type Area = [f32; 4];

/// What gets written to disk.
///
/// Position is the outer rectangle, which is the frame, because that is what
/// places a window. Size is the inner rectangle, which is the client area,
/// because that is what sizes one. Taking both from the same rectangle grows
/// the window by the width of its own border on every single launch.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Geometry {
    /// Outer position in physical pixels. `None` before the window has ever
    /// reported one.
    pub position: Option<[f32; 2]>,
    /// Inner size in logical points, which is what `with_inner_size` takes.
    pub size: Option<[f32; 2]>,
    pub maximized: bool,
}

impl Geometry {
    /// Rendered in the same `key = value` shape as the config, so the file is
    /// readable and editable by hand without explaining a format to anyone.
    pub fn to_ini(self) -> String {
        let mut out = String::from(
            "# Where the G Deck window was when it was last moved.\n\
             # Written by the app. Delete it to go back to opening centred\n\
             # on the primary monitor at the default size.\n\
             #\n\
             # x and y are physical pixels. width and height are logical\n\
             # points, which is what the window is sized in.\n\n",
        );
        if let Some([x, y]) = self.position {
            out.push_str(&format!("x = {}\ny = {}\n", x.round(), y.round()));
        }
        if let Some([width, height]) = self.size {
            out.push_str(&format!(
                "width = {}\nheight = {}\n",
                width.round(),
                height.round()
            ));
        }
        out.push_str(&format!("maximized = {}\n", self.maximized));
        out
    }

    /// Parse what [`Geometry::to_ini`] wrote.
    ///
    /// Anything unparseable, missing or not finite is treated as absent
    /// rather than as an error. A corrupt window position is not a reason to
    /// refuse to start.
    pub fn from_ini(text: &str) -> Self {
        let mut found: Vec<(String, String)> = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                found.push((
                    key.trim().to_ascii_lowercase(),
                    value.trim().to_ascii_lowercase(),
                ));
            }
        }

        let number = |want: &str| -> Option<f32> {
            found
                .iter()
                .find(|(key, _)| key == want)
                .and_then(|(_, value)| value.parse::<f32>().ok())
                .filter(|found| found.is_finite())
        };

        let position = match (number("x"), number("y")) {
            (Some(x), Some(y)) => Some([x, y]),
            _ => None,
        };
        let size = match (number("width"), number("height")) {
            // A zero or negative window is not a window. Treated as absent so
            // the default size is used instead.
            (Some(width), Some(height)) if width > 0.0 && height > 0.0 => Some([width, height]),
            _ => None,
        };
        let maximized = found
            .iter()
            .find(|(key, _)| key == "maximized")
            .map(|(_, value)| value == "true")
            .unwrap_or(false);

        Geometry {
            position,
            size,
            maximized,
        }
    }
}

fn path() -> Option<PathBuf> {
    gdeck::store::store_dir().ok().map(|dir| dir.join(FILE))
}

/// Read the saved geometry, or `None` if there is nothing usable on disk.
pub fn load() -> Option<Geometry> {
    let text = std::fs::read_to_string(path()?).ok()?;
    let geometry = Geometry::from_ini(&text);
    if geometry.position.is_none() && geometry.size.is_none() {
        return None;
    }
    Some(geometry)
}

/// Write the geometry, ignoring failure.
///
/// Nothing useful can be done if this fails and nothing about the app stops
/// working, so it does not interrupt anyone to say so. The store directory is
/// already created and locked down by the config path before this runs.
pub fn save(geometry: &Geometry) {
    if let Some(path) = path() {
        let _ = std::fs::write(path, geometry.to_ini());
    }
}

unsafe extern "system" fn collect(
    monitor: isize,
    _hdc: isize,
    _rect: *mut Rect,
    data: isize,
) -> i32 {
    let mut info = MonitorInfo {
        cb_size: core::mem::size_of::<MonitorInfo>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(monitor, &mut info) != 0 {
        let found = &mut *(data as *mut Vec<Area>);
        found.push([
            info.work.left as f32,
            info.work.top as f32,
            (info.work.right - info.work.left) as f32,
            (info.work.bottom - info.work.top) as f32,
        ]);
    }
    // Keep enumerating. Returning zero stops at the first monitor, which on a
    // multi monitor desktop is the one case this module has to get right.
    1
}

/// Work areas of every connected monitor, in physical pixels.
pub fn monitors() -> Vec<Area> {
    let mut found: Vec<Area> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            core::ptr::null_mut(),
            core::ptr::null(),
            collect,
            &mut found as *mut Vec<Area> as isize,
        );
    }
    found
}

/// Does enough of this window land on a monitor that is actually connected?
///
/// Pure arithmetic against a list of work areas, so the layouts below can be
/// tested on a machine that has none of them.
pub fn reachable(position: [f32; 2], size: [f32; 2], monitors: &[Area]) -> bool {
    // With no monitors there is nothing to check against. Windows has not
    // answered, which is not the same as the position being wrong, so the
    // saved position is left alone rather than thrown away on a guess.
    if monitors.is_empty() {
        return true;
    }

    monitors.iter().any(|[x, y, width, height]| {
        let across = (position[0] + size[0]).min(x + width) - position[0].max(*x);
        let down = (position[1] + size[1]).min(y + height) - position[1].max(*y);
        across >= VISIBLE_ENOUGH[0] && down >= VISIBLE_ENOUGH[1]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This machine as it stands: a 2560x1440 primary at the origin and a
    /// 2160x1440 monitor below it, both minus a taskbar.
    fn two_monitors() -> Vec<Area> {
        vec![[0.0, 0.0, 2560.0, 1392.0], [188.0, 1440.0, 2160.0, 1440.0]]
    }

    /// The four monitor desktop this was first written against, with two
    /// portrait monitors either side of the primary.
    fn four_monitors() -> Vec<Area> {
        let mut found = two_monitors();
        found.push([-1440.0, -520.0, 1440.0, 2560.0]);
        found.push([2560.0, -520.0, 1440.0, 2560.0]);
        found
    }

    const SIZE: [f32; 2] = [1752.0, 1089.0];

    #[test]
    fn a_window_on_the_primary_is_reachable() {
        assert!(reachable([26.0, 26.0], SIZE, &two_monitors()));
    }

    #[test]
    fn a_window_on_the_second_monitor_is_reachable() {
        assert!(reachable([200.0, 1500.0], SIZE, &two_monitors()));
    }

    /// The case that made this necessary. A position on a monitor that is
    /// no longer plugged in has to be refused rather than clamped onto the
    /// primary, and the same position has to be accepted while that monitor
    /// is still there.
    #[test]
    fn a_position_on_an_unplugged_monitor_is_refused() {
        // Entirely on the portrait monitor to the right of the primary.
        let on_the_right = [3000.0, 0.0];
        assert!(reachable(on_the_right, SIZE, &four_monitors()));
        assert!(!reachable(on_the_right, SIZE, &two_monitors()));

        // And entirely on the one to the left, which needs a window narrow
        // enough not to spill back over the primary's left edge.
        let on_the_left = [-1400.0, 300.0];
        let narrow = [1300.0, 900.0];
        assert!(reachable(on_the_left, narrow, &four_monitors()));
        assert!(!reachable(on_the_left, narrow, &two_monitors()));
    }

    /// A wide window saved to the left of the primary is a different case
    /// and must not be confused with the one above: 452 of its 1752 pixels
    /// are still on the primary, so it stays usable with that monitor gone.
    #[test]
    fn a_window_that_straddles_the_primary_survives_losing_the_other_monitor() {
        assert!(reachable([-1300.0, 300.0], SIZE, &two_monitors()));
    }

    /// Clamping is what the eframe persistence feature does, and it is why
    /// this module exists. A negative x is a real place on a real desktop.
    #[test]
    fn a_negative_position_is_not_treated_as_out_of_bounds() {
        assert!(reachable([-1300.0, 300.0], SIZE, &four_monitors()));
    }

    #[test]
    fn a_window_parked_where_windows_puts_a_lost_one_is_refused() {
        assert!(!reachable([-32000.0, -32000.0], SIZE, &four_monitors()));
    }

    #[test]
    fn a_sliver_too_small_to_grab_does_not_count() {
        // Ten pixels of window hanging off the left edge of the primary.
        assert!(!reachable([-1742.0, 400.0], SIZE, &two_monitors()));
        // A hundred and fifty does, which is title bar enough to drag.
        assert!(reachable([-1602.0, 400.0], SIZE, &two_monitors()));
    }

    #[test]
    fn a_window_below_the_bottom_edge_is_refused() {
        assert!(!reachable([400.0, 3000.0], SIZE, &two_monitors()));
    }

    #[test]
    fn no_monitors_means_no_opinion() {
        // Windows did not answer. That is not evidence the position is bad.
        assert!(reachable([-1300.0, 300.0], SIZE, &[]));
    }

    #[test]
    fn geometry_survives_a_round_trip() {
        let geometry = Geometry {
            position: Some([-1300.0, 300.0]),
            size: Some([1736.0, 1050.0]),
            maximized: false,
        };
        assert_eq!(Geometry::from_ini(&geometry.to_ini()), geometry);
    }

    #[test]
    fn a_maximized_window_survives_a_round_trip() {
        let geometry = Geometry {
            position: Some([188.0, 1440.0]),
            size: Some([1728.0, 1152.0]),
            maximized: true,
        };
        assert_eq!(Geometry::from_ini(&geometry.to_ini()), geometry);
    }

    #[test]
    fn rubbish_is_treated_as_absent_rather_than_as_an_error() {
        let geometry = Geometry::from_ini("x = banana\ny = \nwidth = NaN\nheight = -4\n");
        assert_eq!(geometry, Geometry::default());
    }

    #[test]
    fn a_half_written_file_gives_up_the_position_and_keeps_the_size() {
        let geometry = Geometry::from_ini("x = 100\nwidth = 900\nheight = 700\n");
        assert_eq!(geometry.position, None, "y was missing, so x is unusable");
        assert_eq!(geometry.size, Some([900.0, 700.0]));
    }

    #[test]
    fn an_empty_file_parses_to_nothing_rather_than_panicking() {
        assert_eq!(Geometry::from_ini(""), Geometry::default());
    }
}
