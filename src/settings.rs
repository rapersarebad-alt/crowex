//! User settings: one JSON file, validated on every load and every save from the UI.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Appearance {
    pub preset: String,
    pub bg: String,
    pub ink: String,
    pub accent: String,
    pub shine: f64,
    pub glow: f64,
    pub radius: u32,
    pub font: String,
    pub scale: f64,
    pub motion: f64,
    pub reduce_motion: bool,
    pub favicons: bool,
    pub full_url: bool,
    pub compact: bool,
    pub side_width: u32,
    pub side_open: bool,
    pub frame: u32,
    /// "side" for the tab sidebar, "top" for a classic tab strip
    pub tabs: String,
    /// background picture behind the glass: sunrise, lagoon, blossom, meadow, dusk or none
    pub wallpaper: String,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            preset: "light".into(), bg: "#f2f2f7".into(), ink: "#1d1d1f".into(), accent: "#007aff".into(),
            shine: 0.15, glow: 0.0, radius: 12, font: "inter".into(), scale: 1.0, motion: 1.0,
            reduce_motion: false, favicons: true, full_url: false, compact: false, side_width: 248,
            side_open: true, frame: 8, tabs: "side".into(), wallpaper: "sunrise".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Search { pub engine: String, pub custom: String }
impl Default for Search { fn default() -> Self { Self { engine: "duckduckgo".into(), custom: String::new() } } }

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Startup { pub mode: String, pub home: String, pub widgets: bool }
impl Default for Startup { fn default() -> Self { Self { mode: "newtab".into(), home: String::new(), widgets: true } } }

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Privacy {
    pub level: u8,
    pub cosmetic: bool,
    pub cookies: u8,
    pub gpc: bool,
    pub youtube: bool,
    pub https_first: bool,
    pub allow: Vec<String>,
    /// let sites show notifications (as a green tab and a message)
    pub notifications: bool,
}
impl Default for Privacy {
    fn default() -> Self { Self { level: 2, cosmetic: true, cookies: 2, gpc: true, youtube: true, https_first: true, allow: vec![], notifications: true } }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Ai { pub provider: String, pub custom: String, pub width: u32 }
impl Default for Ai { fn default() -> Self { Self { provider: "claude".into(), custom: String::new(), width: 420 } } }

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Agent { pub enabled: bool, pub port: u16, pub key: String }
impl Default for Agent { fn default() -> Self { Self { enabled: false, port: 47615, key: String::new() } } }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Todo { pub text: String, pub done: bool }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Fav { pub name: String, pub url: String }

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub onboarded: bool,
    pub appearance: Appearance,
    pub search: Search,
    pub startup: Startup,
    pub privacy: Privacy,
    pub ai: Ai,
    pub agent: Agent,
    pub favorites: Vec<Fav>,
    pub devtools: bool,
    /// the Notes and To-do widgets on the new tab page
    pub notes: String,
    pub todos: Vec<Todo>,
}
impl Default for Settings {
    fn default() -> Self {
        let f = |n: &str, u: &str| Fav { name: n.into(), url: u.into() };
        Self {
            onboarded: false,
            appearance: Appearance::default(),
            search: Search::default(),
            startup: Startup::default(),
            privacy: Privacy::default(),
            ai: Ai::default(),
            agent: Agent::default(),
            favorites: vec![f("DuckDuckGo", "https://duckduckgo.com"), f("Claude", "https://claude.ai"), f("ChatGPT", "https://chatgpt.com"), f("GitHub", "https://github.com"), f("Wikipedia", "https://wikipedia.org"), f("YouTube", "https://youtube.com")],
            devtools: false,
            notes: String::new(),
            todos: vec![],
        }
    }
}

/// Window size and the tabs to restore. Kept apart from settings so the UI can never write it.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Session { pub w: f64, pub h: f64, pub max: bool, pub tabs: Vec<String>, pub active: usize }

fn hex_ok(s: &str) -> bool { s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit()) }
fn one_of(v: &mut String, ok: &[&str], def: &str) { if !ok.contains(&v.as_str()) { *v = def.into() } }
fn cap(v: &mut String, n: usize) { if v.len() > n { let mut i = n; while !v.is_char_boundary(i) { i -= 1 } v.truncate(i) } }
fn web_url(v: &mut String) { cap(v, 400); if !(v.starts_with("https://") || v.starts_with("http://")) { v.clear() } }
fn host_ok(h: &str) -> bool { !h.is_empty() && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') }

impl Settings {
    /// Clamp every value into range. Called on anything that came from disk or from a page.
    pub fn sanitize(mut self) -> Self {
        let d = Appearance::default();
        let a = &mut self.appearance;
        for (v, def) in [(&mut a.bg, &d.bg), (&mut a.ink, &d.ink), (&mut a.accent, &d.accent)] { if !hex_ok(v) { *v = def.clone() } }
        cap(&mut a.preset, 20);
        a.shine = if a.shine.is_finite() { a.shine.clamp(0.0, 1.0) } else { d.shine };
        a.glow = if a.glow.is_finite() { a.glow.clamp(0.0, 1.0) } else { d.glow };
        a.radius = a.radius.clamp(4, 24);
        one_of(&mut a.font, &["inter", "tight", "serif", "mono", "system"], "inter");
        a.scale = if a.scale.is_finite() { a.scale.clamp(0.85, 1.25) } else { 1.0 };
        a.motion = if a.motion.is_finite() { a.motion.clamp(0.5, 2.0) } else { 1.0 };
        a.side_width = a.side_width.clamp(200, 360);
        a.frame = a.frame.clamp(4, 16);
        one_of(&mut a.tabs, &["side", "top"], "side");
        one_of(&mut a.wallpaper, &["sunrise", "lagoon", "blossom", "meadow", "dusk", "none"], "sunrise");
        one_of(&mut self.search.engine, &["duckduckgo", "ddglite", "startpage", "brave", "google", "bing", "custom"], "duckduckgo");
        web_url(&mut self.search.custom);
        if self.search.engine == "custom" && !self.search.custom.contains("{q}") { self.search.engine = "duckduckgo".into() }
        one_of(&mut self.startup.mode, &["newtab", "restore", "home"], "newtab");
        web_url(&mut self.startup.home);
        let p = &mut self.privacy;
        p.level = p.level.min(2);
        p.cookies = p.cookies.min(2);
        p.allow.retain(|h| host_ok(h));
        p.allow.sort();
        p.allow.dedup();
        p.allow.truncate(500);
        one_of(&mut self.ai.provider, &["claude", "chatgpt", "codex", "custom"], "claude");
        web_url(&mut self.ai.custom);
        if self.ai.provider == "custom" && self.ai.custom.is_empty() { self.ai.provider = "claude".into() }
        self.ai.width = self.ai.width.clamp(320, 640);
        self.agent.port = self.agent.port.max(1024);
        if self.agent.key.len() > 64 || !self.agent.key.chars().all(|c| c.is_ascii_hexdigit()) { self.agent.key.clear() }
        cap(&mut self.notes, 20_000);
        self.todos.truncate(100);
        for t in &mut self.todos { cap(&mut t.text, 200) }
        self.todos.retain(|t| !t.text.trim().is_empty());
        self.favorites.truncate(24);
        for f in &mut self.favorites { cap(&mut f.name, 40); cap(&mut f.url, 400) }
        self.favorites.retain(|f| !f.name.trim().is_empty() && !f.url.trim().is_empty());
        self
    }
}

pub fn load<T: Default + for<'a> Deserialize<'a>>(p: &Path) -> T {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Write via a temp file and rename, so a crash never leaves half a file.
pub fn store<T: Serialize>(p: &PathBuf, v: &T) {
    let tmp = p.with_extension("tmp");
    if let Ok(b) = serde_json::to_vec_pretty(v) {
        if std::fs::write(&tmp, b).is_ok() { let _ = std::fs::rename(&tmp, p); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sanitize_clamps_hostile_input() {
        let mut s = Settings::default();
        s.appearance.bg = "red;}".into();
        s.appearance.shine = f64::NAN;
        s.appearance.radius = 999;
        s.privacy.level = 9;
        s.privacy.allow = vec!["ok.com".into(), "<script>".into()];
        s.search.engine = "custom".into();
        s.search.custom = "javascript:alert(1)".into();
        s.appearance.tabs = "diagonal".into();
        s.todos = vec![Todo { text: "x".repeat(500), done: true }, Todo::default()];
        s.agent.key = "\"; rm".into();
        let s = s.sanitize();
        assert_eq!(s.appearance.bg, "#f2f2f7");
        assert_eq!(s.appearance.shine, 0.15);
        assert_eq!(s.appearance.radius, 24);
        assert_eq!(s.privacy.level, 2);
        assert_eq!(s.privacy.allow, vec!["ok.com".to_string()]);
        assert_eq!(s.search.engine, "duckduckgo");
        assert_eq!(s.appearance.tabs, "side");
        assert_eq!((s.todos.len(), s.todos[0].text.len()), (1, 200));
        assert!(s.agent.key.is_empty());
    }
}
