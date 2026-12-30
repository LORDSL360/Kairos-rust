<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo-dark.png">
    <img src="docs/media/logo-light.png" alt="Kairos" width="360">
  </picture>
</p>

<h3 align="center">Instant replay, an editor and game tools for Windows. Rewritten in Rust to be as light as it gets.</h3>

<p align="center"><b>English</b> · <a href="docs/README.ar.md">العربية</a></p>

This is a full rewrite in Rust of [Kairos by BasilForge](https://github.com/BasilForge/Kairos). It does the same job without libobs, FFmpeg or .NET:
it talks to Windows and your graphics card directly.

<p align="center"><img src="docs/media/screens/status-en.webp" alt="The Status page: the instant replay is on, with what it costs under it" width="820"></p>

| Library | Editor |
|---|---|
| ![The library, by day and by game](docs/media/screens/library-en.webp) | ![The editor with layers, captions and effects](docs/media/screens/studio-en.webp) |

## Why it is light

- **Recording is its own small program.** `Kairos.exe` holds the replay, the hotkeys and the tray icon. The window, the library and the editor are `KairosStudio.exe`, which leaves memory when you close it.
- **Pictures stay on the graphics card.** The screen is taken once per recorded frame, converted and encoded on the card's own video encoder (NVIDIA, AMD or Intel). Nothing is copied through RAM.
- **The replay lives on the disk,** encrypted, not in RAM (RAM is a choice).
- **It sleeps when there is nothing to do.** With *Only record while gaming* on, everything is released when no game is in front.
- **The game goes first.** You get exactly the quality you chose. Only when a game needs the whole graphics card does Kairos encode with less effort, and if pictures are still lost, take every other frame; your quality comes back by itself (you can turn this off).
- **Recording puts nothing into your game.** Only the ReShade looks do, in the folder of a game you add yourself, and they are taken out again when you remove it or uninstall.

## Measured

On a Core i7-12700K with an RTX 5070, Windows 11, recording the desktop at 2560×1440, 60 fps, H.264 High, with five sound tracks and the replay on the disk (`Kairos.exe --self-test`):

| | |
|---|---|
| CPU | 0.3 to 0.5 % of the whole CPU (7 to 11 % of one core) |
| Graphics card, 3D | 1.4 % |
| Graphics card, video encoder | 30 % (a separate part of the card) |
| Memory in use | 19 MB, after the first seconds (the driver reserves about 400 MB more that it does not keep in use) |
| A game that already fills the card (some 225 FPS) | runs about 4 % slower at *Best quality*, about 3 % while Kairos holds back (`--self-test --only cost`) |
| Pictures lost | 0 of 602, and 0 of 1,282 in a real game at 100 % of the card |
| Saving a clip | about 0.2 s, bit for bit what was recorded |

With no game in front and *Only record while gaming* on, nothing is captured or encoded. Your numbers depend on your hardware and on how many apps play sound.

## What it does

- **Instant replay** of the last 15 seconds to 20 minutes, a quick clip, and up to three save lengths, each on its own key
- **A crash does not cost you the moment.** If Kairos or the PC goes down while you play, the last minutes are saved as a clip at the next start
- **Recording** with pause, and **screenshots**. A recording survives a crash or a power cut
- H.264, HEVC and AV1, up to 4K and 240 fps, HDR
- **Sound**: microphone, game, Discord, other sounds and any app or device, each on its own track, with noise suppression
- **Camera** in a corner or on top of a 9:16 picture
- **Smart Save**: say your own phrase to save, offline
- **Library** by day and by game, with a player
- **Editor**: Simple for a quick cut, Advanced with layers, keyframes, effects, transitions, stickers, text and sounds
- **Auto captions** for every voice, on your own PC, Arabic included
- **Gaming**: vibrance, ReShade looks for single-player games, trophy notifications, Steam achievements
- **Share** to X, TikTok, Instagram and YouTube, a link for Discord, or straight to your phone with a QR code
- Eight languages, and right-to-left done properly

## Install

Download **Kairos-Setup.exe** from the [latest release](https://github.com/LORDSL360/Kairos-rust/releases/latest) and run it. No administrator rights needed.
Windows may warn about an unknown publisher, because the setup is not signed: **More info**, then **Run anyway**.

Needs Windows 10 (2004) or newer, 64-bit, and a graphics card with a video encoder. Without one, Kairos offers to record on the CPU, at 1080p and 30 fps at most.
On the first run your settings, starred clips and Smart Save phrases are carried over from the original Kairos, and your clips stay where they are. Quit the original first, since both use the same keys.

| Key | Does |
|---|---|
| `Alt+F8` | Save the replay |
| `Alt+F7` | Start and stop a recording |
| `Alt+F6` | Pause and resume the replay |
| `Alt+F12` | Screenshot |

## Privacy

No account, no telemetry. Kairos goes online only to look for an update, to post what you share, to make a Discord link you ask for, to download the captions engine after you agree,
and to fetch a game's and an achievement's picture from Steam. The replay on the disk is encrypted, its key is kept so that only your Windows account can open it, and both are deleted when Kairos closes.

## Build

```sh
rustup target add x86_64-pc-windows-gnu   # on Linux, with mingw-w64 and nsis
tools/dist.sh                             # dist/Kairos-Setup.exe
```

On Windows: `cargo build --release --target x86_64-pc-windows-msvc`. How it is put together is in [ARCHITECTURE.md](ARCHITECTURE.md).

## Licence and thanks

[GPL-2.0-or-later](LICENSE), like the original. The idea, the design, the artwork and the words in eight languages come from [BasilForge's Kairos](https://github.com/BasilForge/Kairos).
If you like Kairos, [support its author](https://creators.sa/bas2l). Other components are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
