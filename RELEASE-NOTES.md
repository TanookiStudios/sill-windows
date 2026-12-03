Sill for Windows 0.2.2 makes sure no screen shows up black.

- **A safety net for black screens:** when a screen first appears, Sill checks it. If the fast capture shows it black but Windows' own screen copy shows something, that screen switches to Windows' copy from then on. The same happens for a screen the fast capture can't start on, or one that never sends a picture. A screen that really is black, like a dark film, is left alone.
- **From 0.2.1:** screens turned to portrait, and screens that send a different size than they announce, show what's there.

If you have 0.1.x or 0.2.x, Sill offers this update by itself.

- **SillSetup.exe** is the installer. Start here. **SillSetup-arm64.exe** is for Windows on ARM PCs.
- **SillHost.exe** and **SillHost-arm64.exe** are there so older copies can update themselves.

Sound isn't in these downloads. Windows will show a blue warning because the program isn't signed yet. Click More info, then Run anyway. If Smart App Control blocks it, see the help page.

Setup steps are at https://sillforwindows.tanookistudios.com
