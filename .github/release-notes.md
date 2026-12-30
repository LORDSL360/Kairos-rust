**New in 2.0.2**

- **The game goes first.** When a game needs the whole graphics card, Kairos holds back for as long as that lasts, and your chosen quality comes back by itself. You can turn this off on the Quality page
- **It tells you what would spoil a clip:** another program recording at the same time, sound that would be missing (SteelSeries Sonar, GoXLR, Wave Link, spatial sound), a Bluetooth microphone, an NVIDIA driver that is too old
- **No video encoder? No problem:** Kairos offers to record on the CPU, at 1080p and 30 fps at most
- **A blocked clips folder no longer costs you the clip:** it goes to another folder, and Kairos says where
- A notice when a new version is out, never over a game
- Fixed: resuming a paused recording could sometimes miss a second

---

Kairos, rewritten from the ground up in Rust: the same program, much lighter.

**Download `Kairos-Setup.exe` below and run it.** It needs no administrator and brings your settings over from the original Kairos. Windows may show a blue notice because the file is not signed: *More info*, then *Run anyway*.

- **Light**: about 0.3 to 0.5 % of the CPU and 20 MB of memory in use while it records 1440p at 60 fps (Core i7-12700K, RTX 5070). When a game already fills the graphics card, it runs about 3 to 4 % slower
- **Exactly the quality you choose**: Kairos holds back only while a game needs the whole graphics card
- Instant replay up to 20 minutes, recording, screenshots, every app's sound on its own track, camera, HDR, H.264, HEVC and AV1
- Library, player and an editor with layers, effects, text, stickers and captions written on your own PC
- Vibrance, ReShade looks for single-player games, trophy notifications, Steam achievements
- Posts to X, TikTok, Instagram and YouTube, a link for Discord, or straight to your phone
- Eight languages, Arabic included

Needs Windows 10 (2004) or later, 64-bit.

---

**الجديد في 2.0.2:** اللعبة أولًا: حين تحتاج بطاقة الرسومات كلها يخفّف كايروس عنها، ثم تعود جودتك تلقائيًا. وينبّهك إلى ما قد يفسد المقطع (برنامج تسجيل آخر، أو صوت سيضيع، أو تعريف قديم). ويعرض التسجيل بالمعالج إن لم تستطع البطاقة. وإذا مُنع مجلد المقاطع حُفظ المقطع في مجلد آخر. ويصلك إشعار عند صدور نسخة جديدة.

**كايروس مكتوب من الصفر بلغة Rust**: البرنامج نفسه، وأخف بكثير. حمّل `Kairos-Setup.exe` من الأسفل وشغّله. لا يحتاج صلاحيات المسؤول، وينقل إعداداتك من كايروس الأصلي. قد يعرض ويندوز نافذة زرقاء لأن الملف غير موقَّع: اضغط «مزيد من المعلومات» ثم «تشغيل على أي حال».

The idea, design and artwork are [BasilForge's Kairos](https://github.com/BasilForge/Kairos). Free and open source, GPL-2.0-or-later.
