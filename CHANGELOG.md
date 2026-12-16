# Changelog

Notable changes, newest first. Each version's section is what the GitHub
release for that tag says, because `release.yml` reads this file rather than
writing its own notes.

## v0.1.7

G Deck can tell you which version it is.

- **The executable carries its version and its name.** The file properties
  Details tab was blank, Task Manager showed the file name instead of a
  program name, a pinned shortcut was named gdeck-ui, and Windows recorded
  faults against "gdeck-ui.exe version 0.0.0.0". A release already stamped
  the version into the build and there was nowhere for it to land. The
  executable now carries it, along with the product name, company and
  copyright, where Explorer, Task Manager and the event log can read them.

## v0.1.6

G Deck comes back when you start it again.

- **Starting G Deck straight after closing it works.** It did nothing at
  all: no window, no tray icon, no message, and a second click worked. A
  launch that found the single instance name taken assumed a copy was
  running and told it to show itself, without checking that anything
  answered. A copy that has just been killed holds that name for about
  four seconds after it is gone, so nothing answered and the launch left.
  It now waits for the old copy to let go, which is why a relaunch inside
  those four seconds takes about five seconds to appear, and starts anyway
  rather than leaving if nothing ever answers. Measured on a release
  build: 0 relaunches out of 20 came up before, 20 out of 20 after.

## v0.1.5

The window comes back where you left it.

- **G Deck reopens on the monitor it was closed on.** It opened at a size
  picked from the primary monitor every time, on whichever monitor Windows
  felt like, so on a desktop with more than one screen it had to be dragged
  back after every reboot. Position, size and maximized state are now kept
  in `window.ini` beside the config. A first run is unchanged, and so is
  anything that deletes that file.
- **A saved position is checked before it is used.** If the monitor it was
  on has been unplugged, and less than 120 by 30 pixels of the window would
  land on a screen that is still connected, the position is dropped and the
  window opens somewhere visible instead. It is checked rather than clamped
  onto the nearest monitor, because clamping is what sends a window saved
  to the left of the primary back onto the primary. A missing, unreadable
  or nonsense file is treated the same way as no file at all: a window
  position is not a reason to refuse to start.

## v0.1.4

A bug fix release.

- **A launched program starts in its own folder.** A launch passed no
  working directory, so the program inherited G Deck's, which is whichever
  folder G Deck happened to be started from. Any program that reads its own
  files relative to the current directory then failed, and because the
  folder varies, it failed for some people and not others. OBS Studio would
  not open at all: it put up "Failed to find locale/en-US.ini" and then
  "Failed to load locale" and closed, while the audit log recorded the
  launch as started, because from G Deck's side it was. An empty `workdir`
  now means the folder the target executable lives in, which is what a
  Windows shortcut does. An explicit `workdir` still wins.
- **A launch key can be given a working directory from the interface.**
  `workdir` was already read from the config, written back to it and
  honoured by the launcher, but nothing in the interface could set it, so
  there was no way out from inside the app. A launch key now has a Start in
  box beside Arguments, validated the same way the config parser validates
  it.

## v0.1.3

The launch target fix that the v0.1.2 release notes described but did not
contain.

- **A launch target that cannot be launched is refused by name.** A key
  pointing at a folder gave "win32 error 5 (access denied)" on a machine
  where nothing was wrong with permissions, a shortcut gave 193, and a
  path that had moved gave 2. All three now say which it is and what to
  do instead. The Browse dialog also stopped offering `.lnk` for a launch,
  since `CreateProcessW` cannot resolve one.

## v0.1.2

A bug fix release.

- **The window opens at a size the screen can actually hold.** It always
  opened at 1040x700, which is cramped on a large monitor, while the size
  that suits one is taller than the usable desktop on a 1920x1080 screen.
  The preferred size is now clamped to what the primary monitor reports,
  so a large screen gets the whole window and a small one gets a window
  whose bottom edge is not under the taskbar.

The published release notes for this version also list the launch target
fix above. They are wrong. The tag was cut before that change merged, and
it shipped in v0.1.3. The release is immutable, so the page itself cannot
be corrected.

## v0.1.1

A bug fix release. The G keys do exactly what they did in v0.1.0.

- **Autostart now works on an account whose `Run` key has never been
  created.** Windows makes that key on demand, so on a clean account turning
  autostart on failed outright, and the interface showed "Could not read the
  Run key, code 2" in red on a machine that was working perfectly.
- **The zip carries `build-info.txt`**, recording the tag, the UTC build
  time, the commit, the rustc and cargo versions, the runner image and a link
  to the workflow run that produced it.
- **A release now runs formatting, lints, the tests and the registry test
  before it builds.** v0.1.0 published while CI was red, because the release
  and CI workflows watch different events and the release one had no checks
  at all.

## v0.1.0

First release. Maps the 18 G keys on a Corsair K95 RGB (`1b1c:1b11`) to
applications, folders, notes and shell commands, with no Corsair software, no
service, no driver and no network.

### The keyboard

- Reads one vendor HID collection, where the G keys report as an 18 bit state
  bitmap. Decoding masks to exactly those 18 bits, so the M keys, the
  brightness key and the volume wheel cannot leak through as a G key press.
- **Read only, and checkable.** HID imports are six `Get` calls, with no
  `HidD_Set`, no `DeviceIoControl` and no Win32 `WriteFile`. The keyboard is
  never written to, so there is no device state to restore on exit and nothing
  to contend with SignalRGB over. `verify-binary.ps1` asserts this on every
  build.
- **No keyboard hook**, for G keys or anything else. Windows claims keyboard
  top level HID collections exclusively, so the app cannot read your typing
  even if it tried.

### The interface

- A 3 by 6 grid of the 18 keys, lighting as they are physically pressed.
- Editor with a native file picker, for launch, open, note and shell actions.
- Real icons pulled from each target with `SHGetFileInfo`.
- **Deck mode**: hides the editor and fires on tap, for an external touch
  display. F11 for fullscreen, Escape to leave.
- **Drag to reorder.** Drag a tile onto another and the two swap.
- **Security panel** showing every live access control entry resolved to
  names, with the raw descriptor, drift detection against policy, and a box
  for applying your own.
- Lives in the notification area. Closing the window hides it, so the keys
  keep working. Quit on the tray menu is the way out.
- **One instance.** A second launch tells the copy already running to show
  itself and exits, so clicking a pinned taskbar button does not accumulate
  keyboard readers.
- **Opt in autostart**, off by default, through the per user Run key.

### The config

- Hand written line based parser, so a Windows path needs no escaping and
  round trips verbatim.
- Protected DACLs on the store directory, config, seal and audit log, with
  inheritance severed and no group entries.
- DPAPI sealed baseline with line by line drift detection. A config changed
  outside the app disarms every key until you confirm the diff.
- Launch targets re-validated at press time. Relative paths, bare command
  names, UNC paths and URI schemes outside a small allowlist are refused.
- Append only audit log of what each key ran, with the owner entry withholding
  `FILE_WRITE_DATA` so entries cannot be rewritten in place.
- Shell actions off by default.

### Documentation

- `docs/THREAT-MODEL.md`: assets, actors, and which defences are real against
  whom, including the ones that are not.
- `docs/PHASE0-FINDINGS.md`: what the hardware probe established, and the four
  defects found in the probe itself before its results were trusted.
- `scripts/exit-matrix.ps1`: every way the app can stop and what each leaves
  behind.
