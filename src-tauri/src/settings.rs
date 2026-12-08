//! A small JSON settings file in the app's config folder (macOS:
//! ~/Library/Application Support/dev.plica.viewer/settings.json), e.g.
//! {"editor": "com.microsoft.VSCode", "recent": ["..."], "remoteContent": false}.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager};

/// One read-modify-write at a time, so two threads saving different keys can't drop each other's.
static WRITE: Mutex<()> = Mutex::new(());
/// The "settings.json has an error" notice is shown once per run.
static WARNED: AtomicBool = AtomicBool::new(false);

type Settings = serde_json::Map<String, serde_json::Value>;

fn path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("settings.json"))
}

/// The settings in `file`. A missing or empty file is no settings; a file that can't be read or isn't a JSON
/// object is an error, so a typo in a hand edit is never mistaken for "no settings" and overwritten.
fn load(file: &Path) -> Result<Settings, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::new()),
        Err(e) => return Err(format!("couldn't read it ({e})")),
    };
    if text.trim().is_empty() {
        return Ok(Settings::new()); // nothing in it to lose
    }
    match serde_json::from_str(&text) {
        Ok(serde_json::Value::Object(map)) => Ok(map),
        Ok(_) => Err("it isn't a JSON object ({...})".to_string()),
        Err(e) => Err(format!("it isn't valid JSON (line {}, column {})", e.line(), e.column())),
    }
}

/// Why a setting wasn't saved.
#[derive(Debug)]
enum SaveError {
    /// The file has an error (or can't be read); it is left as it is.
    Broken(String),
    /// Writing failed (disk full, permissions, a file held open on Windows...).
    Io(String),
}

/// Set one key in `file` and keep the rest. Refuses (and changes nothing) when the file has an error. The
/// new file is written and flushed next to it, then renamed over it, so a reader (or a crash) never leaves
/// half a file. A symlinked settings.json stays a symlink: the file it points to is the one replaced.
fn update(file: &Path, key: &str, value: serde_json::Value) -> Result<(), SaveError> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = load(file).map_err(SaveError::Broken)?;
    map.insert(key.to_string(), value);
    let text = serde_json::to_string_pretty(&map).map_err(|e| SaveError::Io(e.to_string()))?;
    let target = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| SaveError::Io(format!("couldn't create its folder ({e})")))?;
    }
    let tmp = target.with_extension("json.tmp");
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    let result = written.and_then(|()| std::fs::rename(&tmp, &target));
    result.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        SaveError::Io(format!("couldn't write it ({e})"))
    })
}

/// The settings, or none (defaults) if the file has an error; `write` then refuses to touch it.
pub fn read(app: &AppHandle) -> serde_json::Value {
    let map = path(app).map(|p| load(&p).unwrap_or_default()).unwrap_or_default();
    serde_json::Value::Object(map)
}

pub fn write(app: &AppHandle, key: &str, value: serde_json::Value) {
    let Some(file) = path(app) else { return };
    let Err(err) = update(&file, key, value) else { return };
    let msg = match &err {
        SaveError::Broken(why) => format!(
            "Plica's settings file has an error, so settings changes aren't saved until it's fixed or deleted: {why}. {}",
            file.display()
        ),
        SaveError::Io(why) => format!("Couldn't save Plica's settings: {why}. {}", file.display()),
    };
    eprintln!("plica: not saving \"{key}\": {msg}");
    // Once per run, into a window that's already open (a settings write never opens one). Counted as shown
    // only once a window got it.
    if WARNED.load(Ordering::Relaxed) {
        return;
    }
    let focused = app.webview_windows().into_iter().find(|(_, w)| w.is_focused().unwrap_or(false));
    if let Some((label, _)) = focused {
        WARNED.store(true, Ordering::Relaxed);
        crate::notify(app, Some(&label), &msg);
    }
}

/// Whether remote images load automatically. Off unless the user chose "Always load".
pub fn remote_content(app: &AppHandle) -> bool {
    read(app).get("remoteContent").and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Save the remote-content preference and tell every window (and the macOS menu) about it.
pub fn set_remote_content(app: &AppHandle, allowed: bool) {
    write(app, "remoteContent", serde_json::Value::Bool(allowed));
    #[cfg(target_os = "macos")]
    crate::menu::set_remote_checked(app, allowed);
    let _ = app.emit("remote-content", allowed);
}

/// Open groups of files as native tabs instead of one window with a file list (macOS; off by default).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn groups_as_tabs(app: &AppHandle) -> bool {
    read(app).get("groupsAsTabs").and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Folders File → Recent Changes looks in (`recentFolders`, paths with `~` allowed); None for the defaults.
pub fn recent_folders(app: &AppHandle) -> Option<Vec<String>> {
    let v = read(app).get("recentFolders")?.as_array()?.iter().filter_map(|s| s.as_str().map(str::to_string)).collect();
    Some(v)
}

#[tauri::command]
pub fn get_remote_content(app: AppHandle) -> bool {
    remote_content(&app)
}

#[tauri::command]
pub fn save_remote_content(app: AppHandle, allowed: bool) {
    set_remote_content(&app, allowed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("plica-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn keeps_other_keys_and_creates_a_missing_file() {
        let file = temp("keep");
        update(&file, "editor", json!("com.microsoft.VSCode")).unwrap();
        update(&file, "remoteContent", json!(true)).unwrap();
        let map = load(&file).unwrap();
        assert_eq!(map["editor"], json!("com.microsoft.VSCode"));
        assert_eq!(map["remoteContent"], json!(true));
        assert!(!file.with_extension("json.tmp").exists());
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        // A hand edit with a typo used to read as {} and be overwritten with {} plus one key.
        for broken in ["{\"editor\": \"code\", \"recentFolders\": [\"~/notes\",]}", "[1, 2]", "{\"editor\": "] {
            let file = temp("broken");
            std::fs::write(&file, broken).unwrap();
            assert!(load(&file).is_err(), "{broken:?} should be an error");
            assert!(matches!(update(&file, "recent", json!(["/a.md"])), Err(SaveError::Broken(_))));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
        }
    }

    #[test]
    fn an_empty_file_is_no_settings() {
        let file = temp("empty");
        std::fs::write(&file, "\n").unwrap();
        update(&file, "editor", json!("code")).unwrap();
        assert_eq!(load(&file).unwrap()["editor"], json!("code"));
    }

    #[test]
    fn the_error_says_where() {
        let file = temp("where");
        std::fs::write(&file, "{\n  \"editor\": \"code\"\n  \"recent\": []\n}").unwrap();
        let err = load(&file).unwrap_err();
        assert!(err.contains("line 3"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_file_stays_a_symlink() {
        let file = temp("link");
        let real = file.with_file_name("dotfiles-settings.json");
        std::fs::write(&real, "{\"editor\": \"code\"}").unwrap();
        std::os::unix::fs::symlink(&real, &file).unwrap();
        update(&file, "remoteContent", json!(true)).unwrap();
        assert!(std::fs::symlink_metadata(&file).unwrap().file_type().is_symlink());
        let map = load(&real).unwrap();
        assert_eq!((map["editor"].clone(), map["remoteContent"].clone()), (json!("code"), json!(true)));
    }

    #[test]
    fn concurrent_writes_keep_every_key() {
        let file = temp("threads");
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let file = file.clone();
                std::thread::spawn(move || update(&file, &format!("k{i}"), json!(i)).unwrap())
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(load(&file).unwrap().len(), 8);
    }
}
