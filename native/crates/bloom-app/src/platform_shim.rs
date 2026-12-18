//! TEMPORARY stand-in for `bloom_platform` (being ported in parallel). It exposes the agreed
//! signatures so bloom-app compiles; delete this file and change the single
//! `use platform_shim as platform;` line in `main.rs` to `use bloom_platform as platform;`
//! once bloom-platform lands. Code in bloom-app must only reach the platform through
//! `crate::platform::...`.
//!
//! Behaviour here is deliberately minimal: settings are read from the real settings.json but
//! writes stay in memory (so a dev shell never clobbers the installed Bloom's file); the bus
//! only delivers what is emitted in-process; `lifecycle` (not part of the agreed contract)
//! re-shows the native taskbar and has no AppBars to release.
#![allow(dead_code)]

pub mod bus {
    use std::sync::{Arc, RwLock};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Edge {
        Top,
        Bottom,
        Left,
        Right,
    }

    /// Mirrors today's backend events. Consumers must keep a `_ => {}` arm: the real enum
    /// carries more variants and payloads than this shim.
    #[derive(Clone, Debug)]
    pub enum Event {
        SettingChanged {
            key: String,
            value: Option<String>,
            external: bool,
        },
        MediaUpdate,
        VolumeChange {
            volume: f32,
            muted: bool,
        },
        WindowsChanged,
        DockOverlap(bool),
        EdgeHover {
            edge: Edge,
            hovered: bool,
        },
        StartMenuToggle,
        SystemAccentChanged(String),
        OpenSettings,
    }

    type Sink = Arc<dyn Fn(Event) + Send + Sync>;
    static SINK: RwLock<Option<Sink>> = RwLock::new(None);

    pub fn set_sink(f: impl Fn(Event) + Send + Sync + 'static) {
        *SINK.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    pub fn emit(event: Event) {
        let sink = SINK.read().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(sink) = sink {
            sink(event);
        }
    }
}

pub mod settings {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::RwLock;

    static CACHE: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

    pub fn config_dir() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_default();
        base.join("com.unaimedina.bloom")
    }

    pub fn init() -> std::io::Result<()> {
        let path = config_dir().join("settings.json");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let mut cache = CACHE.write().unwrap_or_else(|e| e.into_inner());
        if let Some(map) = value.as_object() {
            for (k, v) in map {
                let s = match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Null => continue,
                    other => other.to_string(),
                };
                cache.insert(k.clone(), s);
            }
        }
        Ok(())
    }

    pub fn get(key: &str) -> Option<String> {
        CACHE
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
    }

    pub fn set(key: &str, value: Option<&str>) -> Result<(), String> {
        {
            let mut cache = CACHE.write().unwrap_or_else(|e| e.into_inner());
            match value {
                Some(v) => cache.insert(key.to_string(), v.to_string()),
                None => cache.remove(key),
            };
        }
        super::bus::emit(super::bus::Event::SettingChanged {
            key: key.to_string(),
            value: value.map(str::to_string),
            external: false,
        });
        Ok(())
    }

    pub fn all() -> BTreeMap<String, String> {
        CACHE.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

pub mod windows {
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Role {
        Notch,
        Dock,
        Overlay,
        Settings,
        Start,
    }

    static HWNDS: Mutex<Option<HashMap<Role, isize>>> = Mutex::new(None);

    pub fn register(role: Role, hwnd: isize) {
        HWNDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(role, hwnd);
    }

    pub fn unregister(role: Role) {
        if let Some(m) = HWNDS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            m.remove(&role);
        }
    }

    pub fn hwnd(role: Role) -> Option<isize> {
        HWNDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|m| m.get(&role).copied())
    }
}

/// NOT in the agreed contract: what bloom-app needs on every exit path. Ask bloom-platform
/// for equivalents (`restore_taskbar`, `release_appbars`) when swapping the shim out.
/// The shim never hides the taskbar, so restoring only acts after [`lifecycle::hide_taskbar`]
/// (otherwise it would fight an installed Bloom that legitimately hides it).
pub mod lifecycle {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, FindWindowW, ShowWindow, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOW,
    };

    static HIDDEN_BY_US: AtomicBool = AtomicBool::new(false);

    fn set_all(cmd: SHOW_WINDOW_CMD) {
        unsafe {
            if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) {
                let _ = ShowWindow(h, cmd);
            }
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), None) {
                let _ = ShowWindow(h, cmd);
                after = Some(h);
            }
        }
    }

    /// Hides the primary and every secondary native taskbar (not called by the shell yet).
    pub fn hide_taskbar() {
        HIDDEN_BY_US.store(true, Relaxed);
        set_all(SW_HIDE);
    }

    /// Re-shows the native taskbars if this process hid them.
    pub fn restore_taskbar() {
        if HIDDEN_BY_US.swap(false, Relaxed) {
            set_all(SW_SHOW);
        }
    }

    /// The shim registers no AppBars, so there is nothing to release.
    pub fn release_appbars() {}
}
