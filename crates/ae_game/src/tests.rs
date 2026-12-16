use super::*;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Title,
    Play,
    Pause,
    Settings,
}

#[test]
fn states_stack_up_and_back() {
    let mut s = Stack::new(State::Title);
    s.reset(State::Play);
    s.push(State::Pause);
    s.push(State::Settings);
    assert!(s.is(&State::Settings) && s.has(&State::Play));
    assert_eq!(s.under(), Some(&State::Pause));
    assert_eq!(s.pop(), Some(State::Settings));
    assert_eq!(s.pop(), Some(State::Pause));
    assert_eq!(s.pop(), None, "the last stays");
    assert!(s.is(&State::Play));
    s.replace(State::Title);
    assert_eq!(s.len(), 1);
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ae_game_test_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    volume: f32,
    lang: String,
    subtitles: bool,
}

#[test]
fn settings_are_kept_and_default_when_missing() {
    let dir = scratch("settings");
    let store = Store::at(&dir, 1);
    let s: Settings = store.load_settings("settings");
    assert_eq!(s, Settings::default(), "nothing kept yet");
    let s = Settings { volume: 0.5, lang: "fr".into(), subtitles: true };
    store.save_settings("settings", &s).unwrap();
    assert_eq!(store.load_settings::<Settings>("settings"), s);
    // A file from before `subtitles` was added still reads.
    std::fs::write(dir.join("settings.ron"), "(volume: 0.3, lang: \"en\")").unwrap();
    let s: Settings = store.load_settings("settings");
    assert_eq!((s.volume, s.subtitles), (0.3, false));
    let _ = std::fs::remove_dir_all(dir);
    let nowhere = Store::nowhere(1);
    assert!(matches!(nowhere.save_settings("x", &1), Err(StoreError::Nowhere)));
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct SaveV1 {
    hp: i32,
    quest: Quest,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Quest {
    Unasked,
    Hunting,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Value {
    Num(f64),
    Str(String),
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct SaveV2 {
    health: i32,
    quest: Quest,
    lanterns: Vec<bool>,
    vars: Vec<(String, Value)>,
}

/// Version 2 renamed hp to health and added the lanterns and variables.
impl From<SaveV1> for SaveV2 {
    fn from(v: SaveV1) -> Self {
        SaveV2 { health: v.hp, quest: v.quest, lanterns: vec![false; 4], vars: Vec::new() }
    }
}

#[test]
fn saves_are_versioned_and_brought_up_to_date() {
    let dir = scratch("saves");
    let v1 = Store::at(&dir, 1);
    v1.save("slot1", "by the fire", &SaveV1 { hp: 3, quest: Quest::Hunting }).unwrap();
    assert_eq!(v1.load::<SaveV1>("slot1").unwrap(), SaveV1 { hp: 3, quest: Quest::Hunting });

    let v2 = Store::at(&dir, 2);
    let read = |store: &Store, slot: &str| {
        store.load_with(slot, |version, data| match version {
            1 => data.read::<SaveV1>().map(SaveV2::from),
            _ => data.read::<SaveV2>(),
        })
    };
    let loaded: SaveV2 = read(&v2, "slot1").unwrap();
    assert_eq!(loaded, SaveV2 { health: 3, quest: Quest::Hunting, lanterns: vec![false; 4], vars: vec![] });

    // Enums with data come back whole.
    let mut later = loaded;
    later.quest = Quest::Unasked;
    later.vars = vec![("gold".into(), Value::Num(12.0)), ("name".into(), Value::Str("Ash".into()))];
    v2.save("slot2", "the wolf slain", &later).unwrap();
    assert_eq!(read(&v2, "slot2").unwrap(), later);
    let list = v2.list();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|s| s.slot == "slot2" && s.summary == "the wolf slain" && s.version == 2));
    assert!(matches!(v1.load::<SaveV1>("slot2"), Err(StoreError::TooNew { found: 2, max: 1 })));
    assert!(v2.info("none").is_none());
    v2.delete("slot1").unwrap();
    assert_eq!(v2.list().len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn strings_by_language_with_fallbacks() {
    let mut s = Strings::new();
    s.add(
        "en",
        "English",
        "# menus\nmenu.resume = Resume\nmenu.quit = Quit\nlit = {n} of {all} lanterns lit\nhello = one\\ntwo",
    )
    .unwrap();
    s.add("fr", "Français", "menu.resume = Reprendre\nlit = {n} lanternes sur {all}").unwrap();
    assert_eq!(s.get("menu.resume"), "Resume");
    assert!(s.set("fr"));
    assert_eq!(s.get("menu.resume"), "Reprendre");
    assert_eq!(s.get("menu.quit"), "Quit", "falls back to the first language");
    assert_eq!(s.get("nope"), "nope", "then to the key");
    assert_eq!(s.fmt("lit", &[("n", &2), ("all", &4)]), "2 lanternes sur 4");
    assert_eq!(s.missing("fr"), ["hello", "menu.quit"]);
    assert!(!s.set("de"));
    s.cycle();
    assert_eq!(s.code(), "en");
    assert_eq!(s.get("hello"), "one\ntwo");
    assert!(s.add("xx", "bad", "no equals").is_err());
}

/// A slot is a name, not a path: one typed by the player that climbs out
/// of the saves folder (onto the settings beside it) is refused.
#[test]
fn slots_stay_in_the_saves_folder() {
    let dir = std::env::temp_dir().join(format!("ae_game_slots_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::at(&dir, 1);
    store.save_settings("settings", &7u32).unwrap();
    for slot in ["../settings", "a/b", "a\\b", "", ".", ".."] {
        assert!(matches!(store.save(slot, "", &1u32), Err(StoreError::Format(_))), "{slot:?}");
        assert!(store.load::<u32>(slot).is_err() && store.info(slot).is_none() && store.delete(slot).is_err());
    }
    assert_eq!(store.try_load_settings::<u32>("settings").unwrap(), 7);
    store.save("slot 1 (the fire)", "", &1u32).unwrap();
    assert_eq!(store.load::<u32>("slot 1 (the fire)").unwrap(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
