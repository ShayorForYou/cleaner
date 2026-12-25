# Changelog

## [1.2.0]

- A new look in honey: warm light and dark themes, a colour for every kind of thing, cards with depth, and a new icon.
- It moves: light drifts behind the window, the drive is a glass ball with liquid as high as the drive is full, cards come in one after the other, icons fly to their page, and everything answers the pointer. With animations switched off in Windows, all of this stands still.
- The compositor of Windows does most of that by itself, and only what changed is painted. A window at rest takes no processor time.
- Looking again reads only the folders that changed, by the journal that Windows keeps of its drives. Once a week, and on drives without a journal, everything is read.
- Opening the program no longer reads the drives again. What the last look found is kept on the disk and shown at once; it looks again once a day, or with *Look again* on the first screen or F5.
- A smaller window, 700 by 520 at first and down to 640 by 500, with everything on it: what can go, one suggestion, all ten tools and the week.
- Every screen arranges itself by the size of the window. A larger first screen shows more suggestions, larger tools and the week as a chart; lists become tables with columns; the clean-up shows what is chosen beside its list; settings stand in up to three columns.
- The inner screens are designed anew: one surface with sections and quiet lines, startup entries for you apart from those for everyone, and the dials of the system beside its list.
- Every screen is tidier and tighter: one bar for the clean-up, the storage legend beside its ring, settings that fit without scrolling.
- Far less memory while nothing happens: the list of files stays on the disk until a screen needs it, and a window left alone, or in the tray, hands back what it does not need.
- Far less work for the processor: only what moves or answers the pointer is drawn again, the system screen looks every two and a half seconds, and the background stands still after 20 seconds without input.
- *Empty Recycle Bin* is always on the first screen, with the size of what is in it, and asks before it empties. The size is looked at again whenever the window comes to the front.
- *Select all* above every list of files, which after a search takes only what was found. Until now only Ctrl+A did that.
- Fixed: the Recycle Bin could be emptied a second time from its suggestion while it was still being emptied. The suggestion now goes at once and comes back only if Windows refuses.
- Fixed: a startup entry could be switched, a folder asked for, and an app or its uninstaller opened several times by pressing quickly.
- Fixed: sizes from before a clean could come back when a scan ended after it; they are taken again.
- Fixed: a press meant for one suggestion could hit the next one that had just moved into its place.

## [1.1.0]

- Updates from inside the program: *Settings › Version* shows the version, looks for a new one and installs it. By itself it looks once a day; that can be switched off. Every download is compared with the checksum of its release.
- The window can be made much smaller, down to 660 by 540, and every edge and corner can be gripped. Screens rearrange themselves in narrow and low windows.
- Round window corners, also where Windows does not make them itself.
- Work goes on in the background: *Hide* moves a clean into a ribbon at the top that shows how far it is. Pressed, it lists everything that runs or waits, with a way to stop each.
- Several things can be asked for at once. One removes and one reads at the same time; the rest waits in line.
- Files that are on their way to the Recycle Bin say so, and are found again by their path after a new scan.
- Preview before anything goes: pictures, films, documents, the beginning of texts, and what is inside a folder or an entry of the clean-up list. From there a file can be opened, shown in its folder or removed.
- Quitting in the middle of a clean asks first.
- Easier on battery: fewer threads there, energy-saving cores, and half the frames for anything that only waits or breathes.

## [1.0.1]

- The program is now called Cleaner; 1.0.0 was called Cleanify.
- The installer closes only its own running copy, whatever other programs are called.

## [1.0.0]

The first version of Cleaner for Windows.

- Cleans temporary files, browser and app caches, thumbnails and crash reports. Graphics caches, old logs, Windows leftovers, the Recycle Bin, recent items, developer caches and empty folders can be added by choice.
- Cleans by itself every day, week or month, or when the drive is nearly full.
- Suggests what is worth doing, one card at a time.
- Finds large files, duplicates, old downloads, screenshots and installers.
- Shows what takes the room, what was freed, and how busy the PC is.
- Removes apps and chooses what starts with Windows.
- Light and dark, or like Windows.
- Opens with one sweep of the broom, then makes way for the first screen. About a second, and a click skips it.
