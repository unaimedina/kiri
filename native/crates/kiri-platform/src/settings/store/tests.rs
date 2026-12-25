use super::*;
use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

/// A store on a file of its own, deleted at the end of the test.
struct Fixture {
    folder: PathBuf,
    store: Arc<Store>,
    changes: Receiver<Change>,
}

impl Fixture {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("kiri-set-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let (sender, changes) = channel();
        let store = Store::new(folder.join("settings.json"), move |change| {
            let _ = sender.send(change);
        });
        Self {
            folder,
            store: Arc::new(store),
            changes,
        }
    }

    fn with_file(test: &str, text: &str) -> Self {
        let fixture = Self::new(test);
        fixture.write(text);
        fixture.store.load().unwrap();
        fixture
    }

    fn write(&self, text: &str) {
        fs::write(&self.store.path, text).unwrap();
    }

    fn file(&self) -> String {
        fs::read_to_string(&self.store.path).unwrap()
    }

    fn get(&self, key: &str) -> Option<String> {
        self.store
            .with(key, |value| Some(value?.as_str()?.to_owned()))
    }

    /// `key=value` or `key-` for each announcement so far, with a `*` if it was external.
    fn announced(&self) -> Vec<String> {
        self.changes
            .try_iter()
            .map(|change| {
                let mark = if change.external { "*" } else { "" };
                match change.value {
                    Some(value) => format!("{mark}{}={value}", change.key),
                    None => format!("{mark}{}-", change.key),
                }
            })
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn a_store_works_before_it_is_loaded() {
    let f = Fixture::new("early");
    assert_eq!(f.get("kiri-theme"), None);
    assert!(f.store.all().is_empty());
    f.store.set("kiri-theme", Some("dark")).unwrap();
    assert_eq!(f.get("kiri-theme").as_deref(), Some("dark"));
    f.store.load().unwrap();
    assert_eq!(f.announced(), ["kiri-theme=dark"]);
}

#[test]
fn a_save_keeps_everything_else() {
    let f = Fixture::with_file(
        "keep",
        "\u{feff}{ \"z\": [1, 2], \"kiri-a\": true, \"kiri-b\": \"1\" }",
    );
    f.store.set("kiri-b", Some("2")).unwrap();
    assert_eq!(f.file(), r#"{"z":[1,2],"kiri-a":true,"kiri-b":"2"}"#);
    assert_eq!(f.get("kiri-a"), None);
    assert_eq!(f.store.all()["kiri-a"], "true");
}

#[test]
fn a_save_that_changes_nothing_is_announced_but_not_written() {
    let text = r#"{ "kiri-a": "1" }"#;
    let f = Fixture::with_file("same", text);
    f.store.set("kiri-a", Some("1")).unwrap();
    f.store.set("kiri-b", None).unwrap();
    assert_eq!(f.file(), text);
    assert_eq!(f.announced(), ["kiri-a=1", "kiri-b-"]);
}

#[test]
fn a_save_also_announces_edits_the_watcher_has_not_seen() {
    let f = Fixture::with_file("race", r#"{"kiri-a":"1","kiri-b":"1"}"#);
    f.write(r#"{"kiri-a":"9","kiri-b":"1"}"#);
    f.store.set("kiri-b", Some("2")).unwrap();
    f.store.refresh();
    assert_eq!(f.announced(), ["*kiri-a=9", "kiri-b=2"]);
}

#[test]
fn a_damaged_file_is_never_overwritten_by_a_save() {
    let f = Fixture::new("damaged");
    f.write("{\"kiri-a\": ");
    assert!(f.store.load().is_err());
    assert!(f.store.set("kiri-a", Some("1")).is_err());
    assert_eq!(f.file(), "{\"kiri-a\": ");
    assert_eq!(f.get("kiri-a"), None);
    assert!(f.announced().is_empty());
}

#[test]
fn parallel_saves_keep_every_key_and_their_order() {
    let f = Fixture::new("parallel");
    std::thread::scope(|scope| {
        for thread in 0..12 {
            let store = &f.store;
            scope.spawn(move || {
                store.set(&format!("kiri-{thread}"), Some("x")).unwrap();
                store.set("kiri-last", Some(&thread.to_string())).unwrap();
            });
        }
    });
    let saved = document::read(&f.store.path).unwrap().0;
    assert_eq!(saved.len(), 13);
    assert_eq!(f.store.cached(), saved);
    let last = f.changes.try_iter().filter(|c| c.key == "kiri-last").last();
    assert_eq!(last.unwrap().value, f.get("kiri-last"));
}

/// Opens the file like a program that lets others read it but not replace it.
fn hold(path: &Path) -> fs::File {
    const FILE_SHARE_READ: u32 = 1;
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .unwrap()
}

#[test]
fn a_save_waits_for_a_file_held_for_a_moment() {
    let f = Fixture::with_file("held", r#"{"kiri-a":"1"}"#);
    let held = hold(&f.store.path);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        drop(held);
    });
    f.store.set("kiri-a", Some("2")).unwrap();
    release.join().unwrap();
    assert_eq!(f.get("kiri-a").as_deref(), Some("2"));
}

#[test]
fn a_failed_save_changes_nothing_and_can_be_repeated() {
    let f = Fixture::with_file("stuck", r#"{"kiri-a":"1"}"#);
    let held = hold(&f.store.path);
    assert!(f.store.set("kiri-a", Some("2")).is_err());
    assert_eq!(f.file(), r#"{"kiri-a":"1"}"#);
    assert_eq!(f.get("kiri-a").as_deref(), Some("1"));
    assert!(f.announced().is_empty());
    assert_eq!(fs::read_dir(&f.folder).unwrap().count(), 1);
    drop(held);
    f.store.set("kiri-a", Some("2")).unwrap();
    assert_eq!(f.announced(), ["kiri-a=2"]);
}

#[test]
fn refreshing_announces_only_what_others_changed() {
    let f = Fixture::with_file("refresh", r#"{"kiri-a":"1","kiri-b":"1"}"#);
    f.store.set("kiri-c", Some("1")).unwrap();
    f.store.refresh();
    assert_eq!(f.announced(), ["kiri-c=1"]);
    f.write(r#"{"kiri-a":2,"kiri-c":"1"}"#);
    f.store.refresh();
    assert_eq!(f.announced(), ["*kiri-a=2", "*kiri-b-"]);
    f.write("{");
    f.store.refresh();
    assert!(f.announced().is_empty());
    assert_eq!(f.get("kiri-c").as_deref(), Some("1"));
}

#[test]
fn old_keys_are_renamed_on_disk_only_when_asked() {
    let old = format!(r#"{{"{}theme":"dark"}}"#, crate::legacy::KEY_PREFIX);
    let f = Fixture::with_file("legacy", &old);
    f.store.refresh();
    assert_eq!(f.get("kiri-theme").as_deref(), Some("dark"));
    assert!(f.announced().is_empty());
    assert_eq!(f.file(), old);
    f.store.rename_old_keys().unwrap();
    assert_eq!(f.file(), r#"{"kiri-theme":"dark"}"#);
}

const MIXED: &str = r#"{"kiri-a":"1","kiri-b":"1","kiri-first-run":"false","mine":7}"#;

#[test]
fn an_import_replaces_the_preferences_only() {
    let f = Fixture::with_file("import", MIXED);
    let new = document::parse(br#"{"kiri-a":"1","kiri-c":false}"#).unwrap();
    f.store.replace(new).unwrap();
    assert_eq!(
        f.file(),
        r#"{"kiri-a":"1","kiri-c":false,"kiri-first-run":"false","mine":7}"#
    );
    assert_eq!(f.announced(), ["kiri-a=1", "kiri-b-", "kiri-c=false"]);
    f.store.refresh();
    assert!(f.announced().is_empty());
}

#[test]
fn a_reset_removes_the_preferences_only() {
    let f = Fixture::with_file("reset", MIXED);
    f.store.replace(Settings::new()).unwrap();
    assert_eq!(f.file(), r#"{"kiri-first-run":"false","mine":7}"#);
    assert_eq!(f.announced(), ["kiri-a-", "kiri-b-"]);
}

#[test]
fn a_reset_sets_a_damaged_file_aside() {
    let f = Fixture::with_file("aside", MIXED);
    f.write("{oops");
    f.store.replace(Settings::new()).unwrap();
    let aside = f.folder.join("settings.json.damaged");
    assert_eq!(fs::read_to_string(aside).unwrap(), "{oops");
    // What was last known still counts.
    assert_eq!(f.file(), r#"{"kiri-first-run":"false","mine":7}"#);
    assert_eq!(f.announced(), ["kiri-a-", "kiri-b-"]);
}

#[test]
fn an_export_keeps_the_formatting() {
    let f = Fixture::with_file("export", "{\n  \"kiri-a\" : \"1\"\n}\n");
    let target = f.folder.join("copy.json");
    fs::write(&target, "old").unwrap();
    f.store.export(&target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), f.file());
    f.write("{");
    assert!(f.store.export(&target).is_err());
    fs::remove_file(&f.store.path).unwrap();
    assert!(f.store.export(&target).is_err());
}

#[test]
fn an_edit_on_disk_is_noticed() {
    let f = Fixture::with_file("watch", r#"{"kiri-a":"1"}"#);
    let (store, folder) = (f.store.clone(), f.folder.clone());
    let (ready, watching) = channel();
    std::thread::spawn(move || {
        crate::settings::watch::each_change(&folder, || ready.send(()).unwrap(), || store.refresh())
    });
    watching.recv().unwrap();
    // The first wait starts just after the signal.
    std::thread::sleep(Duration::from_millis(100));
    atomic_write_file(&f.store.path, br#"{"kiri-a":"2"}"#).unwrap();
    let change = f.changes.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(change.value.as_deref(), Some("2"));
    assert!(change.external);
}
