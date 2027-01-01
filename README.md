<h1 align="center">Notch</h1>

<p align="center">
  <b>A dynamic notch for Windows 11.</b><br>
  Music, app volumes, files, clipboard, timers, earbuds and Android sharing, at the top of your screen.
</p>

<p align="center">
  <img src="assets/en/demo.gif" width="748" alt="Notch opens with a click: music, app volumes, earbuds, timer, files and calendar">
</p>

<p align="center">
  <a href="https://github.com/Leozz18/notch/releases/latest"><img src="https://img.shields.io/github/v/release/Leozz18/notch?style=flat-square&label=release&color=d71921" alt="Latest release"></a>
  <a href="https://github.com/Leozz18/notch/actions/workflows/build.yml"><img src="https://img.shields.io/github/actions/workflow/status/Leozz18/notch/build.yml?branch=main&style=flat-square&label=build" alt="Build status"></a>
  <img src="https://img.shields.io/badge/Windows-11-111?style=flat-square" alt="Windows 11">
  <img src="https://img.shields.io/badge/Rust-2024-111?style=flat-square" alt="Rust 2024">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-111?style=flat-square" alt="MIT license"></a>
</p>

<p align="center">
  <b><a href="https://github.com/Leozz18/notch/releases/latest/download/Notch.exe">Download Notch.exe</a></b>
  &nbsp;·&nbsp; <a href="#features">Features</a>
  &nbsp;·&nbsp; <a href="#sharing-with-android">Android</a>
  &nbsp;·&nbsp; <a href="README.it.md">Italiano</a>
</p>

Notch is a small bar at the top of the screen. It shows the current track, opens with a click and steps aside when a window goes full screen.

- **Small.** One file of about 1 MB, with nothing to install.
- **Light.** Written in Rust and drawn by the GPU. It sleeps when nothing is happening.
- **Private.** No account, no data collection.

## Features

<table>
  <tr>
    <td width="50%"><img src="assets/en/musica.png" alt="Music tab"><br><b>Music</b><br>Track, cover, progress and volume for any app Windows recognises, such as Spotify or your browser.</td>
    <td width="50%"><img src="assets/en/file.png" alt="Files tab"><br><b>Files</b><br>Drop files on the notch to keep them handy, then drag them where you need them.</td>
  </tr>
  <tr>
    <td><img src="assets/en/telefono.png" alt="Request from the phone and sending to the phone"><br><b>Android</b><br>Send and receive files with Quick Share, with nothing to install on the phone.</td>
    <td><img src="assets/en/appunti.png" alt="Clipboard tab"><br><b>Clipboard</b><br>Your last 30 copied items, which you can pin. Items that password managers mark as private are not kept.</td>
  </tr>
  <tr>
    <td><img src="assets/en/timer.png" alt="Timer tab"><br><b>Timer</b><br>Up to five at once, each with its own colour and, if you like, a name. From 5 seconds to 3 hours, with a chime at the end.</td>
    <td><img src="assets/en/cuffie.png" alt="Earbuds tab"><br><b>Earbuds</b><br>Battery, noise cancelling and transparency, without reaching for your phone. Nothing and CMF; Sony and Galaxy Buds in a <a href="https://github.com/Leozz18/notch/releases/tag/v1.4.0-cuffie">test version</a>.</td>
  </tr>
</table>

<p align="center"><img src="assets/en/calendario.png" width="480" alt="Calendar"></p>

**Calendar.** Click the time at the top right. Scroll through the months with the wheel; each day shows its week number and how far it is from today.

<p align="center"><img src="assets/en/volumi.png" width="480" alt="App volumes"></p>

**Volumes.** Click the speaker at the top to adjust or mute each app that uses audio. The brighter dots move with the sound, so you can see at once what is playing.

**Earbuds.** The tab shows only what your earbuds can do. Nothing and CMF are tested with CMF Buds. **Sony and Galaxy Buds are in testing**, in a [separate version](https://github.com/Leozz18/notch/releases/tag/v1.4.0-cuffie): the connection follows protocols already worked out by others, but it has not been checked on real devices yet. If you own a pair, [tell us how it goes](https://github.com/Leozz18/notch/issues) and include the model.

**Video.** Drop a YouTube link on the notch to open an always-on-top player that you can move and resize freely.

<details>
<summary>Watch a 30-second video (Italian interface)</summary>

https://github.com/user-attachments/assets/4d03fd4d-9108-4452-af7c-f784dc00e710

</details>

**Look.** Four themes, five colours, three sizes and three positions. You can turn off the features you don't use.

**Language.** English or Italian: you choose the first time you open it, and you can change it any time in the settings.

<p align="center"><img src="assets/en/lingua.png" width="480" alt="Language choice on first launch"></p>

<p align="center"><img src="assets/en/impostazioni.png" width="620" alt="Settings window"></p>

## Install

1. Download [`Notch.exe`](https://github.com/Leozz18/notch/releases/latest/download/Notch.exe) and put it in any folder.
2. Open it. If Windows shows a warning, choose **More info → Run anyway**. It appears because the app has no paid code signature.
3. Choose your language.
4. If Windows asks for network access, allow it. It is only needed to receive files from your phone.

While Notch is running, its icon sits near the clock. Right-click the icon or the notch to open the settings or quit. To remove it, turn off **Start with Windows** if you had turned it on, quit it, then delete the file and the `%LOCALAPPDATA%\Notch` folder.

**Requirements:** 64-bit Windows 11. The player uses WebView2, which is already part of the system.

## Sharing with Android

The phone and the PC must be connected to the same router, with Bluetooth on.

| From phone to PC | From PC to phone |
|:--|:--|
| Tap **Share → Quick Share** | Drag a file onto the notch and drop it on **Send to phone** |
| Pick the name of your PC | Pick the phone, or scan the QR code |
| Check the code and press **Accept** on the notch | Confirm on the phone |

Received files go to Downloads. The transfer is encrypted and stays on your home network. In **Settings → Phone** you choose who can find the PC. Folders can't be sent.

## Performance

When nothing is happening the app sleeps: it runs no periodic checks in the background, and features you turn off use no resources. Measured on a PC with a 144 Hz display:

| | |
|:--|:--|
| CPU at rest | less than 1% of one core |
| Memory | about 40 to 75 MB |
| Animations | one frame every 6.9 ms, or 144 per second |

Playing a video uses more, because it starts the browser engine. The engine shuts down completely when you close the player.

## Privacy

Notch collects no data and needs no account. It uses the network only for the YouTube videos you open and for sharing with your phone. Settings, the file list and pinned clipboard items stay on the PC, in `%LOCALAPPDATA%\Notch`; items that are not pinned disappear when you quit.

## Build

You need [Rust](https://rustup.rs) and the Visual Studio C++ tools with the Windows SDK.

```powershell
git clone https://github.com/Leozz18/notch
cd notch
cargo build --release
```

The program is in `target\release\notch.exe`. `cargo test` runs the tests, and `notch.exe --demo --pin` opens a demo with made-up data.

<details>
<summary>How the code is organised</summary>

| File | Purpose |
|:--|:--|
| `main.rs`, `app.rs` | window, state and drawing of the notch |
| `gfx.rs`, `dots.rs`, `anim.rs` | Direct2D, dot-matrix characters, springs |
| `media.rs`, `audio.rs` | music, volume |
| `buds.rs`, `sony.rs`, `samsung.rs` | earbuds connection, one protocol per brand |
| `files.rs`, `clip.rs`, `link.rs` | drag and drop, clipboard, link detection |
| `video.rs`, `video.html` | YouTube player |
| `quick.rs`, `radar.rs`, `share.rs` | Quick Share protocol, phone discovery, transfers |
| `crypto.rs`, `proto.rs` | encryption through Windows functions, messages |
| `timer.rs`, `chime.rs` | countdown, sound |
| `mixer.rs`, `sessions.rs` | app volumes, Windows audio sessions |
| `calendar.rs` | calendar and holidays |
| `tray.rs` | icon near the clock |
| `panel.rs`, `settings.rs`, `lang.rs` | settings, languages |

</details>

Found a bug or have an idea? [Open an issue](https://github.com/Leozz18/notch/issues).

## Credits

- [V-Notch](https://github.com/w0otdev/V-Notch), where the idea came from.
- [NearDrop](https://github.com/grishka/NearDrop), for its public description of the Quick Share protocol.
- The libraries listed in [THIRD-PARTY.md](THIRD-PARTY.md).

Independent project, not affiliated with Nothing, CMF, Sony, Samsung, Google or Microsoft. Trademarks belong to their owners.

Released under the [MIT license](LICENSE).
