Sill for Windows 0.2.1 fixes a second screen that showed up black.

- **Sideways and second screens:** some monitors, often one turned to portrait, hand Windows a picture in a different size than they say they will. Sill trusted the announced size and showed black. It now sizes each screen from the picture it really sends, so All displays and a second screen on its own show what's there.
- **A busy second screen keeps moving** in All displays even while the main screen sits still.
- **Clearer log:** if a screen is ever black again, Send my log now says what each screen sent, which makes it quick to fix.

If you have 0.1.x or 0.2.0, Sill offers this update by itself.

- **SillSetup.exe** is the installer. Start here. **SillSetup-arm64.exe** is for Windows on ARM PCs.
- **SillHost.exe** and **SillHost-arm64.exe** are there so older copies can update themselves.

Sound isn't in these downloads. Windows will show a blue warning because the program isn't signed yet. Click More info, then Run anyway. If Smart App Control blocks it, see the help page.

Setup steps are at https://sillforwindows.tanookistudios.com
