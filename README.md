# ROB RUN Overlay

**Open a safe. Everything your Collection Table needs lights up green.**

No more tabbing out to a wiki, no more selling the one lighter you were missing. The overlay recognises items by their icon and marks every item that belongs to one of the 34 Collection Table sets.

![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4) ![Rust](https://img.shields.io/badge/Rust-one%20small%20exe-B7410E) ![License: MIT](https://img.shields.io/badge/License-MIT-22C556)

**[⬇ Download the latest version](../../releases/latest)** · [Deutsche Anleitung](README.de.md)

![A safe in ROB RUN with all Collection Table items highlighted in green](docs/inventory.png)

## Features

- **Automatic.** Open your bag, a safe or the fence. The green marks appear by themselves, usually within a few tenths of a second.
- **Knows all 34 sets.** Green means keep it for the table. No colour means the table does not need it, or the overlay is not sure.
- **Tells you what it is doing.** A small bar at the top shows whether it is scanning, done or unsure. F10 scans again from scratch.
- **Works in every game language.** It compares icons, not text. The overlay itself is available in English and German.
- **Small.** One exe of about 2 MB, written in Rust. No installer, no account, no internet connection.

## Get started

1. Download `ROB-RUN-Overlay.exe` from the [latest release](../../releases/latest) and start it. Windows may warn you because the file is not signed. If you would rather not trust it, [build it yourself](#build-it-yourself).
2. Run ROB RUN in borderless window mode.
3. Open an inventory in the game. That's it.

| Key | What it does |
|---|---|
| F6 | Green marks on/off |
| F10 | Scan again |
| F9 | Show/hide the overlay window |

You can change all three keys in the window:

<img src="docs/window.png" width="440" alt="The overlay window with live status, hotkeys, switches and language">

The overlay speaks **English and German**. It starts in German on a German Windows and in English everywhere else. You can switch at any time in the last row under "Display".

What the bar at the top of the game tells you:

| Text | Meaning |
|---|---|
| Scanning … | Still looking |
| Done: 26 table items | This many items are marked green |
| 2 unclear | Two items it is not sure about, they stay unmarked |
| No inventory found | The mouse cursor is visible, but no inventory is open |

## Can I get banned?

**There is a risk, and you use this at your own risk.** ROB RUN uses Easy Anti-Cheat, and this overlay is not approved by the developer. Kefir says that overlays giving an unfair advantage can lead to a ban, even if they do not modify the game. The only one they explicitly allow is [Crosshair X](https://kefirgames.helpshift.com/hc/en/14-rob-run/faq/1408-can-i-use-crosshair-x/).

What the overlay does: it takes screenshots of the game window and draws on top of it. It does not read the game's memory, change its files or press any keys for you. It also makes no attempt to hide from the anti-cheat.

## How it works

1. While the mouse cursor is visible, it captures the game window.
2. It finds the inventory grid, then compares each item with small reference icons.
3. It draws the marks in a transparent window that lets every click through.

In my tests on variations of real screenshots (other sizes, brighter picture, mouse on the item) it found 3739 of 3822 items and marked nothing by mistake. I mostly use it at 1280×960 and 1440×1080. Other resolutions were only tested with simulated inventories, and I have only run it on Windows 11.

**Something is not recognised?** Open an [issue](../../issues) with a screenshot of the whole game window. Cover player names and the chat first.

## Build it yourself

You need [Rust](https://rustup.rs) on Windows.

```
cargo build --release
cargo test
```

Try it on a screenshot without starting the game:

```
rob-run-overlay.exe --inventar screenshot.png --aus result.bmp
```

New sets after a game update go into [`src/daten.rs`](src/daten.rs). If the game redraws an icon, a cut-out of the new one goes into `vorlagen`. Every text in the window is written as a (German, English) pair right where it is used, see [`src/sprache.rs`](src/sprache.rs). Pull requests are welcome.

## Credits

- Set lists: games.gg and powerupgaming.co.uk
- Icons and item sizes: robrun.info and robrun-wiki.com

This is an unofficial fan project and has nothing to do with Kefir. ROB RUN, its name and its artwork belong to their owners. The [MIT license](LICENSE) covers the code only, not the game artwork in `src/icons.bin`, `vorlagen` and `docs`.

**Did it save you a set? Leave a ⭐ so other players find it too.**
