use super::*;

fn written(settings: &Settings) -> serde_json::Value {
    serde_json::to_value(State { settings: settings.clone(), ..Default::default() }).unwrap()["settings"].clone()
}

fn read(settings: serde_json::Value) -> Settings {
    serde_json::from_value::<State>(serde_json::json!({ "settings": settings })).unwrap().settings
}

/// A state of before kept every setting: those as by default then are
/// nobody's, and follow the default now (agents starting agents, off
/// then).
#[test]
fn a_state_of_before_keeps_what_differs_from_the_default() {
    let mut old = serde_json::to_value(Settings::default()).unwrap();
    old["agents_start_agents"] = false.into();
    old["theme"] = "One".into();
    let settings = read(old);
    assert_eq!(settings.chosen.iter().map(String::as_str).collect::<Vec<_>>(), ["theme"]);
    assert!(settings.agents_start_agents && settings.theme == "One");
    // Turned on by hand then: as by default now, and chosen.
    let mut old = serde_json::to_value(Settings::default()).unwrap();
    old["agents_start_agents"] = true.into();
    assert!(read(old).is_chosen("agents_start_agents"));
    // A field an older state had not reads as it did then: chosen when that is not the default.
    let older = read(serde_json::json!({ "agent": "claude" }));
    assert_eq!(older.chosen.iter().map(String::as_str).collect::<Vec<_>>(), ["agents_welcomed"]);
    assert!(older.agents_welcomed);
}

#[test]
fn what_was_chosen_is_written_even_at_its_default() {
    let mut settings = Settings::default();
    settings.fetch_minutes = 5;
    settings.chosen.insert("fetch_minutes".into());
    settings.tab_limit = 20;
    let json = written(&settings);
    assert_eq!(json["chosen_only"], serde_json::json!(["fetch_minutes", "tab_limit"]));
    assert!(json.get("theme").is_none() && json.get("keep_awake").is_some(), "the Machine layer written whole, for a daemon there");
    let back = read(json);
    assert_eq!((back.fetch_minutes, back.tab_limit), (5, 20));
    assert_eq!(back.chosen.iter().map(String::as_str).collect::<Vec<_>>(), ["fetch_minutes", "tab_limit"]);
    // Chosen at a default that is empty: written all the same.
    let empty = Settings { chosen: ["links_open_in".to_string(), "tickets".to_string()].into(), ..Default::default() };
    let back = read(written(&empty));
    assert!(back.is_chosen("links_open_in") && back.is_chosen("tickets") && back.tickets);
    // Nothing chosen: the defaults when read, not an older state's.
    let mut old_default = written(&Settings::default());
    old_default["keep_awake"] = false.into();
    assert!(read(old_default).keep_awake, "a Machine field written, not chosen, follows the default");
    let fresh = read(written(&Settings::default()));
    assert!(fresh == Settings::default() && !fresh.agents_welcomed);
}

#[test]
fn a_reset_follows_the_default_again() {
    let mut settings = Settings { tab_limit: 20, archive_keep_days: 30, ..Default::default() };
    settings.chosen.extend(["tab_limit".to_string(), "archive_keep_days".to_string()]);
    settings.reset("tab_limit");
    assert_eq!((settings.tab_limit, settings.archive_keep_days), (Settings::default().tab_limit, 30));
    assert!(!settings.is_chosen("tab_limit") && settings.is_chosen("archive_keep_days"));
    // Reset and saved: the change back is not taken for a choice.
    let old = Settings { tab_limit: 20, chosen: ["tab_limit".to_string()].into(), ..Default::default() };
    let mut now = old.clone();
    now.reset("tab_limit");
    now.archive_keep_days = 90;
    now.choose_changed(&old);
    assert!(!now.is_chosen("tab_limit"));
    // Changed to its default, it is chosen: it stays when the default changes.
    let old = Settings { archive_keep_days: 30, ..Default::default() };
    let mut now = Settings { archive_keep_days: Settings::default().archive_keep_days, ..old.clone() };
    now.choose_changed(&old);
    assert!(now.is_chosen("archive_keep_days") && written(&now).get("archive_keep_days").is_some());
}

/// The machine's settings from another window: one at its default is
/// not chosen here, the store keeps every field of the Machine layer.
#[test]
fn the_machine_s_settings_are_taken_in() {
    let mut settings = Settings { lsp_idle_minutes: 60, chosen: ["lsp_idle_minutes".to_string(), "keep_awake".to_string()].into(), ..Default::default() };
    let machine = serde_json::json!({ "lsp_idle_minutes": Settings::default().lsp_idle_minutes, "worktrees_dir": "~/wt", "keep_awake": true });
    settings.take_machine(machine.as_object().unwrap()).unwrap();
    assert_eq!((settings.lsp_idle_minutes, settings.worktrees_dir.as_str()), (Settings::default().lsp_idle_minutes, "~/wt"));
    assert_eq!(settings.chosen.iter().map(String::as_str).collect::<Vec<_>>(), ["keep_awake", "worktrees_dir"], "one unchanged keeps its mark");
    let state = State { settings: Settings::default(), ..Default::default() };
    let store = ideae_core::store::migrate::from_state(&for_store(&state).unwrap()).unwrap();
    assert_eq!(store.settings["keep_awake"], true, "every field of it, not only those chosen");
    assert!(!store.profiles.is_empty());
}
