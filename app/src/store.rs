use std::collections::HashMap;
use std::path::PathBuf;

use quarry_core::ConnConfig;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Prefs {
    pub light: bool,
    pub page_size: u64,
    pub sidebar: f32,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct HistoryItem {
    pub sql: String,
    pub at: i64,
    pub ok: bool,
    pub ms: f64,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Store {
    pub connections: Vec<ConnConfig>,
    pub prefs: Prefs,
    pub history: HashMap<String, Vec<HistoryItem>>,
    pub drafts: HashMap<String, String>,
}

pub fn dir() -> PathBuf {
    if let Ok(p) = std::env::var("QUARRY_HOME") {
        return PathBuf::from(p);
    }

    let base = std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));

    base.join("quarry")
}

impl Store {
    pub fn load() -> Store {
        let path = dir().join("quarry.json");
        let mut s: Store = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if s.prefs.page_size == 0 {
            s.prefs.page_size = 300;
        }

        if s.prefs.sidebar < 200.0 {
            s.prefs.sidebar = 264.0;
        }

        s
    }

    pub fn save(&self) {
        let d = dir();
        let _ = std::fs::create_dir_all(&d);
        let path = d.join("quarry.json");
        let tmp = d.join("quarry.json.tmp");
        let body = match serde_json::to_string_pretty(self) {
            Ok(b) => b,
            Err(_) => return,
        };
        if std::fs::write(&tmp, body).is_err() {
            return;
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }

        let _ = std::fs::rename(tmp, path);
    }

    pub fn remember(&mut self, conn: &str, sql: &str, ok: bool, ms: f64) {
        let list = self.history.entry(conn.to_string()).or_default();
        list.retain(|h| h.sql != sql);
        list.insert(0, HistoryItem { sql: sql.to_string(), at: now(), ok, ms });
        list.truncate(300);
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}
