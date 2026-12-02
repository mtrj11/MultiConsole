use frontend_core::{Game, Store};

#[test]
fn failed_settings_commit_keeps_live_state_and_retry_uses_draft() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path()).unwrap();
    let path = temp.path().join("settings.json");
    let backup = temp.path().join("settings.original");
    let original = std::fs::read(&path).unwrap();
    let before = serde_json::to_value(&store.settings).unwrap();
    let mut draft = store.settings.clone();
    draft.fullscreen = !draft.fullscreen;
    draft.retroarch = temp.path().join("another-runtime.exe");
    std::fs::rename(&path, &backup).unwrap();
    std::fs::create_dir(&path).unwrap(); // Force atomic publication to fail.
    assert!(store.commit_settings(draft.clone()).is_err());
    assert_eq!(serde_json::to_value(&store.settings).unwrap(), before);
    assert_eq!(std::fs::read(&backup).unwrap(), original);
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&backup, &path).unwrap();
    store.commit_settings(draft.clone()).unwrap();
    assert_eq!(
        serde_json::to_value(&store.settings).unwrap(),
        serde_json::to_value(&draft).unwrap()
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap(),
        serde_json::to_value(&draft).unwrap()
    );
}

#[test]
fn failed_library_edit_or_removal_keeps_games_and_saved_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path()).unwrap();
    let game_path = temp.path().join("Game.z64");
    let mut library = store.library.clone();
    library.games.push(Game {
        id: frontend_core::path_id("n64", &game_path),
        title: "Game".into(),
        system: "n64".into(),
        profile_id: "n64-mupen64plus-next".into(),
        path: game_path,
        favorite: false,
        added_at: 0,
        last_played: None,
    });
    store.commit_library(library).unwrap();
    let path = temp.path().join("library.json");
    let backup = temp.path().join("library.original");
    let before = serde_json::to_value(&store.library).unwrap();
    let original = std::fs::read(&path).unwrap();
    std::fs::rename(&path, &backup).unwrap();
    std::fs::create_dir(&path).unwrap();
    for remove in [false, true] {
        let mut draft = store.library.clone();
        if remove {
            draft.games.clear();
        } else {
            draft.games[0].favorite = true;
            draft.games[0].profile_id = "another-core".into();
        }
        assert!(store.commit_library(draft).is_err());
        assert_eq!(serde_json::to_value(&store.library).unwrap(), before);
        assert_eq!(std::fs::read(&backup).unwrap(), original);
    }
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&backup, &path).unwrap();
    let mut draft = store.library.clone();
    draft.games[0].favorite = true;
    store.commit_library(draft).unwrap();
    assert!(store.library.games[0].favorite);
}
