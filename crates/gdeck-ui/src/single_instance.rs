//! One G Deck at a time.
//!
//! Every launch of the executable is a new process. Clicking a pinned taskbar
//! button is a launch, so without this you collect a process per click, each
//! with its own keyboard reader, and one G key press fires the action once per
//! running copy.
//!
//! A named mutex is the standard answer. The name lives in the `Local`
//! namespace, which is per logon session, so a second user signed in at the
//! same time gets their own G Deck rather than being told one is running.

#![allow(non_snake_case)]

use core::ffi::c_void;
use core::ptr;
use std::thread;
use std::time::Duration;

const ERROR_ALREADY_EXISTS: u32 = 183;

/// Versioned, so a future change to the handover protocol cannot be confused
/// by a copy of the old build still running.
const MUTEX_NAME: &str = r"Local\GDeck.SingleInstance.v1";

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attributes: *const c_void, initial_owner: i32, name: *const u16) -> isize;
    fn GetLastError() -> u32;
    fn CloseHandle(handle: isize) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(core::iter::once(0)).collect()
}

/// Holds the claim for as long as this process runs.
pub struct Guard {
    handle: isize,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Claim the single instance name.
///
/// `None` means another G Deck already holds it and this process should hand
/// over and leave. If the claim cannot be made at all, which should not
/// happen, this returns a guard anyway: refusing to start is a worse failure
/// than briefly running twice.
pub fn acquire() -> Option<Guard> {
    unsafe {
        let name = wide(MUTEX_NAME);
        let handle = CreateMutexW(ptr::null(), 0, name.as_ptr());
        if handle == 0 {
            return Some(Guard { handle: 0 });
        }
        // CreateMutexW hands back the existing object rather than failing, so
        // the last error is the only thing that distinguishes the two cases.
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            return None;
        }
        Some(Guard { handle })
    }
}

/// How many times a launch asks for the name before it gives up waiting.
///
/// Sized by measuring, because the first guess was wrong by an order of
/// magnitude. Killing G Deck leaves the process terminating for about four
/// seconds, and it holds the mutex for every one of them. Ten kills on this
/// machine gave 3954 to 4002 ms between the kill and the name coming free,
/// while the process itself stopped answering a lookup by id within 21 ms.
/// A throwaway holder of the same name released it in 14 to 28 ms, so this
/// is G Deck's own teardown and not the kernel taking its time.
const TRIES: u32 = 60;

/// How long to wait between those tries. Sixty tries and fifty nine gaps
/// covers that four seconds half as long again, for a machine slower than
/// the one it was measured on.
const GAP: Duration = Duration::from_millis(100);

/// What a launch decided to do about the name.
pub enum Start {
    /// Nothing else holds it. Run, and keep the guard for as long as the
    /// process lives.
    Owner(Guard),
    /// A copy is already running and has been told to show itself. Leave.
    HandedOver,
    /// The name is held, and nothing answered for long enough that waiting
    /// any longer is its own failure. Run anyway, holding nothing.
    NobodyAnswered,
}

/// Claim the name, or hand over to the copy that holds it.
///
/// The gap this closes: a process on its way out still holds the mutex until
/// the kernel closes its handles, and its tray window is already gone by
/// then. A launch landing in that gap finds the name taken and nobody to
/// hand over to. Leaving at that point is what made starting G Deck straight
/// after closing it do nothing at all, no window, no icon, no message.
///
/// `wake` reports whether it found a copy to hand over to. Both ordinary
/// cases are decided on the first try and never wait: a first launch claims
/// the name, and a second launch while a copy is genuinely running is
/// answered. Only the gap waits, and only for as long as the gap lasts.
pub fn start(wake: impl FnMut() -> bool) -> Start {
    decide(acquire, wake, || thread::sleep(GAP))
}

/// The decision, with the waiting and the Win32 calls handed in so it can be
/// tested without either.
fn decide(
    mut claim: impl FnMut() -> Option<Guard>,
    mut wake: impl FnMut() -> bool,
    mut wait: impl FnMut(),
) -> Start {
    for _ in 1..TRIES {
        if let Some(guard) = claim() {
            return Start::Owner(guard);
        }
        if wake() {
            return Start::HandedOver;
        }
        wait();
    }

    // One last ask after the last wait, so a name that frees up on the final
    // gap is claimed rather than ignored.
    match claim() {
        Some(guard) => Start::Owner(guard),
        None => Start::NobodyAnswered,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A guard over a handle that is not a handle. Dropping it closes
    /// nothing, which is what `Guard::drop` already does with zero.
    fn fake_guard() -> Guard {
        Guard { handle: 0 }
    }

    /// Claims that answer from a script, then keep answering the last entry.
    fn claims(script: &[bool]) -> impl FnMut() -> Option<Guard> + '_ {
        let calls = Cell::new(0usize);
        move || {
            let index = calls.get().min(script.len() - 1);
            calls.set(calls.get() + 1);
            script[index].then(fake_guard)
        }
    }

    #[test]
    fn a_free_name_is_claimed_without_asking_anyone() {
        let woke = Cell::new(0);
        let waited = Cell::new(0);
        let start = decide(
            claims(&[true]),
            || {
                woke.set(woke.get() + 1);
                false
            },
            || waited.set(waited.get() + 1),
        );
        assert!(matches!(start, Start::Owner(_)));
        assert_eq!(woke.get(), 0, "nothing to hand over to");
        assert_eq!(waited.get(), 0, "a first launch never waits");
    }

    #[test]
    fn a_copy_that_answers_is_handed_over_to_at_once() {
        let waited = Cell::new(0);
        let start = decide(claims(&[false]), || true, || waited.set(waited.get() + 1));
        assert!(matches!(start, Start::HandedOver));
        assert_eq!(waited.get(), 0, "a real second launch never waits");
    }

    #[test]
    fn a_name_that_frees_up_while_waiting_is_claimed() {
        let waited = Cell::new(0);
        let start = decide(
            claims(&[false, false, true]),
            || false,
            || waited.set(waited.get() + 1),
        );
        assert!(matches!(start, Start::Owner(_)));
        assert_eq!(waited.get(), 2, "waited only as long as it had to");
    }

    #[test]
    fn a_name_that_frees_up_on_the_very_last_gap_is_still_claimed() {
        let mut script = vec![false; (TRIES - 1) as usize];
        script.push(true);
        let start = decide(claims(&script), || false, || {});
        assert!(
            matches!(start, Start::Owner(_)),
            "the last ask comes after the last wait"
        );
    }

    #[test]
    fn a_held_name_that_never_answers_starts_anyway() {
        let waited = Cell::new(0);
        let asked = Cell::new(0);
        let start = decide(
            || {
                asked.set(asked.get() + 1);
                None
            },
            || false,
            || waited.set(waited.get() + 1),
        );
        // This is the whole point. Before, this case returned Ok(()) and the
        // user got nothing at all.
        assert!(matches!(start, Start::NobodyAnswered));
        assert_eq!(
            asked.get(),
            TRIES as usize,
            "asked every time it said it would"
        );
        assert_eq!(waited.get(), (TRIES - 1) as usize, "a gap between each ask");
    }

    #[test]
    fn the_waiting_covers_a_measured_teardown_and_no_more() {
        let total = u128::from(TRIES - 1) * GAP.as_millis();
        // A hard kill measured 3954 to 4002 ms of the name staying taken.
        assert!(
            total >= 5000,
            "four seconds of teardown needs covering, this waits {total} ms"
        );
        assert!(
            total <= 10_000,
            "a launch should not stall for {total} ms either"
        );
    }
}
