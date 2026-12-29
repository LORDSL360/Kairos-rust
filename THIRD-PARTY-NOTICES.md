# Third-party notices

This is a rewrite in Rust of [Kairos](https://github.com/BasilForge/Kairos) by BasilForge, and carries over its words, artwork and rules.
Its source code is licensed under the GNU General Public License, version 2 or (at your option) any later version, like the original. See [LICENSE](LICENSE).

It records, encodes and plays with the parts of Windows itself (Direct3D 11, Direct2D, DirectWrite, Media Foundation, WASAPI);
libobs, FFmpeg, .NET and ONNX Runtime are not used and not shipped.

The Rust packages compiled into the programs, with their licences, are listed in `licenses/rust-crates.txt` (made by `tools/licenses.sh`).

Smart Save uses these models, unmodified:

| Component | Files | License | Source |
|---|---|---|---|
| openWakeWord feature models | `models/melspectrogram.onnx`, `models/embedding_model.onnx` | Apache-2.0; the embedding model is a re-implementation of Google's `speech_embedding` TF Hub module (Apache-2.0) | <https://github.com/dscripka/openWakeWord>, release v0.5.1 |
| Silero VAD | `models/silero_vad.onnx` | MIT | <https://github.com/snakers4/silero-vad> (as packaged in openWakeWord v0.5.1) |

Posting to sites opens each site's own page on the Edge WebView2 runtime that comes with Windows, through `WebView2Loader.dll` (Microsoft WebView2 SDK, BSD-3-Clause, `licenses/WebView2-SDK-LICENSE.txt`). Sign-ins stay on the PC. A Discord link you ask for is uploaded to Streamable directly.

Auto captions in the editor use:

| Component | Files | License | Source |
|---|---|---|---|
| CrispASR 0.8.55 (built on whisper.cpp) and ggml, its own Windows build with the Vulkan backend | `crispasr.dll`, `ggml.dll`, `ggml-base.dll`, `ggml-cpu.dll`, `ggml-vulkan.dll`, with its `LICENSE` and `THIRD_PARTY_NOTICES.txt` beside them: not in the installer; downloaded on first use with the model, after the user agrees, into `%LOCALAPPDATA%\Kairos\captions\runtime` | MIT | <https://github.com/CrispStrobe/CrispASR>, tag v0.8.55 (its release file `crispasr-windows-x86_64-vulkan.zip`, unmodified; fetched and checked by `tools/get-captions-engine.ps1`) |
| Whisper large-v3-turbo model, quantized (`ggml-large-v3-turbo-q5_0.bin`) | not shipped: downloaded on first use, after the user agrees, into `%LOCALAPPDATA%\Kairos\captions\model` | MIT (OpenAI Whisper) | <https://huggingface.co/ggerganov/whisper.cpp>, revision `5359861c739e955e79d9a303bcbc70fb988958b1` (checked by its SHA-256) |
| Cohere Transcribe Arabic 07-2026 model, quantized (`cohere-transcribe-arabic-q8_0.gguf`) | not shipped: downloaded only when Arabic may be spoken (it is the chosen caption language, or Kairos is in Arabic), after the user agrees, into `%LOCALAPPDATA%\Kairos\captions\model` | Apache-2.0 (Cohere) | <https://huggingface.co/cstr/cohere-transcribe-arabic-07-2026-GGUF>, revision `dfd6d279cd26c4a8862e5af601976e5c552e709e` (checked by its SHA-256), a GGUF conversion of Cohere's model |

The Apache License 2.0 text ships as `licenses/Apache-2.0.txt`. CrispASR's license text ships as `licenses/CrispASR-MIT.txt` (Copyright (c) 2023-2026 The ggml authors; Copyright (c) 2020-present Silero Team). The notices of what CrispASR itself is built on are in its `THIRD_PARTY_NOTICES.txt`, downloaded with it.

The editor's text tool ships these fonts, unmodified, from Google Fonts (<https://github.com/google/fonts>, `ofl` folder, and <https://fonts.google.com> for the static Montserrat, Oswald and Russo One files), in `fonts`:

| Font | File | License | Copyright |
|---|---|---|---|
| Almarai | `Almarai-ExtraBold.ttf` | SIL Open Font License 1.1 | Copyright 2019 The Almarai Project Authors |
| Lalezar | `Lalezar-Regular.ttf` | SIL Open Font License 1.1 | Copyright 2015 The Lalezar Project Authors |
| Rakkas | `Rakkas-Regular.ttf` | SIL Open Font License 1.1 | Copyright 2016 Zeynep Akay |
| Aref Ruqaa | `ArefRuqaa-Bold.ttf` | SIL Open Font License 1.1 | Copyright 2015-2020 The Aref Ruqaa Project Authors |
| Cairo | `Cairo-Bold.ttf` | SIL Open Font License 1.1 | Copyright 2009 The Cairo Project Authors |
| Tajawal | `Tajawal-Bold.ttf` | SIL Open Font License 1.1 | Copyright 2018 Boutros International |
| Changa | `Changa-SemiBold.ttf` | SIL Open Font License 1.1 | Copyright 2018 The Changa Project Authors |
| Reem Kufi | `ReemKufi-Regular.ttf` | SIL Open Font License 1.1 | Copyright 2015-2022 The Reem Kufi Project Authors |
| Lemonada | `Lemonada-SemiBold.ttf` | SIL Open Font License 1.1 | Copyright 2011 The Lemonada Project Authors |
| Montserrat | `Montserrat-ExtraBold.ttf` | SIL Open Font License 1.1 | Copyright 2024 The Montserrat.Git Project Authors |
| Oswald | `Oswald-Bold.ttf` | SIL Open Font License 1.1 | Copyright 2016 The Oswald Project Authors |
| Russo One | `RussoOne-Regular.ttf` | SIL Open Font License 1.1 | Copyright (c) 2011-2012, Jovanny Lemonad (jovanny.ru), with Reserved Font Name "Russo" |
| Geist Mono | `GeistMono-*.ttf` | SIL Open Font License 1.1 | Copyright 2026 The Geist Project Authors |
| Inter | `Inter-*.ttf` | SIL Open Font License 1.1 | Copyright 2016 The Inter Project Authors |
| IBM Plex Sans Arabic | `IBMPlexSansArabic-*.ttf` | SIL Open Font License 1.1 | Copyright 2017 IBM Corp. with Reserved Font Name "Plex" |

Their license texts ship as `licenses/Almarai-OFL.txt`, `licenses/Lalezar-OFL.txt`, `licenses/Rakkas-OFL.txt`, `licenses/ArefRuqaa-OFL.txt`,
`licenses/Cairo-OFL.txt`, `licenses/Tajawal-OFL.txt`, `licenses/Changa-OFL.txt`, `licenses/ReemKufi-OFL.txt`, `licenses/Lemonada-OFL.txt`,
`licenses/Montserrat-OFL.txt`, `licenses/Oswald-OFL.txt`, `licenses/RussoOne-OFL.txt`, `licenses/Geist-OFL.txt`, `licenses/Inter-OFL.txt` and
`licenses/IBMPlexSansArabic-OFL.txt`.

The app's icons are the SVG path data of Phosphor Icons 2.1.1 (<https://github.com/phosphor-icons/core>), unmodified, compiled into the program:

| Component | File | License | Copyright |
|---|---|---|---|
| Phosphor Icons | `assets/icons.txt` | MIT | Copyright (c) 2023 Phosphor Icons |

Its license text ships as `licenses/Phosphor-MIT.txt`.

The X, TikTok and Instagram marks in the share panel are trademarks of their owners and only identify where a clip is posted. The round logo images were supplied by the project owner (TikTok's note filled in white and Instagram's circle trimmed to the image edge, for the dark tiles).

The trophy notification's look and sounds (`trophy-theme`, from `assets/trophy-theme`: the moving background, the
bronze, silver, gold and platinum trophies and the four sounds) were made and supplied by the project owner; a look the
user set up in Steam Achievement Notifier shows in its place. Its two fonts (`title.ttf`, `text.ttf`) are **Source Sans
Pro** Light and ExtraLight 2.045, © 2010 - 2018 Adobe Systems Incorporated, with Reserved Font Name 'Source', SIL Open
Font License 1.1, <https://github.com/adobe-fonts/source-sans>, unchanged. Its license text ships as
`licenses/SourceSansPro-OFL.txt`.

The emoji pictures in the caption picker (`assets/emoji`) are Microsoft's Fluent Emoji designs as Windows 11 draws them (Segoe UI Emoji), MIT License, Copyright (c) Microsoft Corporation, <https://github.com/microsoft/fluentui-emoji>. Its license text ships as `licenses/FluentEmoji-MIT.txt`.

The editor's stickers (`stickers`, from `assets/stickers`) are pictures of **Noto Emoji** (Google), tag v2.047,
`png/512` folder, <https://github.com/googlefonts/noto-emoji>, Apache License 2.0. Each picture was scaled down to fit a
transparent 160 px square by `tools/fetch-stickers.ps1`; nothing else was changed. Its license text ships as
`licenses/NotoEmoji-Apache-2.0.txt`.

The game filters (`filters\KairosFilters64.dll` and `filters\KairosFilters32.dll`, from `assets/filters`) are
built from **ReShade** 6.8.0, Copyright 2014 Patrick Mours, BSD 3-Clause License, <https://github.com/crosire/reshade>,
with Kairos's changes in `tools/game-filters/reshade-kairos.patch` (no overlay, never online, its own file names, the
look read again when Kairos writes it) by `tools/game-filters/build-filters.ps1`. They build in MinHook (BSD 2-Clause),
stb (MIT or public domain), glad (MIT), utfcpp (Boost), SPIRV-Headers (MIT), VulkanMemoryAllocator (MIT), DirectX-Headers
(MIT), simple-lossless-encoder, Dear ImGui (MIT), OpenXR-SDK (Apache 2.0) and fpng (public domain). Their license texts
ship as `licenses/ReShade-LICENSES.txt`. Kairos is not made or endorsed by ReShade's author. The effect file
`filters\Kairos.fx` is Kairos's own.

The interface to NVIDIA's encoder (`crates/media/src/nvenc/api.rs`, compiled into `Kairos.exe` and `KairosStudio.exe`) is the part Kairos uses of
**nvEncodeAPI.h** from the NVIDIA Video Codec SDK 12.1, MIT License, Copyright (c) 2010-2023 NVIDIA Corporation, taken from the
bindings in **nvidia-video-codec-sdk** 0.4.0, MIT License, Copyright 2023 Viliam Vadocz,
<https://github.com/ViliamVadocz/nvidia-video-codec-sdk>, cut down and written without bindgen's helpers. The encoder itself
(`nvEncodeAPI64.dll`) is part of NVIDIA's driver and not shipped. The license texts ship as `licenses/NVENC-MIT.txt`.

## Wordmark fonts (in the name images only)

The name in the sidebar (`assets/brand/wordmark-en.png`, `wordmark-ar.png`) is drawn from
**Fraunces** (Undercase Type) and **Aref Ruqaa** (Abdullah Aref), both under the SIL Open Font License 1.1.
The fonts themselves are not shipped.
