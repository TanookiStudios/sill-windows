# Sill for Windows

Sill for Windows lets the **Sill** app on an iPad or iPhone show your Windows PC's screen and
control it: its whole screen or one window, with the keyboard, trackpad gestures and clipboard. It speaks the
same language as Sill's own Mac app, so the normal Sill app from the App Store works with it as it
is. Nothing needs changing on the iPad.

This is version 0.1, the first working version. Read **What's not done yet** before you rely on it.

## What you need

- A Windows 10 or Windows 11 PC. Its graphics chip has to be able to make HEVC video (also called
  H.265). Almost every PC from 2016 or later can: Intel 6th generation or newer, NVIDIA GTX 950 or
  newer, and AMD RX 400 or newer.
- An iPad or iPhone with the **Sill** app from the App Store.
- Both on the **same Wi‑Fi network**.

## Install it

Go to **https://sillforwindows.tanookistudios.com** on the Windows PC and click **Download for
Windows**. That gets `SillSetup.exe`, the installer. It sets up the firewall for you, adds Sill to the
Start menu, and can start it when you sign in.

If you'd rather not install anything, the same page has **Single program**, which gets
`SillHost.exe`. Put it in any folder and run it from there. The steps below use that one.

## Start it the first time

1. Double-click **SillHost.exe**.
2. Windows may show a blue box that says **"Windows protected your PC"**. That's because the program
   isn't signed by a company yet. Click **More info**, then **Run anyway**.
3. Windows may ask whether to let **SillHost** use the network ("Windows Defender Firewall has
   blocked some features"). Tick **Private networks** and click **Allow access**. If you skip this,
   the iPad won't be able to find the PC.
4. Two windows open. The black one is Sill itself: leave it open the whole time you use Sill, because
   closing it stops Sill. The white one, **Pair with Sill**, shows a big **QR code** (a square of
   black and white blocks) and a **12-digit code**. That's how you pair the iPad.
5. Within about 10 seconds the black window should say **Picture check passed**. That means this PC
   can capture its screen and make the video.

If something goes wrong, read the last lines of the black window: they say what happened in plain
words. Everything it says is also saved in **Sill-log.txt**, next to SillHost.exe. Your pairing code
is never saved there.

## Pair the iPad (once)

1. Open **Sill** on the iPad. Your PC appears in the list by its name, with **Not paired** under it.
2. Tap the PC's name. The iPad opens its camera.
3. Point the camera at the QR code in the white window on the PC. In a moment the iPad says it's
   paired and shows the PC's screen, and the white window goes away.
   - If the camera won't read the code, tap **Enter Code Instead** on the iPad and type the 12 digits
     shown under the QR code.
   - A code works once, for 5 minutes. After that the window shows a new one by itself.
   - If you closed the white window, tapping the PC's name on the iPad brings it back.
4. From now on, tap the PC's name and it connects straight away. No code needed.

## Using it

Use Sill just as you would with a Mac. Its trackpad, taps, right-clicks, scrolling and typing all
reach Windows, and a keyboard attached to the iPad works too. Holding a key down repeats it.

- **One window instead of the whole screen.** Open **Apps** on the iPad. Your open windows are
  there with little pictures, and tapping one brings it to the front and shows just that window.
  Windows shows it by showing that part of the screen, so if something else covers it on the PC, you
  see what's covering it. If you minimize it, the picture waits until it's back. **Desktop** goes back to
  the whole screen.
- **Other apps.** **Apps** also lists what's in your Start menu. Tap one to open it, and its window
  streams. Store apps aren't in that list, but their windows are once they're open.
- **A second monitor.** Extra monitors appear in **Apps** as Display 2, Display 3 and so on.
- **Copy and paste.** With **Share Clipboard** on in the iPad's Settings, text you copy on either
  one can be pasted on the other.
- **Menus.** The **Menus** button in Sill's bar shows the menus of the window you're using, and
  tapping an item chooses it on the PC. This works for programs with classic Windows menus, such as
  Device Manager, Notepad++, 7-Zip, Audacity and FileZilla. Most newer apps, like Chrome, Office,
  File Explorer and the new Notepad, draw their own menus, and Windows gives no way to read those,
  so Sill says so instead. Programs running as administrator can't be controlled this way either.
- **Sound isn't in the downloads.** The code for it is here, but it's only included if you build the
  program yourself with `cargo build --release --features sound`. Windows has no built-in encoder for
  the format Sill needs, and the free one's license doesn't cover the AAC patents.
- **Quality.** The iPad's Settings panel changes quality, resolution and frame rate. Sill remembers
  them.
- **Away from home.** A paired iPad can reach the PC through Tailscale or another VPN. There's nothing to
  turn on: Sill tells the iPad its addresses when they connect at home.

Three- and four-finger trackpad gestures do this:

| Gesture             | On Windows                                       |
|---------------------|--------------------------------------------------|
| Swipe up            | Task View (all your windows)                     |
| Swipe down          | Back to the previous window (Alt+Tab)            |
| Swipe left or right | The next or previous virtual desktop             |
| Pinch in            | Start                                            |
| Spread out          | Show the desktop                                 |

Mac keys become Windows keys like this:

| On the iPad keyboard      | On Windows                         |
|---------------------------|------------------------------------|
| Command (⌘)               | Ctrl                               |
| Control (⌃)               | Ctrl                               |
| Option (⌥)                | Alt                                |
| Shift (⇧)                 | Shift                              |
| Command-Space             | the Windows key (Start and search) |
| Delete (⌫)                | Backspace                          |
| Forward Delete (⌦)        | Delete                             |
| Return, Tab, Esc, arrows, F1–F12, Home, End, Page Up, Page Down | the same keys |

So ⌘C copies, ⌘V pastes, ⌘Z undoes, ⌘S saves, and ⌥Tab switches windows, just as Ctrl+C,
Ctrl+V, Ctrl+Z, Ctrl+S and Alt+Tab do on Windows.

To stop, click the black window on the PC and press **Ctrl+C**, or close it. The iPad then says
the PC quit.

## Updates

Sill for Windows looks for a new version when it starts and twice a day after that. When there is
one, it downloads it, checks it against the fingerprint GitHub publishes for it, and then shows a
small window with **Update now** and **Later**. It only asks while no iPad or iPhone is connected.
**Update now** puts the new version in place and starts Sill again. If you installed Sill with
SillSetup.exe, Windows asks for permission first, as it does for any installer. To turn update
checks off, start Sill with `--no-update-check`.

## About Maddie

Sill for Windows is free. **About Maddie** in the Start menu (or `SillHost --about`) shows a short
note from me with a **Support my work** button. After you've used Sill a few times, the same note
shows once when Sill starts, with **Maybe later** and **Don't ask again**. It never shows while an
iPad or iPhone is connected.

## If something goes wrong

- **Windows says "Smart App Control blocked an app that may be unsafe"** and there's no Run anyway
  button. Smart App Control only lets signed programs run, and Sill for Windows isn't signed yet.
  The only way past it today is to turn Smart App Control off: open **Start**, type **Smart App
  Control**, open it, and choose **Off**. Think first: on many PCs it can't be turned back on without
  reinstalling Windows. A signed version would fix this properly.
- **An HDR screen looks too bright on the iPad.** From 0.1.2 Sill converts an HDR screen's picture
  for the device, using the **SDR content brightness** in Windows' display settings as white. The
  black window says so when it does. If the picture is still too bright or too dark, send the log.
- **The PC isn't in the iPad's list.** Check both are on the same Wi‑Fi. If the black window says
  Windows calls this network **Public**, open **Settings**, then **Network & internet**, then **Wi‑Fi**
  (or **Ethernet**), then your network's properties, and choose **Private network**. Then check the firewall:
  open the **Start** menu, type **Allow an app through Windows Firewall**, open it, click
  **Change settings**, find **SillHost** in the list, and tick both boxes next to it. Click **OK**
  and restart SillHost.
- **The PC is listed but tapping it does nothing, or it says it couldn't connect.** Same firewall
  fix as above. Also make sure the black window is still open on the PC.
- **The black window says Picture check FAILED, or the iPad connects but stays black.** The line
  says why. "no hardware HEVC (H.265) encoder" means this PC's graphics chip can't make the video
  Sill needs.
- **The picture freezes when a "Do you want to allow this app to make changes" box appears, or on
  the lock screen.** Windows hides those screens from every screen-sharing program. The picture
  comes back once they're gone.
- **Clicks don't work in one particular window.** That window belongs to a program running as
  administrator. Windows doesn't let normal programs click into those. Right-click SillHost.exe
  and choose **Run as administrator** if you need to control them.
- **To unpair every iPad and iPhone,** open the folder with SillHost.exe, click the address bar,
  type `cmd` and press Enter. In the window that opens, type `SillHost --forget-devices` and press
  Enter. Each device pairs again with a new code next time.

## What's not done yet

- Menus of apps that draw their own instead of using Windows' classic menus (see **Menus** above).
- Images on the clipboard: text only, as in Sill itself.
- The Windows lock screen and administrator prompts: Windows keeps those from every screen-sharing
  program, so the picture waits until they're gone. You can't unlock the PC from the iPad. While the
  PC is locked, the iPad gets no windows, sound or clipboard, and can't open or close anything.
- Pairing by USB cable isn't set up the way the Mac does it. The iPad may still find the PC over the
  cable if Apple's Windows app (Apple Devices, from the Microsoft Store) is installed, but that's
  untested. Reaching the PC over the open internet without a VPN isn't possible, as with Sill on a Mac.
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
