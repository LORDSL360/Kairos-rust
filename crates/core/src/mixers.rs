//! Sound programs that split the PC's sound over devices of their own (SteelSeries Sonar, GoXLR, Wave Link...), told apart
//! by their devices' names: what a chosen device would leave out of a clip, or record twice.
use crate::ipc::Named;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role { Game, Chat, Media, System }

/// `names`: a word its devices carry, written without spaces. `on_yours`: it plays all it mixes on the headphones or speakers
/// you listen on. `whole`: its recording devices that carry the whole mix; `voice`: the one with the voice alone. `headset`: a
/// headset with a Game and a Chat device of its own.
struct Mixer { names: &'static [&'static str], brand: &'static str, on_yours: bool, whole: &'static [&'static str], voice: &'static str, headset: bool, chat: &'static str }
const NONE: Mixer = Mixer { names: &[], brand: "", on_yours: false, whole: &[], voice: "", headset: false, chat: "" };
const MIXERS: [Mixer; 9] = [
    Mixer { names: &["sonar"], brand: "SteelSeries Sonar", on_yours: true, ..NONE },
    Mixer { names: &["goxlr"], brand: "GoXLR", whole: &["broadcaststreammix", "vod"], voice: "chatmic", ..NONE },
    Mixer { names: &["rodecaster", "rødecaster"], brand: "RØDECaster", whole: &["mainstereo"], ..NONE },
    Mixer { names: &["wavelink", "elgatovirtual"], brand: "Wave Link", on_yours: true, whole: &["streammix"], ..NONE },
    Mixer { names: &["mixline"], brand: "Logitech MIXLINE", on_yours: true, whole: &["mixlinestream", "mixlinerecord"], ..NONE },
    Mixer { names: &["voicemeeter"], brand: "Voicemeeter", ..NONE },
    Mixer { names: &["nvidiabroadcast"], brand: "NVIDIA Broadcast", ..NONE },
    // After Sonar, which wins for its own devices; ASTRO calls its chat Voice.
    Mixer { names: &["arctis"], brand: "SteelSeries Arctis", headset: true, ..NONE },
    Mixer { names: &["astro"], brand: "ASTRO", headset: true, chat: "voice", ..NONE },
];
const ROLES: [(&str, Role); 14] = [
    ("gaming", Role::Game), ("game", Role::Game), ("voicechat", Role::Chat), ("chat", Role::Chat), ("communication", Role::Chat), ("media", Role::Media), ("music", Role::Media), ("browser", Role::Media),
    ("aux", Role::Media), ("sample", Role::Media), ("sfx", Role::Media), ("stream", Role::Media), ("system", Role::System), ("desktop", Role::System),
];

fn plain(s: &str) -> String { s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase() }
fn mixer_of(name: &str) -> Option<&'static Mixer> { let n = plain(name); MIXERS.iter().find(|m| m.names.iter().any(|w| n.contains(w))) }
/// What a mixer's playback device carries; None for a real device.
fn part(name: &str) -> Option<(&'static Mixer, Role)> {
    let m = mixer_of(name)?;
    if !m.chat.is_empty() && plain(name).contains(m.chat) { return Some((m, Role::Chat)); }
    let role = |s: &str| { let s = plain(s); ROLES.iter().find(|r| s.contains(r.0)).map(|r| r.1) };
    // The device's own word, before the program's name in brackets: "Chat (TC-Helicon GoXLR)", "SteelSeries Sonar - Chat".
    let own = name.split_once(" - ").map_or(name, |n| n.1);
    let own = match own.find('(') { Some(i) if i > 0 && !m.names.iter().any(|w| plain(&own[..i]).contains(w)) => &own[..i], _ => own };
    let found = role(own).or_else(|| role(name));
    // A headset's main device is a real one.
    if m.headset && !matches!(found, Some(Role::Game | Role::Chat)) { return None; }
    Some((m, found.unwrap_or(Role::System)))
}
/// The program with these playback devices plays every app again, or drives their hardware: "other sounds" leaves it out.
pub fn is_program(exe: &str) -> bool {
    let n: String = exe.chars().filter(|c| !matches!(c, ' ' | '.' | '-' | '_')).collect::<String>().to_lowercase();
    ["steelseriessonar", "goxlr", "wavelink", "mixline", "voicemeeter", "nvidiabroadcast"].iter().any(|m| n.contains(m))
}
/// Its name without the driver's in brackets when it says the program already.
pub fn short(name: &str) -> &str { match name.find(" (") { Some(i) if i > 0 && mixer_of(&name[..i]).is_some() => &name[..i], _ => name } }

/// Words for the user: a text key and what goes into it.
pub type Note = (&'static str, Vec<String>);
fn chosen<'a>(all: &'a [Named], id: &str, default: &str) -> Option<&'a Named> { let id = if matches!(id, "" | "default") { default } else { id }; all.iter().find(|d| d.id == id) }

/// All the PC's sound is recorded from this playback device: what of it would be missing.
pub fn speaker_note(speakers: &[Named], id: &str, default: &str) -> Option<Note> {
    let name = &chosen(speakers, id, default)?.name;
    let say = |s: &str| short(s).to_string();
    let real = || speakers.iter().filter(|d| d.id != "default").map(|d| &d.name);
    // A headset with a Chat device of its own: a call plays there, not here.
    if let Some(m) = mixer_of(name).filter(|m| m.headset) && !matches!(part(name), Some((_, Role::Chat))) {
        let apart = real().any(|n| matches!(part(n), Some((c, Role::Chat)) if c.brand == m.brand));
        return apart.then(|| ("audio.mixSplit", vec![say(name), m.brand.into()]));
    }
    let (m, role) = part(name)?;
    if m.on_yours {
        // The one real device there is; a headset's Game device is its headphones.
        let mut own = real().filter(|n| match part(n) { None => true, Some((h, r)) => h.headset && r == Role::Game });
        return Some(match (own.next(), own.next()) { (Some(one), None) => ("audio.mixPartPick", vec![say(name), m.brand.into(), say(one)]), _ => ("audio.mixPart", vec![say(name), m.brand.into()]) });
    }
    if matches!(role, Role::Chat | Role::Media) {
        return Some(match real().find(|n| matches!(part(n), Some((_, Role::Game)))) { Some(game) => ("audio.virtualChatPick", vec![say(name), say(game)]), None => ("audio.virtualChat", vec![say(name)]) });
    }
    (!m.whole.is_empty()).then(|| ("audio.mixSplit", vec![say(name), m.brand.into()]))
}
/// The program whose whole mix this recording device is: the game, the chat, the music and the voice.
pub fn whole_mix(name: &str) -> Option<&'static str> { let n = plain(name); mixer_of(name).filter(|m| m.whole.iter().any(|w| n.contains(w))).map(|m| m.brand) }
/// The microphone `id`, recorded beside other sound: it is a whole mix already.
pub fn mic_note(mics: &[Named], id: &str, default: &str) -> Option<Note> {
    let mic = chosen(mics, id, default)?;
    let brand = whole_mix(&mic.name)?;
    let voice = mics.iter().find(|m| mixer_of(&m.name).is_some_and(|x| x.brand == brand && !x.voice.is_empty() && plain(&m.name).contains(x.voice)));
    Some(match voice { Some(v) => ("audio.micWholeMixPick", vec![short(&mic.name).into(), brand.into(), short(&v.name).into()]), None => ("audio.micWholeMix", vec![short(&mic.name).into(), brand.into()]) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all(names: &[&str]) -> Vec<Named> { names.iter().map(|n| Named { id: n.to_string(), name: n.to_string() }).collect() }
    fn key(all: &[Named], id: &str) -> Option<&'static str> { speaker_note(all, id, "").map(|n| n.0) }

    #[test]
    fn devices_that_miss_a_part() {
        let sonar = all(&["SteelSeries Sonar - Gaming (SteelSeries Sonar Virtual Audio Device)", "SteelSeries Sonar - Chat (SteelSeries Sonar Virtual Audio Device)", "Headphones (Arctis Nova 5)"]);
        let n = speaker_note(&sonar, "default", &sonar[0].id).unwrap();
        assert_eq!(n, ("audio.mixPartPick", vec!["SteelSeries Sonar - Gaming".into(), "SteelSeries Sonar".into(), "Headphones (Arctis Nova 5)".into()]));
        assert_eq!(key(&sonar, &sonar[2].id), None, "the headset itself has all of it");
        let two = all(&["SteelSeries Sonar - Gaming (x)", "Speakers (Realtek)", "Headphones (USB)"]);
        assert_eq!(key(&two, &two[0].id), Some("audio.mixPart"));
        let goxlr = all(&["Chat (TC-Helicon GoXLR)", "Game (TC-Helicon GoXLR)", "System (TC-Helicon GoXLR)"]);
        assert_eq!(speaker_note(&goxlr, &goxlr[0].id, "").unwrap(), ("audio.virtualChatPick", vec!["Chat (TC-Helicon GoXLR)".into(), "Game (TC-Helicon GoXLR)".into()]));
        assert_eq!(key(&goxlr, &goxlr[2].id), Some("audio.mixSplit"));
        let arctis = all(&["Headphones (Arctis 7 Game)", "Headset Earphone (Arctis 7 Chat)"]);
        assert_eq!(key(&arctis, &arctis[0].id), Some("audio.mixSplit"));
        assert_eq!(key(&arctis[..1], &arctis[0].id), None);
        let plain = all(&["Speakers (Realtek(R) Audio)", "Headset Earphone (HyperX)"]);
        assert!(key(&plain, &plain[0].id).is_none() && key(&plain, "gone").is_none());
        assert_eq!(key(&all(&["Voicemeeter Input (VB-Audio Voicemeeter VAIO)"]), "Voicemeeter Input (VB-Audio Voicemeeter VAIO)"), None);
    }
    #[test]
    fn microphones_with_everything_in_them() {
        let m = all(&["Broadcast Stream Mix (TC-Helicon GO XLR MINI)", "Chat Mic (TC-Helicon GO XLR MINI)", "Microphone (Yeti)"]);
        assert_eq!(mic_note(&m, "default", &m[0].id).unwrap().0, "audio.micWholeMixPick");
        assert_eq!(mic_note(&m[..1], &m[0].id, "").unwrap().0, "audio.micWholeMix");
        assert!(mic_note(&m, &m[1].id, "").is_none() && mic_note(&m, &m[2].id, "").is_none());
        assert!(is_program("Elgato Wave Link") && is_program("SteelSeries.Sonar") && !is_program("Discord"));
    }
}
