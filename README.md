# Sill for Windows

Sill for Windows lets the **Sill** app on an iPad or iPhone show your Windows PC's screen and
control it: the whole screen, one window, or every monitor at once, with touch, the trackpad,
gestures, the keyboard, menus and the clipboard. It speaks the same language as Sill's own Mac app,
so the normal Sill app from the App Store works with it as it is. Nothing needs changing on the iPad.

It's an independent project, built to work with [Sill](https://getsill.app) by Noah Saffer, but not
made, endorsed or supported by Sill's developer. Help and downloads:
**https://sillforwindows.tanookistudios.com**.

## What you need

- A Windows 10 or Windows 11 PC, on an Intel, AMD or ARM processor. A graphics chip that can make
  HEVC video (also called H.265) gives the best picture: almost every PC from 2016 or later can
  (Intel 6th generation or newer, NVIDIA GTX 950 or newer, AMD RX 400 or newer). Without one, Sill
  uses Windows' own software encoder, at a smaller picture and 30 frames a second.
- An iPad or iPhone with the **Sill** app from the App Store.
- Both on the **same Wi‑Fi network**.

## Install it

Go to **https://sillforwindows.tanookistudios.com** on the Windows PC and click **Download for
Windows**. That gets `SillSetup.exe`. Run it. It installs just for you, with no administrator
needed, adds Sill to the Start menu, and starts Sill when you sign in to Windows.

1. Windows may show a blue box that says **"Windows protected your PC"**. That's because the program
   isn't signed by a company yet. Click **More info**, then **Run anyway**.
2. The first time Sill starts, Windows may ask whether to let it use the network. Tick **Private
   networks** and click **Allow access**. If you skip this, the iPad won't find the PC.
3. Sill's pink icon appears by the clock, and a window called **Pair with Sill** shows a big
   **QR code** and a **12-digit code**. That's how you pair the iPad.

(`SillHost.exe` on its own is still in each release, so copies that were never installed can update.)

## Pair the iPad (once)

1. Open **Sill** on the iPad. Your PC appears in the list by its name, with **Not paired** under it.
2. Tap the PC's name. The iPad opens its camera.
3. Point the camera at the QR code. In a moment the iPad says it's paired and shows the PC's screen.
   - If the camera won't read the code, tap **Enter Code Instead** on the iPad and type the 12 digits.
   - A code works once, for 5 minutes. After that the window shows a new one by itself.
   - To pair another device later, click Sill's icon by the clock and choose **Pair an iPad or iPhone**.
4. From now on, tap the PC's name and it connects straight away. No code needed.

## Sill's icon by the clock

Sill runs quietly in the background. Click its icon by the clock (it may be under the little arrow)
for everything: **Devices** (disconnect one, or unpair one or all), **Pair an iPad or iPhone**,
**Make this network Private** (when Windows calls it Public, which hides the PC), **Check the
picture**, **Settings**, **Check for updates**, **Go back to the last version**, **Send my log**,
**Show the log**, **About Maddie**, and **Quit Sill**. A notification says when a device connects.

## Using it

Use Sill just as you would with a Mac. Taps, the trackpad, right-clicks, scrolling and typing all
reach Windows, and a keyboard attached to the iPad works too. Holding a key down repeats it.

- **One window instead of the whole screen.** Open **Apps** on the iPad. Your open windows are
  there with little pictures, and tapping one brings it to the front and shows just that window.
- **Other monitors.** Extra monitors appear in **Apps** as Display 2, Display 3 and so on, and
  **All displays** shows every monitor side by side. Sideways (portrait) monitors are turned upright.
- **Other apps.** **Apps** also lists what's in your Start menu. Tap one to open it.
- **Copy and paste.** With **Share Clipboard** on in the iPad's Settings, text you copy on either
  one can be pasted on the other.
- **Menus.** The **Menus** button in Sill's bar shows the menus of the window you're using, for
  programs with classic Windows menus (Device Manager, Notepad++, 7-Zip, Audacity, FileZilla). Most
  newer apps draw their own menus, which Windows gives no way to read.
- **Quality.** The iPad's Settings panel changes quality, resolution and frame rate (60, or 120 for
  iPads with ProMotion screens). **Prioritize Speed** there gives the lowest delay, for games; off, the
  encoder takes a little longer for a better picture. On weak Wi‑Fi, Sill lowers the quality by itself
  until the picture keeps up, and raises it again when it can.
- **HDR screens** are converted for the iPad, using the **SDR content brightness** in Windows'
  display settings as white.
- **Away from home.** A paired iPad can reach the PC through Tailscale or another VPN. There's nothing
  to turn on.
- **Sound isn't in the downloads.** The code for it is here, but it's only included if you build the
  program yourself with `cargo build --release --features sound`. Windows has no built-in encoder for
  the format Sill needs, and the free one's license doesn't cover the AAC patents.

## Settings

Click Sill's icon by the clock and choose **Settings** (or **Sill for Windows settings** in the
Start menu):

- **Start Sill when I sign in to Windows**, **Keep the PC awake while a device is connected**, and
  **Show a notification when a device connects**.
- **Language**: English, Español or Deutsch, or the same as Windows.
- **Show the PC's mouse pointer in the picture**, for apps where the iPad's own pointer isn't enough.
- **Taps and Apple Pencil act as** a mouse, Windows touch (for touch apps and pinch-zoom), or a pen
  (for drawing apps, which then ignore your palm). Sill's app doesn't send Pencil pressure, so a pen
  draws at one steady pressure.
- **The Command key acts as** Ctrl or the Windows key, and **Command-Space opens** Start, Search, or
  nothing (Ctrl+Space).
- **Trackpad gestures**: what each three- or four-finger swipe and pinch does: Task View, the last
  app, virtual desktops, Start, the desktop, snapping, maximizing, minimizing or closing a window, a
  screenshot, or nothing.
- **Update automatically while no device is connected**, and **Get test versions before everyone else**.
- **Show the lock screen and Windows' permission prompts** (see below).

Keys go in by where they are on the keyboard, as a real keyboard's do, so Windows' own keyboard
layout decides what they type: set Windows to the same layout as your iPad's keyboard. Typed text
(including from the on-screen keyboard) arrives exactly as typed, whatever the layout.

| On the iPad keyboard      | On Windows (as set)                |
|---------------------------|------------------------------------|
| Command (⌘)               | Ctrl, or the Windows key           |
| Control (⌃)               | Ctrl                               |
| Option (⌥)                | Alt                                |
| Shift (⇧)                 | Shift                              |
| Command-Space             | Start, Search, or Ctrl+Space       |
| Delete (⌫)                | Backspace                          |
| Forward Delete (⌦)        | Delete                             |
| Return, Tab, Esc, arrows, F1–F12, Home, End, Page Up, Page Down | the same keys |

## The lock screen and permission prompts

Windows hides the lock screen and its "Do you want to allow this app to make changes" prompts from
ordinary screen-sharing programs. With **Show the lock screen and Windows' permission prompts** on,
Sill installs a small helper that runs with Windows' own permissions (Windows asks you once), and
the iPad shows those screens and can type into them, including your PC's password. Only devices
you've paired can use it. Turning the setting off removes the helper.

## Updates

Sill looks for a new version when it starts and twice a day after that. When there is one, it
downloads it, checks it against the fingerprint GitHub publishes for it, and offers it with **Update
now** and **Later**, only while no iPad or iPhone is connected. With **Update automatically** on, it
installs quietly instead. After an update, a short window says what's new. **Go back to the last
version** in the menu undoes an update, and that version isn't offered again until a newer one comes
out. **Get test versions** offers test releases too. To turn update checks off entirely, start Sill
with `--no-update-check`.

## About Maddie

Sill for Windows is free. **About Maddie** in the menu and the Start menu shows a short note from me
with a **Support my work** button. After you've used Sill a few times, the same note shows once when
Sill starts, with **Maybe later** and **Don't ask again**. It never shows while a device is connected.

## If something goes wrong

The [help page](https://sillforwindows.tanookistudios.com/help.html) covers the common problems. The
quickest way to report one is **Send my log** in Sill's menu: it opens the bug form with your
details filled in and shows you the log file to attach. Your pairing code is never in the log.

- **Smart App Control blocked it**, with no Run anyway button: Smart App Control only lets signed
  programs run, and Sill for Windows isn't signed yet. The only way past it today is to turn it off
  (Start, type **Smart App Control**, choose **Off**). On many PCs it can't be turned back on without
  reinstalling Windows, so think first.
- **The PC isn't in the iPad's list**: check both are on the same Wi‑Fi, then choose **Make this
  network Private** in Sill's menu if it's there.
- **The picture is black**: choose **Check the picture** in Sill's menu. It says why in plain words.
- **Clicks don't work in one window**: that window belongs to a program running as administrator,
  which Windows doesn't let other programs click into.

## Thanks

- **Noah Saffer**, for Sill, its open protocol and the iPad app this works with.
- **The first person to test it on a real PC**, who found the second-monitor, HDR and sideways-screen bugs
  and checked every fix. (Name added with their OK.)
- Everyone who sends a bug report. Each one makes it better for the next person.

## What's not done yet

- Menus of apps that draw their own instead of using Windows' classic menus.
- Images on the clipboard, Apple Pencil pressure, and game controllers: Sill's iPad app doesn't send
  them, so they need Sill itself to add them first.
- Pairing by USB cable isn't set up the way the Mac does it. The iPad may still find the PC over the
  cable if Apple's Windows app (Apple Devices, from the Microsoft Store) is installed, but that's
  untested. Reaching the PC over the open internet without a VPN isn't possible, as with Sill on a Mac.
- Sound, in the downloads (see **Using it**).
- A signed program, so Windows still shows its blue warning the first time.

## What has been tested, and how

**Nobody has run this on a real PC with a real iPad yet.** One piece is still unproven anywhere: the
step on the PC's graphics chip that turns the captured screen into HEVC video (the color conversion
and the hardware encoder). It needs a real graphics chip, so its first real run will be on your PC.
Two independent reviews compared that code with Microsoft's documentation and with Chromium, FFmpeg
and others, and fixed what they found. `MORNING.md` is the test sheet.

Everything else has run for real. Sound and windows on your PC are the other things to try,
because sound capture needs a sound card and streaming one window needs the graphics chip.

- **The real Sill app (version 0.6.1 built from Sill's source, on a simulated iPad) against this
  program.** It found the program over Bonjour, showed it as Not paired, asked to pair, took the code,
  connected, and showed real HEVC video at 1920×1080 and 2560×1440, including frames split into
  slices and video from Apple's hardware encoder. Its taps, trackpad, scrolling, typing, keys and
  gestures all arrived correctly. Its Apps drawer showed windows, thumbnails, icons and apps. Its
  Settings panel changed and saved settings. It decoded and played the sound. It reconnected from
  its list with no code, and when the program quit it said so properly. Video and sound came from
  test sources on a Mac, not from Windows.
- **Real input on real Windows.** GitHub's Windows machine has a real desktop. Tests send a device's
  input through the running SillHost.exe and read back what a real window received: a left click on
  the exact spot, a right click, the wheel, typing with an accent and an emoji, Command-A, Backspace,
  an arrow key, Shift, and a held key repeating.
- **The rest of the PC side on real Windows:** the list of real windows with their names, thumbnails
  and icons, 152 Start menu apps, the clipboard both ways, the PC's own pointer position, and
  full screen, minimize and close on a real window. A closed window falls back to the Desktop.
- **Screen capture on real Windows**, as far as one image into memory.
- **The pairing window on real Windows**, photographed, with the QR code in the photo read by a
  standard QR reader.
- **Bonjour on real Windows.** A separate Bonjour client saw the name, port, addresses and both
  TXT keys.
- **The installer on real Windows.** It installed, added its firewall rule, and uninstalled cleanly.
- **Pairing, sessions, and keeping the identity across a restart on real Windows.**
- **The sound encoder against Apple's decoder.** A 440 Hz tone at 0.300 came back at 0.300, with nothing
  at other frequencies.
- **The wire format against Sill's own code.** The `conformance` folder builds Sill's Swift protocol code.
  Every message this program sends matches its bytes, every message an iPad sends decodes here, and
  Sill's own decoders accept what this program writes, including the signed kind 18.

## For developers

The host is Rust. Everything platform-specific is behind `cfg(windows)`; on other systems it builds
with a stand-in video source, which is what the tests use.

- `cargo test --features sound`: unit tests, the conformance tests against `tests/fixtures/swift`, and the
  end-to-end test that runs the real program.
- `cd conformance && swift run SillConformance dump ../tests/fixtures/swift`: fresh fixtures from
  Sill's Swift code (macOS; `SILL_PATH` points at a checkout of
  [Saffsanity/sill](https://github.com/Saffsanity/sill), default `../../sill-reference`).
- `swift run SillConformance check ../tests/fixtures/rust`: Sill's decoders over what Rust wrote.
- `swift run SillConformance dial PORT CODEFILE`: a device's side over Network.framework against a
  running host started with `SILL_TEST_CODE_FILE=CODEFILE`.
- `SillHost --check` tests screen capture and the encoder, then exits.
- `SILL_TEST_VIDEO=clip.hevc` (not on Windows) plays an Annex B file with access unit delimiters
  through the same conversion and fan-out as the encoder's output, for testing with the real app.
- `SILL_HOME` moves the whole storage folder (identity and paired devices), so a test never
  touches a real one. Normally it's `%LOCALAPPDATA%\Sill`, with the private key sealed by Windows
  (DPAPI) so only your Windows account can read it.

The source files: `src/protocol.rs` (the wire format), `src/pairing.rs` (codes, proofs, the
pairing window), `src/identity.rs` (the key, the certificate, paired devices), `src/tls.rs` and
`src/server.rs` (the network door and sessions), `src/video/` (capture and HEVC), `src/input.rs`
(clicks, keys, gestures), `src/catalog.rs` and `src/catalog_windows.rs` (windows, thumbnails,
apps), `src/clipboard.rs`, `src/audio.rs` (sound), `src/cursor.rs` (pointer shapes), `src/net.rs`
(addresses), `src/mdns.rs` (Bonjour), `src/pair_window.rs` (the QR window), and `src/log.rs`.

## Credits and license

Sill is by its authors at [github.com/Saffsanity/sill](https://github.com/Saffsanity/sill), under the
Apache License 2.0. This program is a separate Windows host written to work with Sill's iOS app; it
contains no code from Sill's apps, but its protocol follows Sill's design and its tests build
Sill's code as the reference. Licensed under the Apache License 2.0 (see `LICENSE`).

Sound uses the Fraunhofer FDK AAC library, under its own license (see `THIRD-PARTY-NOTICES.txt`). It
is only compiled with `--features sound`, is not in the published downloads, and its license grants
no patent rights, so check the AAC patent terms before distributing a build with it.

This is an independent project, not made, endorsed or supported by Sill's developer.
That license gives no patent rights: AAC patents are licensed separately, which matters if this
program is ever given or sold to other people.
