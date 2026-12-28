<p align="center">
  <img src="assets/banner.png" alt="Notch: music, files, clipboard, video and Android sharing at the top of the Windows screen">
</p>

<p align="center">
  <b><a href="https://github.com/Leozz18/notch/releases/latest/download/Notch.exe">Download Notch.exe</a></b>
  &nbsp;·&nbsp; <a href="README.md">Italiano</a>
</p>

Notch is a small bar at the top of the screen. It shows the current track, opens with a click and steps aside when a window goes full screen. It is a single file, written in Rust and drawn directly by the GPU. **The interface is in Italian only for now.**

## Features

- **Music:** track, cover, progress and volume for any app Windows recognises.
- **Files:** drop files on the notch to keep them handy, then drag them where you need them.
- **Android:** send and receive files with Quick Share, with nothing to install on the phone.
- **Clipboard:** your last 30 copied items, which you can pin. Items that password managers mark as private are not kept.
- **Video:** drop a YouTube link to open an always-on-top player.
- **Timer**, four themes, five accent colours, three sizes and three positions.
- **CMF earbuds:** battery, noise cancellation and transparency, without reaching for your phone. Tested with CMF Buds.

## Install

1. Download [`Notch.exe`](https://github.com/Leozz18/notch/releases/latest/download/Notch.exe) and open it.
2. If Windows shows a warning, choose **More info → Run anyway**. It appears because the app has no paid code signature.
3. If Windows asks for network access, allow it. It is only needed to receive files from your phone.

Requires 64-bit Windows 11. For Quick Share, the phone and the PC must be on the same router, with Bluetooth on.

## Privacy

Notch collects no data. It uses the network only for the YouTube videos you open and for sharing with your phone.

## Build

You need [Rust](https://rustup.rs) and the Visual Studio C++ tools with the Windows SDK.

```powershell
cargo build --release
```

Independent project, not affiliated with Nothing, CMF, Google or Microsoft. Released under the [MIT license](LICENSE).
