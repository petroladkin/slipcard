# Changelog

All notable changes are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## Unreleased

- Project set up: license (Apache-2.0), contributor documentation.
- Renamed from vocab-popup to Slipcard.
- Settings file (`settings.json`) shared by the macOS and Linux apps.
- AnkiConnect client on both platforms: the next due card, answering it, and a state for every kind of failure; `--next-card` prints what a popup would show.
- Scheduler on both platforms: the interval without stacking, pause for an hour, quiet hours across midnight, next word now, and no burst of popups after sleep.
- The popup shows the next due card from Anki (front, Show, back) and sends Again / Hard / Good / Easy.
- The Close button counts down (`countdownSeconds`) and closes the popup without an answer; moving the pointer over the popup or pressing Show stops it.
- The AnkiConnect key is also sent as `Authorization: Bearer`, so a proxy can guard an AnkiConnect-compatible server.
- Daily use: `scripts/macos-bundle.sh` builds an ad-hoc signed `Slipcard.app` and installs it; `scripts/linux-install.sh` installs the binary and a desktop entry; "Start at login" in the tray on both.
- Tray on both platforms (macOS menu bar item, Linux StatusNotifierItem): next word now, pause for an hour, quiet hours, interval (saved to the settings), open the settings file, quit; it shows the connection, the due cards, the pause, quiet hours and an invalid settings file, and the icon changes when Anki is not reachable.
- An Anki server in Docker Compose (`server/`): a headless Anki with AnkiConnect and an MCP server on one collection, optional HTTPS through Caddy, restore and backup scripts; no API key or users, for a trusted network.
- A Claude Desktop extension (`claude-desktop/`, built with `claude-desktop/build.sh`) that asks for the Anki server's MCP address at install and bridges Claude Desktop to it; plain Node, no dependencies.
- Linux: a weekly schedule instead of quiet hours. Each weekday is a day off or has one active range; the tray says when the next popup comes. Quiet hours in the settings file are taken over at the first start. After the hours without popups the first one now comes when they end, not one interval later.
- Linux: Open settings file also works when the default editor runs in a terminal such as foot, Alacritty or kitty; when nothing can open the file, the menu says so.
- Linux: on KDE Plasma a pointer that only rests where the popup appears no longer stops its countdown, and the corners of the popup are clean. Tried on Fedora 45 with Plasma: the popup, the tray menu and Start at login work.
- Linux: scripts that build an .rpm for Fedora 45 and a .deb for Ubuntu 24.04, with a check in a clean system.
