//! The picture the looks are shown on: one from inside the game where there is one.
use crate::library;
use crate::util::{files, get, is_picture, write_whole};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Where it came from; the page says so (`label`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From { Clip, Store, Steam, Art, None }
impl From {
    pub fn label(self) -> &'static str { match self { From::Clip => "filters.fromClip", From::Store => "filters.fromStore", From::Steam => "filters.fromSteam", From::Art => "filters.fromArt", From::None => "filters.fromNone" } }
}

fn ends(n: &str, with: &[&str]) -> bool { with.iter().any(|e| n.ends_with(e)) }
fn is_still(n: &str) -> bool { ends(n, &[".png", ".jpg", ".jpeg"]) }
pub fn is_video(path: &Path) -> bool { ends(&path.to_string_lossy().to_lowercase(), &[".mp4", ".mkv", ".mov"]) }

/// The newest screenshot, else clip, in `clip_folders` (the folders Kairos saves this game's in), else the store's shot, else the
/// user's newest Steam screenshot, else the game's art in Steam's library, else `art`. `before`: when the filters first went in,
/// as later pictures already carry a look. `store`: a game's shot by its Steam id (`store_shot`, or none when not wanted).
/// It may be a video: take a frame of it. None: draw on `preview::sample`.
pub fn find(exe: &Path, clip_folders: &[PathBuf], steam: Option<&Path>, before: Option<SystemTime>, art: Option<&Path>, store: &dyn Fn(u32) -> Option<PathBuf>) -> (Option<PathBuf>, From) {
    let newest = |folders: &[PathBuf], depth, want: &dyn Fn(&str) -> bool| folders.iter().flat_map(|f| files(f, depth, want))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p))).filter(|(t, _)| before.is_none_or(|b| *t < b)).max().map(|(_, p)| p);
    if let Some(p) = newest(clip_folders, 2, &is_still).or_else(|| newest(clip_folders, 2, &|n| is_video(Path::new(n)))) { return (Some(p), From::Clip); }
    if let Some((steam, id)) = steam.and_then(|s| Some((s, library::steam_id(exe)?))) {
        if let Some(p) = store(id) { return (Some(p), From::Store); }
        let shots: Vec<PathBuf> = std::fs::read_dir(steam.join("userdata")).into_iter().flatten().flatten().map(|u| u.path().join(format!(r"760\remote\{id}\screenshots"))).collect();
        if let Some(p) = newest(&shots, 0, &is_still) { return (Some(p), From::Steam); }
        let cache = steam.join(r"appcache\librarycache");
        let hero = Some(cache.join(format!("{id}_library_hero.jpg"))).filter(|p| p.exists()).or_else(|| files(&cache.join(id.to_string()), 2, &|n| n == "library_hero.jpg").into_iter().next());
        if hero.is_some() { return (hero, From::Art); }
    }
    match art { Some(a) if a.is_file() => (Some(a.into()), From::Art), _ => (None, From::None) }
}

/// The store page's first shot from inside a Steam game, fetched once (only the game's id is sent) and kept in Kairos's folder.
/// Blocks; None when offline.
pub fn store_shot(id: u32) -> Option<PathBuf> { shot(id, &kairos_core::paths::local().join("steam-shots"), &|url| get(url, 10_000_000)) }
fn shot(id: u32, folder: &Path, get: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<PathBuf> {
    let path = folder.join(format!("{id}.jpg"));
    if path.exists() { return Some(path); }
    let details = get(&format!("https://store.steampowered.com/api/appdetails?appids={id}&filters=screenshots"))?;
    let bytes = get(&shot_url(&details, id)?).filter(|b| is_picture(b))?;
    std::fs::create_dir_all(folder).ok()?;
    write_whole(&path, &bytes).ok()?;
    Some(path)
}
/// Only one on Steam's own servers.
fn shot_url(json: &[u8], id: u32) -> Option<String> {
    let all: serde_json::Value = serde_json::from_slice(json).ok()?;
    all.get(id.to_string())?["data"]["screenshots"].as_array()?.iter().filter_map(|s| s["path_full"].as_str()).find(|u| {
        let host = u.strip_prefix("https://").and_then(|r| r.split('/').next()).unwrap_or("");
        !host.contains(['@', ':', '?', '#', '\\']) && ends(&host.to_lowercase(), &[".steamstatic.com", ".steampowered.com"])
    }).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::super::game::tests::fake_exe;
    use super::*;
    use crate::util::temp;
    use std::cell::RefCell;
    use std::time::Duration;

    #[test]
    fn the_best_picture_from_before_the_filters_is_found() {
        let root = temp("picture");
        let (clips, steam) = (root.join(r"Clips\Hollow Knight"), root.join("Steam"));
        let exe = fake_exe(&root.join(r"Library\steamapps\common\Hollow Knight"), "hollow_knight.exe", true, "");
        std::fs::write(root.join(r"Library\steamapps\appmanifest_367520.acf"), "\"appid\" \"367520\" \"name\" \"Hollow Knight\" \"installdir\" \"Hollow Knight\"").unwrap();
        let folders = [clips.clone()];
        let look = |before, store: &dyn Fn(u32) -> Option<PathBuf>| find(&exe, &folders, Some(&steam), before, None, store);
        assert_eq!(look(None, &|_| None), (None, From::None));
        let write = |p: PathBuf, day: u64| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(day * 86400)).unwrap();
            p
        };
        let hero = write(steam.join(r"appcache\librarycache\367520\abc\library_hero.jpg"), 1);
        assert_eq!(look(None, &|_| None), (Some(hero), From::Art));
        let shot = write(steam.join(r"userdata\123\760\remote\367520\screenshots\1.jpg"), 1);
        assert_eq!(look(None, &|_| None), (Some(shot), From::Steam));
        assert_eq!(look(None, &|id| Some(id.to_string().into())), (Some("367520".into()), From::Store));
        let (older, newer) = (write(clips.join("older.mp4"), 100), write(clips.join("newer.mp4"), 300));
        assert_eq!(look(None, &|_| panic!("the store is not asked")), (Some(newer), From::Clip));
        assert_eq!(look(Some(SystemTime::UNIX_EPOCH + Duration::from_secs(200 * 86400)), &|_| None), (Some(older), From::Clip));
        let still = write(clips.join("shot.PNG"), 50);
        assert_eq!(look(None, &|_| None), (Some(still), From::Clip), "a screenshot over a clip");
    }
    #[test]
    fn the_stores_first_shot_is_fetched_once_and_only_from_steam() {
        let folder = temp("shots");
        let asked = RefCell::new(0);
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
        let web = |url: &str| {
            *asked.borrow_mut() += 1;
            match url {
                "https://store.steampowered.com/api/appdetails?appids=5&filters=screenshots" => Some(br#"{"5":{"success":true,"data":{"screenshots":[{"id":0,"path_full":"https://shared.akamai.steamstatic.com/a/1.jpg"},{"path_full":"https://shared.akamai.steamstatic.com/a/2.jpg"}]}}}"#.to_vec()),
                "https://shared.akamai.steamstatic.com/a/1.jpg" => Some(jpeg.to_vec()),
                _ => None,
            }
        };
        let kept = shot(5, &folder, &web).unwrap();
        assert_eq!((std::fs::read(&kept).unwrap(), *asked.borrow()), (jpeg.to_vec(), 2));
        assert_eq!((shot(5, &folder, &web), *asked.borrow()), (Some(kept), 2), "kept");
        for bad in ["https://evil.example/ss.jpg", "http://a.steamstatic.com/s.jpg", "https://evil.example?.steamstatic.com/s.jpg", "https://a@evil.example:1.steamstatic.com/"] {
            assert_eq!(shot_url(format!(r#"{{"5":{{"data":{{"screenshots":[{{"path_full":"{bad}"}}]}}}}}}"#).as_bytes(), 5), None, "{bad}");
        }
        assert_eq!((shot_url(br#"{"5":{"success":false}}"#, 5), shot(6, &folder, &|_| None)), (None, None));
        let busy = |u: &str| if u.contains("appdetails") { web("https://store.steampowered.com/api/appdetails?appids=5&filters=screenshots") } else { Some(b"<html>busy</html>".to_vec()) };
        assert_eq!(shot(7, &folder, &busy), None);
    }
}
