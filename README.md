<div align="center">

<img src="docs/icon.png" width="96" alt="">

# Cleaner

**Room for what matters: a calm, fast cleaner for Windows 10 and 11.**<br>
One small program, nothing to set up, and it keeps itself up to date.

[Download](../../releases/latest) · [What's new](CHANGELOG.md) · [![CI](https://github.com/ShayorForYou/cleaner/actions/workflows/ci.yml/badge.svg)](../../actions/workflows/ci.yml)

<img src="docs/home.png" width="100%" alt="The first screen: 3.9 GB can go right now, with one suggestion, the tools in two panels, and the week as a chart">

</div>

## What it does

**Clean up.** Finds what programs leave behind and removes it with one press. The safe things are chosen already: temporary files, browser and app caches, thumbnails and crash reports. You stay signed in everywhere. Everything else is yours to add: graphics caches, old logs, Windows leftovers, the Recycle Bin, recent items, developer caches and empty folders.

**Empty the Recycle Bin.** One button on the first screen shows how much is in it. It asks first, because what is emptied is gone for good.

**Clean by itself.** Every day, week or month, or when the drive is nearly full. It only takes the safe things, and waits while a game, a film or a presentation fills the screen. It can also empty what has been in the Recycle Bin for more than 30 days. All of this is off until you turn it on.

**Suggestions.** The most useful thing to do now is on top of a small pile of cards. Follow it, or press *Later* and it stays away for a month.

**Files.** Large files, old downloads, screenshots and installers, each in a list you can sort and search. Duplicates are compared byte by byte before one of them goes, and one copy always stays. Files you remove go to the Recycle Bin.

**Storage.** What takes the room on every drive, by kind and by folder.

**Apps and startup.** Remove apps with their own uninstaller, and choose what opens with Windows.

**System.** Processor and memory as they are right now, and the apps that use the most.

**History.** What came in and what went, by week, month or half year.

<table>
<tr>
<td><img src="docs/clean.png" alt="The clean-up screen with its groups"></td>
<td><img src="docs/storage.png" alt="The storage screen with drives and the largest folders"></td>
</tr>
<tr>
<td><img src="docs/home-dark.png" alt="The first screen in the dark theme"></td>
<td><img src="docs/startup.png" alt="The list of apps that start with Windows"></td>
</tr>
</table>

<sub>The pictures show made-up data.</sub>

**Preview.** The eye beside a file, or beside an entry of the clean-up list, shows what it is before it goes: the picture, the beginning of a text, or which files would be removed. <kbd>←</kbd> and <kbd>→</kbd> move through the list, <kbd>Del</kbd> removes, and a button opens the folder it is in. Files that are only in the cloud are not downloaded for it.

**In the background.** Press *Hide* and a clean goes on in a ribbon at the top while you use the rest of the program. Ask for more and it lines up: one thing is removed and one is read at the same time, never more, so the PC stays quick.

**Updates.** *Settings › Version* shows the version and looks for a new one. Cleaner can also do that by itself once a day: it fetches the new version, compares it with the checksum of the release, and installs it while it waits in the tray. With the window open it only shows *Update* in the title bar and leaves the moment to you.

## What it never does

- It only cleans places from a fixed list. Your Desktop, Documents, Downloads, Pictures, Music, Videos and OneDrive are never part of a clean.
- It does not follow links out of those places.
- It leaves temporary files alone until they are a day old, and skips the cache of a browser or app that is running.
- It does not touch passwords, cookies or browsing history, and it has no "registry cleaner".
- It asks for administrator rights only for the *Windows leftovers* and for startup entries that belong to everyone on the PC.
- It has no ads and no tracking. The only thing it does online is to look at the releases on this page once a day, and it sends nothing about you or your PC. Switch that off under *Settings › Version* and it never goes online by itself.

Folders you add under *Settings › Never touch* are neither cleaned nor listed.

## Install

Get one of these from the [latest release](../../releases/latest):

| File | |
|---|---|
| `Cleaner-Setup-x64.exe` | Installs for you alone, without administrator rights |
| `Cleaner-x64.exe` | The same program without installing |

`SHA256SUMS.txt` in the release has their checksums.

Settings and history are kept in `%APPDATA%\Cleaner`, together with what the last look found: the sizes and a list of files. So opening Cleaner shows everything at once and does not read the drives again. It looks again once a day, or when you press <kbd>F5</kbd>, and then reads only the folders that changed. The list never leaves the PC, and uninstalling removes all of it.

## Shortcuts

| Keys | |
|---|---|
| <kbd>Tab</kbd>, <kbd>Enter</kbd>, <kbd>Space</kbd> | Reach and press everything without a mouse |
| <kbd>Esc</kbd> or the mouse's back button | Back |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Search in a list |
| <kbd>F5</kbd> | Look again |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | Light or dark |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Settings |
| <kbd>Ctrl</kbd>+<kbd>Q</kbd> | Quit |

## How it stays quick

It is written in Rust and drawn with Direct2D on the graphics card. Shapes, text and shadows are prepared once and used again. All work on files happens away from the interface and uses at most half of the processor, or two threads on battery. Only what changed is painted. The drifting light, the liquid and the cards that come in are moved by the compositor of Windows, which gets each of them once as a picture with a formula; it stops when another window has the focus, or after 20 seconds without input. What only waits is drawn about 20 times a second.

The first look reads every folder. After that Cleaner asks the journal of the drive which folders changed and reads only those, which takes a fraction of a second. Everything is read again once a week, and on drives that keep no journal.

The list of files stays on the disk and is in memory only while a screen shows it. After two seconds of quiet, and in the tray, Cleaner hands back the memory it does not need at that moment; the tray wakes once every five minutes.

Reading the PC starts while the opening animation plays, so nothing waits for it, and a click or a key skips it. If animations are switched off in Windows, they are off here too.

## Build

On Windows, with Rust installed:

```
cargo build --release
```

From macOS or Linux, `./release.sh` builds the program and the installer into `dist/`. It needs `cargo-xwin` and `makensis`.

On a Mac with Wine, `./preview-mac.sh` opens the interface with a made-up PC inside, for a look without Windows. Nothing real is scanned or removed. Wine draws slowly, so judge the speed on Windows.

`cargo test` runs the tests. They only delete inside folders they make themselves in the temporary folder.

## Release

Every push to `main` is linted, tested and built on Windows, and the installer is tried out there: install, open, uninstall. A tag does the same and then publishes those files as a release.

1. Set the version in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and add it to `CHANGELOG.md`.
2. Write the release text in `.github/release-notes/<version>.md`. Without it, the text is made from the commits.
3. Commit and push to `main`, then push the tag: `git tag 1.0.1 && git push origin 1.0.1`.

The tag has to be the same as the version and point at a commit on `main`. One with a suffix, like `1.1.0-beta1`, becomes a pre-release.

## Licences

The typeface is [Outfit](https://github.com/Outfitio/Outfit-Fonts), under the [SIL Open Font License](licenses/Outfit-OFL.txt).
