//! Picking an opening size that fits the screen it opens on.
//!
//! `with_inner_size` takes one number, and there is no single number that is
//! right for both a 2560x1440 desktop and a 1366x768 laptop. 1040x700 was
//! small enough to be awkward on a large monitor; the size that is comfortable
//! there is taller than the usable desktop on a 1920x1080 screen, which is
//! still the most common resolution there is.
//!
//! So the preferred size is what the deck wants, and this clamps it to what
//! the primary monitor can actually show. A large screen gets the full window.
//! A small one gets a window that fits, rather than one whose bottom edge is
//! under the taskbar.
//!
//! Read only: it asks Windows for the work area and does arithmetic. The
//! arithmetic is a separate function from the asking, so it can be tested
//! against screen sizes this machine does not have.

#![allow(non_snake_case)]

use core::ffi::c_void;

const SPI_GETWORKAREA: u32 = 0x0030;

/// What the frame takes in logical points, on top of the client area.
///
/// Measured on Windows 11 at 96 DPI: a 1040x700 client came back as a
/// 1056x739 window, and a 1736x1050 client as 1752x1089. Sixteen by thirty
/// nine, both times.
///
/// Thirty nine is rounded up to forty eight, because the themes, borders and
/// accessibility settings that change this make the frame larger and never
/// smaller. Allowing too much costs a few pixels of window. Allowing too
/// little puts the bottom edge under the taskbar, which is the single thing
/// this module exists to prevent.
const CHROME: [f32; 2] = [16.0, 48.0];

/// Leave some desktop showing rather than filling the work area edge to edge.
const MARGIN: [f32; 2] = [32.0, 32.0];

/// Assumed work area when Windows will not say: a 1920x1080 screen with a
/// standard taskbar. Guessing small is recoverable by dragging the window
/// bigger. Guessing large is not, because the title bar can land off screen
/// where it cannot be grabbed.
const ASSUMED_WORK_AREA: [f32; 2] = [1920.0, 1040.0];

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "user32")]
extern "system" {
    fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, winini: u32) -> i32;
    fn GetDpiForSystem() -> u32;
}

/// The primary monitor's work area in logical points, if Windows will say.
fn work_area() -> Option<[f32; 2]> {
    let mut rect = Rect::default();
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rect as *mut Rect as *mut c_void, 0)
    };
    if ok == 0 {
        return None;
    }

    let width = (rect.right - rect.left) as f32;
    let height = (rect.bottom - rect.top) as f32;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }

    // The rectangle comes back in physical pixels for this process's DPI
    // awareness, and `with_inner_size` wants logical points. The system DPI is
    // the primary monitor's, which is the monitor this rectangle describes, so
    // it is the right one to divide by.
    let dpi = unsafe { GetDpiForSystem() };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };

    Some([width / scale, height / scale])
}

/// One axis of the clamp.
///
/// The minimum wins last, deliberately. On a screen too small to hold even
/// that, the window is allowed to overflow rather than render a deck too
/// cramped to lay out: a window you can drag is a better outcome than one
/// you cannot read.
fn fit_axis(preferred: f32, minimum: f32, room: f32) -> f32 {
    preferred.min(room).max(minimum)
}

/// Clamp `preferred` to what `area` can show, never going below `minimum`.
///
/// Pure arithmetic, so the sizes below are testable without a screen. Written
/// out per axis rather than as a loop over an index, because a loop that only
/// exists to index parallel arrays is what `clippy::needless_range_loop` is
/// there to catch, and this repo has already taken one of those on the chin.
pub fn fit(preferred: [f32; 2], minimum: [f32; 2], area: [f32; 2]) -> [f32; 2] {
    [
        fit_axis(preferred[0], minimum[0], area[0] - CHROME[0] - MARGIN[0]),
        fit_axis(preferred[1], minimum[1], area[1] - CHROME[1] - MARGIN[1]),
    ]
}

/// `fit`, against whatever this machine's primary monitor turns out to be.
pub fn fit_to_primary(preferred: [f32; 2], minimum: [f32; 2]) -> [f32; 2] {
    fit(preferred, minimum, work_area().unwrap_or(ASSUMED_WORK_AREA))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size the window was dragged to on a 2560x1440 monitor.
    const PREFERRED: [f32; 2] = [1736.0, 1050.0];
    const MINIMUM: [f32; 2] = [820.0, 560.0];

    /// The whole point: whatever comes back, the frame around it fits.
    fn assert_fits(fitted: [f32; 2], area: [f32; 2]) {
        assert!(
            fitted[0] + CHROME[0] <= area[0],
            "{}x{} plus frame is wider than a {}x{} work area",
            fitted[0],
            fitted[1],
            area[0],
            area[1]
        );
        assert!(
            fitted[1] + CHROME[1] <= area[1],
            "{}x{} plus frame is taller than a {}x{} work area",
            fitted[0],
            fitted[1],
            area[0],
            area[1]
        );
    }

    #[test]
    fn a_large_desktop_gets_exactly_what_was_asked_for() {
        let area = [2560.0, 1400.0];
        let fitted = fit(PREFERRED, MINIMUM, area);
        assert_eq!(
            fitted, PREFERRED,
            "there was room, nothing should have moved"
        );
        assert_fits(fitted, area);
    }

    #[test]
    fn a_1080p_screen_keeps_the_width_and_loses_only_height() {
        let area = [1920.0, 1040.0];
        let fitted = fit(PREFERRED, MINIMUM, area);
        assert_eq!(
            fitted[0], PREFERRED[0],
            "1080p is wide enough for the width"
        );
        assert_eq!(fitted[1], 960.0, "height clamped to the room available");
        assert_fits(fitted, area);
    }

    /// The bug this module exists for, checked when the crate is built
    /// rather than when the tests are run. Without clamping, the preferred
    /// size puts 1089 pixels of window into the 1040 pixels of desktop a
    /// 1080p screen actually has.
    const _: () = assert!(PREFERRED[1] + CHROME[1] > 1040.0);

    #[test]
    fn a_small_laptop_is_clamped_on_both_axes() {
        let area = [1366.0, 728.0];
        let fitted = fit(PREFERRED, MINIMUM, area);
        assert!(fitted[0] < PREFERRED[0], "width should have come down");
        assert!(fitted[1] < PREFERRED[1], "height should have come down");
        assert_fits(fitted, area);
    }

    #[test]
    fn the_minimum_wins_on_a_screen_that_cannot_hold_it() {
        let fitted = fit(PREFERRED, MINIMUM, [640.0, 480.0]);
        assert_eq!(
            fitted, MINIMUM,
            "below the minimum the window overflows rather than shrinking further"
        );
    }

    #[test]
    fn a_work_area_of_nothing_still_gives_a_usable_window() {
        // If the work area ever reads as zero, the arithmetic goes negative.
        // The minimum is what stops that becoming a zero sized window.
        assert_eq!(fit(PREFERRED, MINIMUM, [0.0, 0.0]), MINIMUM);
    }

    #[test]
    fn the_assumed_work_area_is_one_the_clamp_can_satisfy() {
        let fitted = fit(PREFERRED, MINIMUM, ASSUMED_WORK_AREA);
        assert_fits(fitted, ASSUMED_WORK_AREA);
    }
}
