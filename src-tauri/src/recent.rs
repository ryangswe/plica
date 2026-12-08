//! File → Recent Changes: the Markdown and text files changed lately in the user's work folders and
//! Claude Code's plans, newest first, as a file list. It finds what a coding agent just wrote (in a
//! worktree, under `.claude/`) without hunting for its path, and it works the same for any agent.
//!
//! Checkouts, clones and copies write dozens of files in the same second; those bursts are left out so
//! a new worktree doesn't bury the files someone actually wrote.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Manager};

use crate::batch::{why, FileList, Recent, Unreadable};
use crate::AppState;

/// How far back to look.
pub const DAYS: u64 = 7;
/// Most files to list.
pub const LIMIT: usize = 200;
/// This many files written within a second of each other are a checkout or copy, not someone writing.
const BURST: usize = 5;
/// Stop walking after this long, whatever has been found (a huge folder shouldn't hang the list).
const BUDGET: Duration = Duration::from_secs(8);

const DOC_EXTS: &[&str] = &["md", "markdown", "mdx", "txt", "rst", "adoc"];

/// Folders that hold dependencies, build output or caches, never someone's notes.
const SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", "target", "dist", "build", "out", ".venv", "venv", "__pycache__", ".next", ".nuxt",
    ".cache", ".tox", ".mypy_cache", ".pytest_cache", ".ruff_cache", "Pods", "DerivedData", ".gradle", "vendor",
    "site-packages", ".Trash", "Library",
];

/// Folders people commonly keep code in, relative to home. Used when settings name none.
const WORK_DIRS: &[&str] =
    &["Workspace", "workspace", "Projects", "projects", "Developer", "Code", "code", "src", "dev", "repos", "git", "GitHub", "Documents/GitHub"];

/// The folders to scan: `recentFolders` from settings (a list of paths, `~` allowed), else Claude
/// Code's plans and whichever common code folders exist. Also returns the folders named in
/// `recentFolders` that can't be used, with why (a missing default folder is normal and isn't returned).
pub fn roots(home: &Path, configured: Option<Vec<String>>) -> (Vec<PathBuf>, Unreadable) {
    let expand = |s: &str| match s.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if s == "~" => home.to_path_buf(),
        None => PathBuf::from(s),
    };
    let configured = configured.filter(|c| !c.is_empty());
    let report_missing = configured.is_some();
    let candidates: Vec<PathBuf> = match configured {
        Some(list) => list.iter().map(|s| expand(s)).collect(),
        None => std::iter::once(home.join(".claude/plans")).chain(WORK_DIRS.iter().map(|d| home.join(d))).collect(),
    };
    let (mut found, mut unusable): (Vec<(PathBuf, PathBuf)>, Unreadable) = (Vec::new(), Vec::new());
    for dir in candidates {
        match dir.canonicalize() {
            Ok(real) if real.is_dir() => found.push((dir, real)),
            Ok(_) if report_missing => unusable.push((dir, "not a folder".into())),
            Err(e) if report_missing => unusable.push((dir, why(&e))),
            _ => {}
        }
    }
    // The same folder twice (a case-insensitive disk: Workspace = workspace), or a folder inside another
    // one in the list, is scanned once.
    let mut out: Vec<PathBuf> = Vec::new();
    let mut kept: Vec<&PathBuf> = Vec::new();
    for (i, (dir, real)) in found.iter().enumerate() {
        let inside_another = found.iter().enumerate().any(|(j, (_, other))| j != i && real.starts_with(other) && real != other);
        if !inside_another && !kept.contains(&real) {
            kept.push(real);
            out.push(dir.clone());
        }
    }
    (out, unusable)
}

fn is_doc(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| DOC_EXTS.iter().any(|d| d.eq_ignore_ascii_case(e)))
}

fn skip_dir(name: &str) -> bool {
    SKIP_DIRS.contains(&name) || name.ends_with(".egg-info")
}

/// What a scan found, and what it couldn't search.
#[derive(Debug, Default)]
pub struct Walk {
    /// Document files and their change times.
    pub files: Vec<(PathBuf, SystemTime)>,
    /// Folders that couldn't be opened (no permission, a disk error).
    pub unreadable: Vec<PathBuf>,
    /// Folders left out because the time budget ran out.
    pub unvisited: usize,
}

/// Document files under `roots` changed since `since`, with their change times. Symlinks are not
/// followed (a link to an external drive or a parent folder would be slow or loop).
pub fn walk(roots: &[PathBuf], since: SystemTime) -> Walk {
    walk_within(roots, since, BUDGET)
}

/// `walk`, stopping after `budget`: folders found after that are counted, not searched.
fn walk_within(roots: &[PathBuf], since: SystemTime, budget: Duration) -> Walk {
    let queue = Mutex::new(roots.to_vec());
    let busy = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    let unreadable = Mutex::new(Vec::new());
    let unvisited = AtomicUsize::new(0);
    let start = Instant::now();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let dir = {
                    let mut q = queue.lock().unwrap();
                    match q.pop() {
                        Some(d) => {
                            busy.fetch_add(1, Ordering::SeqCst);
                            d
                        }
                        None if busy.load(Ordering::SeqCst) == 0 => break,
                        None => {
                            drop(q);
                            std::thread::sleep(Duration::from_millis(1));
                            continue;
                        }
                    }
                };
                let (mut dirs, mut files) = (Vec::new(), Vec::new());
                match std::fs::read_dir(&dir) {
                    Ok(entries) => {
                        let mut partly = false;
                        for entry in entries {
                            let Ok((entry, kind)) = entry.and_then(|e| e.file_type().map(|k| (e, k))) else {
                                partly = true;
                                continue;
                            };
                            let path = entry.path();
                            if kind.is_dir() {
                                if !skip_dir(&entry.file_name().to_string_lossy()) {
                                    dirs.push(path);
                                }
                            } else if kind.is_file() && is_doc(&path) {
                                if let Some(t) = entry.metadata().ok().and_then(|m| m.modified().ok()).filter(|t| *t >= since) {
                                    files.push((path, t));
                                }
                            }
                        }
                        if partly {
                            unreadable.lock().unwrap().push(dir.clone());
                        }
                    }
                    // Removed while we looked (a deleted worktree): nothing was missed.
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => unreadable.lock().unwrap().push(dir),
                }
                if start.elapsed() < budget {
                    queue.lock().unwrap().extend(dirs);
                } else {
                    unvisited.fetch_add(dirs.len(), Ordering::SeqCst);
                }
                found.lock().unwrap().extend(files);
                busy.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    let mut unreadable = unreadable.into_inner().unwrap();
    unreadable.sort();
    unreadable.dedup();
    Walk { files: found.into_inner().unwrap(), unreadable, unvisited: unvisited.into_inner() }
}

/// Leave out files written in bursts (`BURST` or more within a second of each other), then sort the
/// rest newest first.
pub fn drop_bursts(mut files: Vec<(PathBuf, SystemTime)>) -> Vec<(PathBuf, SystemTime)> {
    files.sort_by_key(|(_, t)| *t);
    let secs: Vec<f64> = files.iter().map(|(_, t)| t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()).collect();
    let (mut lo, mut hi) = (0, 0);
    let mut keep = vec![true; files.len()];
    for (i, &t) in secs.iter().enumerate() {
        while secs[lo] < t - 1.0 {
            lo += 1;
        }
        while hi + 1 < secs.len() && secs[hi + 1] <= t + 1.0 {
            hi += 1;
        }
        keep[i] = hi + 1 - lo < BURST;
    }
    let mut out: Vec<_> = files.into_iter().zip(keep).filter_map(|(f, k)| k.then_some(f)).collect();
    out.reverse();
    out
}

/// Where a file is, shown under its name: its folder relative to the scanned folder, or the scanned
/// folder itself (with `~` for home) when the file sits at its top.
fn detail(path: &Path, roots: &[PathBuf], home: &Path) -> String {
    let parent = path.parent().unwrap_or(path);
    let tilde = |p: &Path| tilde(p, home);
    let root = roots.iter().filter(|r| parent.starts_with(r)).max_by_key(|r| r.components().count());
    match root.map(|r| (r, parent.strip_prefix(r))) {
        Some((r, Ok(rel))) if rel.as_os_str().is_empty() => tilde(r),
        Some((_, Ok(rel))) => rel.display().to_string(),
        _ => tilde(parent),
    }
}

/// A path with `~` for home.
fn tilde(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

/// What the scan couldn't search, for the user, or None when it searched everything: folders from
/// `recentFolders` that can't be used, folders it couldn't open, and folders left when time ran out.
pub fn gaps(unusable: &[(PathBuf, String)], walk: &Walk, home: &Path) -> Option<String> {
    let mut parts = Vec::new();
    let folders = |n: usize| if n == 1 { "1 folder".to_string() } else { format!("{n} folders") };
    if !unusable.is_empty() {
        let n = unusable.len();
        let names: Vec<String> = unusable.iter().take(3).map(|(p, why)| format!("{} ({why})", tilde(p, home))).collect();
        let more = if n > 3 { format!(", and {} more", n - 3) } else { String::new() };
        parts.push(format!("Couldn't use {} from \"recentFolders\" in Plica's settings.json: {}{more}.", folders(n), names.join(", ")));
    }
    if let Some(first) = walk.unreadable.first() {
        let n = walk.unreadable.len();
        let which = if n == 1 { tilde(first, home) } else { format!("{}, such as {}", folders(n), tilde(first, home)) };
        parts.push(format!("Couldn't open {which}."));
    }
    if walk.unvisited > 0 {
        parts.push(format!(
            "Ran out of time ({} seconds) with {}, and everything in them, not searched; to search fewer, list the folders you want in \"recentFolders\" in Plica's settings.json.",
            BUDGET.as_secs(),
            folders(walk.unvisited)
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The recent-changes list for these folders (None when nothing changed lately) and what the scan
/// couldn't search.
pub fn list(roots: &[PathBuf], home: &Path, now: SystemTime) -> (Option<FileList>, Walk) {
    let since = now.checked_sub(Duration::from_secs(DAYS * 86_400)).unwrap_or(UNIX_EPOCH);
    let mut walk = walk(roots, since);
    let mut files = drop_bursts(std::mem::take(&mut walk.files));
    files.truncate(LIMIT);
    if files.is_empty() {
        return (None, walk);
    }
    let recent = files
        .iter()
        .map(|(p, t)| Recent { detail: detail(p, roots, home), modified: t.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 })
        .collect();
    (Some(FileList { folder: None, files: files.into_iter().map(|(p, _)| p).collect(), recent: Some(recent) }), walk)
}

/// Scan and show the list: in the window that already shows Recent Changes (refreshing it), else in
/// `from` if that window is empty, else in a new window. Slow folders take a few seconds, so call this
/// off the main thread.
pub fn open(app: &AppHandle, from: Option<String>) {
    let Ok(home) = app.path().home_dir() else { return };
    let (roots, unusable) = roots(&home, crate::settings::recent_folders(app));
    if let Some(label) = &from {
        crate::notify(app, Some(label), "Looking for recent changes…");
    }
    let (list, walk) = list(&roots, &home, SystemTime::now());
    let gaps = gaps(&unusable, &walk, &home);
    let Some(list) = list else {
        crate::notify(app, from.as_deref(), &nothing_found(&roots, gaps.as_deref(), &home));
        return;
    };
    let target = from.filter(|label| {
        let state = app.state::<AppState>();
        let windows = state.windows.lock().unwrap();
        let already = windows.values().any(|w| w.list.as_ref().is_some_and(|l| l.recent.is_some()));
        !already && windows.get(label).is_some_and(|w| w.current.is_none() && w.pending.is_none() && w.list.is_none())
    });
    let label = crate::open_list(app, list, target);
    if let Some(gaps) = gaps {
        crate::notify(app, label.as_deref(), &format!("Recent Changes may be missing files. {gaps}"));
    }
}

/// The message when the scan found nothing. It only says nothing changed when it searched everything.
fn nothing_found(roots: &[PathBuf], gaps: Option<&str>, home: &Path) -> String {
    let names: Vec<String> = roots.iter().map(|r| tilde(r, home)).collect();
    match (names.is_empty(), gaps) {
        (true, None) => "No folders to look in. Add some to \"recentFolders\" in Plica's settings.json.".to_string(),
        (true, Some(gaps)) => format!("No folders to look in. {gaps}"),
        (false, None) => format!("No Markdown or text files changed in the last {DAYS} days in {}.", names.join(", ")),
        (false, Some(gaps)) => {
            format!("Found no Markdown or text files changed in the last {DAYS} days in {}, but the search wasn't complete. {gaps}", names.join(", "))
        }
    }
}

#[tauri::command]
pub fn recent_changes(app: AppHandle, window: tauri::WebviewWindow) {
    let label = window.label().to_string();
    std::thread::spawn(move || open(&app, Some(label)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn bursts_are_left_out_and_the_rest_is_newest_first() {
        let mut files: Vec<(PathBuf, SystemTime)> = vec![("a.md".into(), at(100)), ("b.md".into(), at(200)), ("c.md".into(), at(150))];
        // A checkout: six files in the same second.
        files.extend((0..6).map(|i| (PathBuf::from(format!("wt/{i}.md")), at(500))));
        let names: Vec<_> = drop_bursts(files).into_iter().map(|(p, _)| p).collect();
        assert_eq!(names, vec![PathBuf::from("b.md"), "c.md".into(), "a.md".into()]);
        // Four files in a second (a small git pull) stay.
        let small: Vec<_> = (0..4).map(|i| (PathBuf::from(format!("{i}.md")), at(10))).collect();
        assert_eq!(drop_bursts(small).len(), 4);
    }

    #[test]
    fn walks_documents_only_skipping_dependencies_old_files_and_links() {
        let dir = std::env::temp_dir().join(format!("plica-test-recent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for d in ["repo/.claude/worktrees/x", "repo/node_modules/pkg", "repo/.git", "repo/docs"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        for f in ["repo/.claude/worktrees/x/plan.md", "repo/docs/notes.TXT", "repo/main.rs", "repo/node_modules/pkg/README.md", "repo/.git/x.md", "repo/old.md"] {
            fs::write(dir.join(f), "x").unwrap();
        }
        File::options().write(true).open(dir.join("repo/old.md")).unwrap().set_modified(at(1000)).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("repo"), dir.join("repo/docs/loop")).unwrap();
        let w = walk(std::slice::from_ref(&dir), at(2000));
        assert!(w.unreadable.is_empty() && w.unvisited == 0);
        let mut found: Vec<_> = w.files.into_iter().map(|(p, _)| p.strip_prefix(&dir).unwrap().to_path_buf()).collect();
        found.sort();
        assert_eq!(found, vec![PathBuf::from("repo/.claude/worktrees/x/plan.md"), "repo/docs/notes.TXT".into()]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn roots_default_to_existing_code_folders_once_each() {
        let home = std::env::temp_dir().join(format!("plica-test-home-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".claude/plans")).unwrap();
        fs::create_dir_all(home.join("Projects")).unwrap();
        let (got, missing) = roots(&home, None);
        assert!(got.contains(&home.join(".claude/plans")));
        assert_eq!(got.iter().filter(|r| r.to_string_lossy().to_lowercase().ends_with("projects")).count(), 1);
        assert!(missing.is_empty(), "a missing default folder is normal: {missing:?}");
        // A folder named in recentFolders that doesn't exist is reported, not silently dropped.
        assert_eq!(roots(&home, Some(vec!["~/Projects".into(), "/nope".into()])), (vec![home.join("Projects")], vec![(PathBuf::from("/nope"), "not found".to_string())]));
        // A folder inside another one in the list is scanned once, as part of the outer one.
        fs::create_dir_all(home.join("Projects/app")).unwrap();
        assert_eq!(roots(&home, Some(vec!["~/Projects/app".into(), "~/Projects".into()])).0, vec![home.join("Projects")]);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn detail_is_the_folder_relative_to_the_scanned_one() {
        let home = Path::new("/u");
        let roots = [PathBuf::from("/u/Workspace"), PathBuf::from("/u/.claude/plans")];
        assert_eq!(detail(Path::new("/u/Workspace/plica/docs/a.md"), &roots, home), "plica/docs");
        assert_eq!(detail(Path::new("/u/.claude/plans/p.md"), &roots, home), "~/.claude/plans");
        assert_eq!(detail(Path::new("/elsewhere/a.md"), &roots, home), "/elsewhere");
    }

    #[test]
    fn counts_folders_left_when_time_runs_out() {
        let dir = std::env::temp_dir().join(format!("plica-test-recent-budget-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for d in ["a/deep", "b", "c"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        fs::write(dir.join("top.md"), "x").unwrap();
        fs::write(dir.join("a/deep/later.md"), "x").unwrap();
        // No time at all: the folder given is read, the three inside it are counted, not searched.
        let w = walk_within(std::slice::from_ref(&dir), at(0), Duration::ZERO);
        assert_eq!((w.files.len(), w.unvisited), (1, 3));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn reports_folders_it_cannot_open() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("plica-test-recent-locked-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("locked")).unwrap();
        fs::write(dir.join("locked/secret.md"), "x").unwrap();
        fs::set_permissions(dir.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        // Given twice (nested roots used to do this), it's still named once.
        let w = walk(&[dir.clone(), dir.join("locked")], at(0));
        fs::set_permissions(dir.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(w.files.is_empty());
        assert_eq!(w.unreadable, vec![dir.join("locked")]);
    }

    #[test]
    fn says_what_it_could_not_search() {
        let home = Path::new("/u");
        let complete = Walk::default();
        assert_eq!(gaps(&[], &complete, home), None);
        let roots = [PathBuf::from("/u/Workspace")];
        assert_eq!(nothing_found(&roots, None, home), "No Markdown or text files changed in the last 7 days in ~/Workspace.");
        // A partial search never claims nothing changed.
        let partial = Walk { unreadable: vec!["/u/Workspace/a".into(), "/u/Workspace/b".into()], unvisited: 40, ..Default::default() };
        let msg = gaps(&[(PathBuf::from("/u/Wrokspace"), "not found".into())], &partial, home).unwrap();
        assert_eq!(
            msg,
            "Couldn't use 1 folder from \"recentFolders\" in Plica's settings.json: ~/Wrokspace (not found). \
             Couldn't open 2 folders, such as ~/Workspace/a. \
             Ran out of time (8 seconds) with 40 folders, and everything in them, not searched; to search fewer, list the folders you want in \"recentFolders\" in Plica's settings.json."
        );
        let found = nothing_found(&roots, Some(&msg), home);
        assert!(found.starts_with("Found no Markdown or text files changed in the last 7 days in ~/Workspace, but the search wasn't complete. Couldn't use"), "{found}");
        let one = Walk { unreadable: vec!["/u/Workspace/a".into()], ..Default::default() };
        assert_eq!(gaps(&[], &one, home).unwrap(), "Couldn't open ~/Workspace/a.");
        assert_eq!(nothing_found(&[], Some("Couldn't find 1 folder."), home), "No folders to look in. Couldn't find 1 folder.");
    }

    /// Times a scan of this machine's real folders: `cargo test scan_real -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn scan_real() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        let (roots, _) = roots(&home, None);
        let t = Instant::now();
        let (list, walk) = list(&roots, &home, SystemTime::now());
        println!("roots {roots:?}\n{} files in {:?}; {}", list.as_ref().map_or(0, |l| l.files.len()), t.elapsed(), gaps(&[], &walk, &home).unwrap_or_default());
        for (p, r) in list.iter().flat_map(|l| l.files.iter().zip(l.recent.as_ref().unwrap())).take(15) {
            println!("{}  [{}]", p.display(), r.detail);
        }
    }
}
