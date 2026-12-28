# Architecture

Slipcard is two small native apps, one per platform, that share a design
and a protocol, not code. Each one has a tray icon, a timer, a popup and an
AnkiConnect client.

```
   ┌────────────── Slipcard (per platform) ──────────────┐
   │                                                     │
   │  tray / menu bar ──► scheduler ──► popup window     │
   │   pause, quiet hours,   timer,      word → Show →   │
   │   next now, interval    quiet hours  answer → grade │
   │                            │              │         │
   │                            ▼              ▼         │
   │                       AnkiConnect client             │
   └────────────────────────────┬────────────────────────┘
                                │ HTTP JSON, 127.0.0.1:8765
                         ┌──────▼──────┐        ┌─────────┐
                         │ Anki +      │ ◄────► │ AnkiWeb │
                         │ AnkiConnect │  sync  └─────────┘
                         └─────────────┘
```

## Why native, and why two apps

The product is window behaviour, and the behaviour lives in platform APIs that
cross-platform toolkits hide or do not expose:

- **macOS.** An `NSPanel` with `.nonactivatingPanel`, a floating window level
  and the collection behaviour `canJoinAllSpaces` + `fullScreenAuxiliary`
  appears over a full-screen app on the current Space and does not activate
  Slipcard, so the frontmost app keeps keyboard focus. The app is an
  accessory (`LSUIElement`): a menu bar item, no Dock icon.
- **Linux, COSMIC (Wayland).** The popup is a
  [layer-shell](https://wayland.app/protocols/wlr-layer-shell-unstable-v1)
  surface on the overlay layer with keyboard interactivity `none`: the
  compositor does not tile it and never gives it the keyboard, even when it
  is clicked. GTK4 + [gtk4-layer-shell](https://github.com/wmww/gtk4-layer-shell);
  tray through StatusNotifierItem (the `ksni` crate).
- **Linux without layer-shell (GNOME, X11).** Not built yet. The app warns
  and shows an ordinary window, which the window manager may tile or focus.
  A GNOME + Pop Shell path (a utility window that Pop Shell floats, or a
  "Floating Window Exceptions" rule) is possible later.

## The parts

- **Scheduler.** Fires every N minutes (default 15), skips quiet hours and
  pauses, and never stacks popups: the next interval starts when the current
  popup closes. Plain logic with no window-system dependency, unit tested:
  the app passes the time to every call and arms one timer at the time the
  scheduler names. The rules, the same on both platforms:
  - the first popup comes one interval after the start;
  - pause for an hour: nothing until the hour is over, then the first popup
    one interval after the pause ends; Resume ends the pause at once;
  - pause until resumed: no popup at all until Resume, however long that
    takes; then the first popup comes one interval after Resume, with no
    catch-up;
  - a popup that is open or a card asked for by hand is not touched by a
    pause; one the timer was about to show is not shown;
  - both pauses are kept in a state file beside the settings file, read at
    start and shown only in the tray, never in the settings and never shared
    with another machine;
  - the weekly schedule (local time; for each weekday a day off or one active
    range, which may cross midnight, the end excluded): a popup due outside
    the ranges comes when the next one starts. macOS still has its
    predecessor, quiet hours: one range without popups, the same every day;
  - "next word now" shows a popup at once, even during a pause or outside the
    schedule, but never a second one while a popup is on screen;
  - after sleep or a long absence (the timer fires more than a minute late)
    no missed popup is shown: the next one comes one interval after wake.
- **Popup.** Shows the front of a card; Show reveals the back (translation,
  example); four grade buttons. A countdown ("Close (30)") closes it if
  nobody reacts. Closing is not an answer. Moving the pointer over it stops
  the countdown. On macOS clicking the popup is the only way it gets focus;
  on Linux it never gets the keyboard.
- **AnkiConnect client.** Uses AnkiConnect API version 6:
  - `findCards` with a deck query such as `deck:"English" is:due` for the
    next due card;
  - `cardsInfo` for the card's fields and rendered question and answer;
  - `answerCards` with ease 1–4 (Again, Hard, Good, Easy), so the review is
    recorded and scheduled by Anki itself.
  An optional AnkiConnect API key is sent when configured. When Anki is not
  running, the tray shows it and no popup appears.
- **Tray / menu bar.** Shows the connection state and how many cards are
  due (the icon dims when Anki is not reachable); "next word now" and "next
  word in 5 s", pause for an hour, pause until resumed (Resume replaces
  both while paused), the weekly schedule (quiet hours on macOS), interval, open the settings
  file, start at login, quit. State lines come in a fixed order: Anki
  failure, inactive machine, pause, the schedule (when the next popup comes),
  demo mode.
- **Settings.** One JSON file with the same keys on every platform (see
  [development.md](development.md#settings)): the AnkiConnect address and
  key, the card search, the interval, the countdown and the schedule. A
  missing or invalid value falls back to its default; a file that is not
  valid JSON is never overwritten. The tray writes back what it changes.

## What Slipcard does not do

No own spaced-repetition algorithm, no own sync, no card storage, no card
editor. Anki is the database and the scheduler; Slipcard is one more place
to review. This keeps the apps small and keeps reviews consistent with
AnkiWeb, AnkiDroid and AnkiMobile.

## Repository layout

```
macos/           Swift package: the macOS app
linux/           Rust + GTK4 app: the Linux app
server/          Docker Compose: a headless Anki with AnkiConnect and MCP (docs/server.md)
claude-desktop/  Claude Desktop extension: a stdio bridge to the server's MCP
docs/            this documentation
scripts/         git hooks, checks, install and bundle scripts, the test Anki
```
