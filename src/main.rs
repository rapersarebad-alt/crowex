#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Crowex: a calm, private browser. One native window; the toolbar, sidebar and setup screens are
//! a web view ("chrome"), and every tab and the AI panel are native child web views laid over it.
mod agent;
mod blocker;
mod install;
mod settings;
#[cfg(target_os = "linux")]
mod lin;
#[cfg(windows)]
mod win;

use blocker::{allowed, host_of, Blocker};
use serde_json::{json, Value};
use settings::{Fav, Session, Settings};
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Icon, ResizeDirection, Window, WindowBuilder};
#[cfg(windows)]
use wry::WebViewBuilderExtWindows;
use wry::{http, NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(windows)]
pub const INTERNAL: &str = "https://crowex.localhost/";
#[cfg(not(windows))]
pub const INTERNAL: &str = "crowex://localhost/";
const KEYS: &[&str] = &["C:t", "C:w", "CS:t", "C:l", "C:r", ":f5", "C:tab", "CS:tab", "C:1", "C:2", "C:3", "C:4", "C:5", "C:6", "C:7", "C:8", "C:9", "C:f", "C:=", "C:+", "C:-", "C:0", "A:arrowleft", "A:arrowright", "CS:a", "C:b", "C:,", "C:d", "CS:i", ":f12"];
const RAIL: f64 = 72.0;

pub enum Ev {
    Chrome(String),
    Tab(u64, String, String),
    Panel(String),
    Title(u64, String),
    Load(u64, bool, String),
    PanelLoaded,
    NewTab(String),
    Download(String, Option<bool>),
    Blocked(u64),
    PageInfo(String),
    #[allow(dead_code)]
    FilterReady,
    Agent(agent::Call),
    AgentError(String),
}

#[derive(PartialEq, Clone, Copy)]
enum Mode { Browse, Onboard, Install, Uninstall }

/// Tab colors: red = not secure, yellow = reminder due, green = site notification, blue = opened in the background and not seen yet.
struct Tab {
    id: u64, view: WebView, title: String, url: String, loading: bool, blocked: u32, zoom: f64, allowed: bool,
    fresh: bool, notify: Option<Instant>, remind: Option<Instant>, due: bool,
}

/// An agent call waiting for a tab to finish loading.
enum Waiter { Reply(agent::Reply, String), Read(agent::Reply, usize) }

/// A value moving from `from` to `to` on the same curve as the CSS --ease.
struct Anim { from: f64, to: f64, t0: Instant, dur: f64 }
impl Anim {
    fn at(&self, now: Instant) -> (f64, bool) {
        if self.dur <= 0.0 { return (self.to, true) }
        let t = ((now - self.t0).as_secs_f64() * 1000.0 / self.dur).min(1.0);
        (self.from + (self.to - self.from) * bezier(0.2, 0.8, 0.2, 1.0, t), t >= 1.0)
    }
}
/// cubic-bezier(x1,y1,x2,y2) at time x, solved with Newton steps.
fn bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let (cx, bx) = (3.0 * x1, 3.0 * (x2 - x1) - 3.0 * x1);
    let ax = 1.0 - cx - bx;
    let (cy, by) = (3.0 * y1, 3.0 * (y2 - y1) - 3.0 * y1);
    let ay = 1.0 - cy - by;
    let mut t = x;
    for _ in 0..8 {
        let fx = ((ax * t + bx) * t + cx) * t - x;
        let d = (3.0 * ax * t + 2.0 * bx) * t + cx;
        if d.abs() < 1e-6 { break }
        t = (t - fx / d).clamp(0.0, 1.0);
    }
    ((ay * t + by) * t + cy) * t
}

pub struct Paths { pub data: PathBuf, pub settings: PathBuf, pub session: PathBuf, pub web: PathBuf, pub downloads: PathBuf }

struct App {
    window: Window,
    proxy: EventLoopProxy<Ev>,
    ctx: WebContext,
    chrome: WebView,
    #[cfg(target_os = "linux")]
    fixed: gtk::Fixed,
    tabs: Vec<Tab>,
    active: u64,
    next_id: u64,
    closed: Vec<String>,
    panel: Option<WebView>,
    panel_open: bool,
    pending_send: Option<String>,
    side: f64,
    side_anim: Option<Anim>,
    panel_w: f64,
    panel_anim: Option<Anim>,
    s: Settings,
    shared: Arc<Mutex<Settings>>,
    blocker: Arc<Blocker>,
    paths: Paths,
    token: String,
    mode: Mode,
    install: Value,
    focused: bool,
    ready: bool,
    open_args: Vec<String>,
    gate: Arc<Mutex<agent::Gate>>,
    agent_port: Option<u16>,
    agent_seen: Option<Instant>,
    waiters: Vec<(u64, Waiter)>,
}

fn rgba(hex: &str) -> (u8, u8, u8, u8) {
    let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0x0a0a0b);
    ((n >> 16) as u8, (n >> 8) as u8, n as u8, 255)
}

fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let a = h.finish();
    let mut h2 = std::collections::hash_map::RandomState::new().build_hasher();
    h2.write_u64(a ^ std::process::id() as u64);
    format!("{a:016x}{:016x}", h2.finish())
}

fn is_local(h: &str) -> bool { h == "localhost" || h.ends_with(".localhost") || h.starts_with("127.") || h.starts_with("192.168.") || h.starts_with("10.") || h == "[::1]" }

fn is_internal(u: &str) -> bool { u.starts_with(INTERNAL) || u.starts_with("crowex://") }

fn internal_name(u: &str) -> &str {
    let rest = u.strip_prefix(INTERNAL).or_else(|| u.strip_prefix("crowex://localhost/")).unwrap_or("");
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    rest.strip_suffix(".html").unwrap_or(rest)
}

/// Turn what the user typed into an address: a URL, a crowex:// page or a search.
fn resolve(q: &str, s: &Settings) -> String {
    let q = q.trim();
    let lower = q.to_ascii_lowercase();
    if let Some(name) = lower.strip_prefix("crowex://") {
        let name = name.trim_end_matches('/');
        return format!("{INTERNAL}{}.html", if name == "settings" { "settings" } else { "newtab" });
    }
    if lower.starts_with("http://") || lower.starts_with("https://") || lower == "about:blank" {
        return if url::Url::parse(q).is_ok() { q.to_string() } else { search_url(q, s) };
    }
    let first = q.split('/').next().unwrap_or("");
    let looks_host = !q.contains(' ') && (first.contains('.') && first.rsplit('.').next().map_or(false, |t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == ':'))
        || first.starts_with("localhost") || first.parse::<std::net::IpAddr>().is_ok() || first.split(':').next().map_or(false, |h| h.parse::<std::net::IpAddr>().is_ok()));
    if looks_host {
        let local = first.starts_with("localhost") || first.starts_with("127.") || first.starts_with("192.168.") || first.starts_with("10.");
        let scheme = if s.privacy.https_first && !local { "https" } else { "http" };
        let u = format!("{scheme}://{q}");
        if url::Url::parse(&u).is_ok() { return u }
    }
    search_url(q, s)
}

fn search_url(q: &str, s: &Settings) -> String {
    let e: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    let dark = { let (r, g, b, _) = rgba(&s.appearance.bg); (r as u32 + g as u32 + b as u32) < 384 };
    match s.search.engine.as_str() {
        "ddglite" => format!("https://lite.duckduckgo.com/lite/?q={e}"),
        "startpage" => format!("https://www.startpage.com/do/search?q={e}"),
        "brave" => format!("https://search.brave.com/search?q={e}"),
        "google" => format!("https://www.google.com/search?q={e}"),
        "bing" => format!("https://www.bing.com/search?q={e}"),
        "custom" => s.search.custom.replace("{q}", &e),
        // kae: DuckDuckGo theme, k1=-1: no ads on the results page
        _ => format!("https://duckduckgo.com/?q={e}&kae={}&k1=-1", if dark { "d" } else { "-1" }),
    }
}

fn provider_url(s: &Settings) -> String {
    match s.ai.provider.as_str() {
        "chatgpt" => "https://chatgpt.com/".into(),
        "codex" => "https://chatgpt.com/codex".into(),
        "custom" => s.ai.custom.clone(),
        _ => "https://claude.ai/new".into(),
    }
}

fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    Some(match path {
        "chrome.html" => (include_bytes!("../ui/chrome.html"), "text/html"),
        "newtab.html" => (include_bytes!("../ui/newtab.html"), "text/html"),
        "settings.html" => (include_bytes!("../ui/settings.html"), "text/html"),
        "shield.webp" => (include_bytes!("../ui/shield.webp"), "image/webp"),
        "theme.css" => (include_bytes!("../ui/theme.css"), "text/css"),
        "theme.js" => (include_bytes!("../ui/theme.js"), "text/javascript"),
        "fonts/inter-latin-400-normal.woff2" => (include_bytes!("../ui/fonts/inter-latin-400-normal.woff2"), "font/woff2"),
        "fonts/inter-latin-500-normal.woff2" => (include_bytes!("../ui/fonts/inter-latin-500-normal.woff2"), "font/woff2"),
        "fonts/inter-latin-600-normal.woff2" => (include_bytes!("../ui/fonts/inter-latin-600-normal.woff2"), "font/woff2"),
        "fonts/inter-tight-latin-500-normal.woff2" => (include_bytes!("../ui/fonts/inter-tight-latin-500-normal.woff2"), "font/woff2"),
        "fonts/inter-tight-latin-600-normal.woff2" => (include_bytes!("../ui/fonts/inter-tight-latin-600-normal.woff2"), "font/woff2"),
        "fonts/ibm-plex-mono-latin-500-normal.woff2" => (include_bytes!("../ui/fonts/ibm-plex-mono-latin-500-normal.woff2"), "font/woff2"),
        "fonts/cormorant-garamond-latin-500-normal.woff2" => (include_bytes!("../ui/fonts/cormorant-garamond-latin-500-normal.woff2"), "font/woff2"),
        _ => return None,
    })
}

/// Serves crowex://localhost/... : the bundled UI plus live settings and app info.
fn protocol(shared: Arc<Mutex<Settings>>, info: Arc<String>) -> impl Fn(wry::WebViewId, http::Request<Vec<u8>>) -> http::Response<Cow<'static, [u8]>> + Send + Sync + 'static {
    move |_, req| {
        let path = req.uri().path().trim_start_matches('/');
        let (body, mime): (Cow<'static, [u8]>, &str) = match path {
            "settings.json" => (serde_json::to_vec(&*shared.lock().unwrap()).unwrap_or_default().into(), "application/json"),
            "info.json" => (info.as_bytes().to_vec().into(), "application/json"),
            p => match asset(p) {
                Some((b, m)) => (b.into(), m),
                None => return http::Response::builder().status(404).body(Cow::Borrowed(&b""[..])).unwrap(),
            },
        };
        http::Response::builder()
            .header("Content-Type", mime)
            .header("Cache-Control", "no-store")
            .header("Content-Security-Policy", "default-src 'self' crowex: https://crowex.localhost; img-src 'self' https://icons.duckduckgo.com data:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; font-src 'self' crowex: https://crowex.localhost")
            .body(body)
            .unwrap()
    }
}

impl App {
    fn logical(&self) -> (f64, f64) {
        let sz = self.window.inner_size().to_logical::<f64>(self.window.scale_factor());
        (sz.width, sz.height)
    }
    fn bar_h(&self) -> f64 { if self.s.appearance.compact { 44.0 } else { 52.0 } }
    fn top_tabs(&self) -> bool { self.s.appearance.tabs == "top" }
    /// Height of the classic tab strip above the toolbar (0 with the sidebar).
    fn strip_h(&self) -> f64 { if self.top_tabs() { 40.0 } else { 0.0 } }
    fn side_target(&self) -> f64 { if self.top_tabs() { 0.0 } else if self.s.appearance.side_open { self.s.appearance.side_width as f64 } else { RAIL } }
    fn panel_target(&self) -> f64 { if self.panel_open { self.s.ai.width as f64 } else { 0.0 } }
    fn dur(&self) -> f64 { if self.s.appearance.reduce_motion { 0.0 } else { 300.0 * self.s.appearance.motion } }
    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { position: LogicalPosition::new(x.round(), y.round()).into(), size: LogicalSize::new(w.max(1.0).round(), h.max(1.0).round()).into() }
    }

    /// Place every native view. Runs on resize and on every animation frame.
    fn layout(&self) {
        let (w, h) = self.logical();
        let _ = self.chrome.set_bounds(Self::rect(0.0, 0.0, w, h));
        let m = self.s.appearance.frame as f64;
        let bar = self.strip_h() + self.bar_h();
        let pgap = if self.panel_w > 0.5 { m } else { 0.0 };
        let left = self.side.max(m);
        let content = Self::rect(left, bar, w - left - m - self.panel_w - pgap, h - bar - m);
        let browsing = self.mode == Mode::Browse;
        for t in &self.tabs {
            let on = browsing && t.id == self.active;
            if on { let _ = t.view.set_bounds(content); }
            let _ = t.view.set_visible(on);
            #[cfg(windows)]
            if on { win::round(&t.view, self.window.scale_factor(), self.s.appearance.radius as f64) }
            #[cfg(target_os = "linux")]
            if on { lin::round(&t.view, w - left - m - self.panel_w - pgap, h - bar - m, self.s.appearance.radius as f64) }
        }
        if let Some(p) = &self.panel {
            let vis = browsing && self.panel_w > 1.0;
            if vis { let _ = p.set_bounds(Self::rect(w - m - self.panel_w, bar, self.panel_w, h - bar - m)); }
            let _ = p.set_visible(vis);
            #[cfg(windows)]
            if vis { win::round(p, self.window.scale_factor(), self.s.appearance.radius as f64) }
            #[cfg(target_os = "linux")]
            if vis { lin::round(p, self.panel_w, h - bar - m, self.s.appearance.radius as f64) }
        }
    }

    fn animate(&mut self) {
        let now = Instant::now();
        let st = self.side_target();
        if (self.side - st).abs() > 0.5 && self.side_anim.as_ref().map_or(true, |a| a.to != st) {
            self.side_anim = Some(Anim { from: self.side, to: st, t0: now, dur: self.dur() });
        }
        let pt = self.panel_target();
        if (self.panel_w - pt).abs() > 0.5 && self.panel_anim.as_ref().map_or(true, |a| a.to != pt) {
            self.panel_anim = Some(Anim { from: self.panel_w, to: pt, t0: now, dur: self.dur() });
        }
        self.step();
    }
    /// Advance animations; returns true while any is still running.
    fn step(&mut self) -> bool {
        let now = Instant::now();
        let mut running = false;
        if let Some(a) = &self.side_anim { let (v, done) = a.at(now); self.side = v; if done { self.side_anim = None } else { running = true } }
        if let Some(a) = &self.panel_anim { let (v, done) = a.at(now); self.panel_w = v; if done { self.panel_anim = None } else { running = true } }
        self.layout();
        running
    }

    fn tab_json(&self, t: &Tab) -> Value {
        let internal = is_internal(&t.url);
        let name = internal_name(&t.url);
        let blank = t.url.is_empty() || (internal && name == "newtab");
        let host = if internal { String::new() } else { host_of(&t.url) };
        let disp = if internal { format!("crowex://{name}") } else { t.url.clone() };
        let flag = if !internal && t.url.starts_with("http://") && !is_local(&host) { "red" }
            else if t.due { "yellow" } else if t.notify.is_some() { "green" } else if t.fresh { "blue" } else { "" };
        let now = Instant::now();
        json!({"id": t.id, "flag": flag, "remind_in": t.remind.map(|r| r.saturating_duration_since(now).as_secs()),
            "title": if blank { "New tab".to_string() } else if internal { "Settings".to_string() } else { t.title.clone() },
            "url_display": if blank { String::new() } else { disp }, "host": host,
            "host_display": if internal { format!("crowex://{name}") } else { host.trim_start_matches("www.").to_string() },
            "secure": t.url.starts_with("https://"), "internal": internal, "blank": blank, "loading": t.loading,
            "blocked": t.blocked, "allowed": t.allowed})
    }

    fn push_state(&self) {
        let st = json!({
            "tabs": self.tabs.iter().map(|t| self.tab_json(t)).collect::<Vec<_>>(),
            "active": self.active, "side_open": self.s.appearance.side_open, "panel_open": self.panel_open,
            "provider": self.s.ai.provider, "max": self.window.is_maximized(), "focused": self.focused,
            "mode": match self.mode { Mode::Browse => "browse", Mode::Onboard => "onboard", Mode::Install => "install", Mode::Uninstall => "uninstall" },
            "install": self.install, "version": VERSION,
            "agent": self.agent_seen.is_some(), "tabs_mode": self.s.appearance.tabs,
            "layout": {"side": self.side_target(), "strip": self.strip_h(), "bar": self.bar_h(), "m": self.s.appearance.frame, "panel": self.panel_target(), "dur": self.dur()},
        });
        let _ = self.chrome.evaluate_script(&format!("cx.state({st})"));
    }

    fn push_settings(&self) {
        let js = serde_json::to_string(&self.s).unwrap_or_default();
        let _ = self.chrome.evaluate_script(&format!("cx.settings({js})"));
        for t in self.tabs.iter().filter(|t| is_internal(&t.url)) {
            let _ = t.view.evaluate_script(&format!("window.cxSettings&&cxSettings({js})"));
        }
    }

    fn toast(&self, text: &str) {
        let _ = self.chrome.evaluate_script(&format!("cx.toast({})", json!(text)));
    }
    /// A longer message in one of the signal colors.
    fn toast_as(&self, text: &str, flag: &str) {
        let _ = self.chrome.evaluate_script(&format!("cx.toast({},5000,{})", json!(text), json!(flag)));
    }

    fn builder<'a>(ctx: &'a mut WebContext, bg: &str, devtools: bool) -> WebViewBuilder<'a> {
        WebViewBuilder::new_with_web_context(ctx).with_background_color(rgba(bg)).with_devtools(devtools).with_clipboard(true)
    }

}

#[cfg(target_os = "linux")]
type Host = gtk::Fixed;
#[cfg(not(target_os = "linux"))]
type Host = Window;
/// Add a native view to the window (GTK needs a container, the others take the window).
fn build_on(host: &Host, b: WebViewBuilder) -> WebView {
    #[cfg(target_os = "linux")]
    { use wry::WebViewBuilderExtUnix; return b.build_gtk(host).expect("web view"); }
    #[cfg(not(target_os = "linux"))]
    b.build_as_child(host).expect("web view")
}

impl App {

    fn new_tab(&mut self, url: &str, focus: bool) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let host = host_of(url);
        let allowed_here = allowed(&host, &self.s.privacy.allow);
        let script = self.blocker.page_script(&self.s, &self.token, KEYS);
        let target = if url.is_empty() { format!("{INTERNAL}newtab.html") } else { url.to_string() };
        let (p1, p2, p3, p4, p5, p6) = (self.proxy.clone(), self.proxy.clone(), self.proxy.clone(), self.proxy.clone(), self.proxy.clone(), self.proxy.clone());
        let dl = self.paths.downloads.clone();
        let bg = self.s.appearance.bg.clone();
        let devtools = self.s.devtools;
        #[cfg(windows)]
        let proto = protocol(self.shared.clone(), Arc::new(self.info()));
        #[allow(unused_mut)]
        let mut b = Self::builder(&mut self.ctx, &bg, devtools)
            .with_url(&target)
            .with_visible(false)
            .with_initialization_script(script)
            .with_ipc_handler(move |r: http::Request<String>| { let _ = p1.send_event(Ev::Tab(id, r.body().clone(), r.uri().to_string())); })
            .with_document_title_changed_handler(move |t| { let _ = p2.send_event(Ev::Title(id, t)); })
            .with_on_page_load_handler(move |e, u| { let _ = p3.send_event(Ev::Load(id, matches!(e, PageLoadEvent::Started), u)); })
            .with_new_window_req_handler(move |u, _| { let _ = p4.send_event(Ev::NewTab(u)); NewWindowResponse::Deny })
            .with_download_started_handler(move |u, path| {
                let name = install::download_name(&u, path);
                *path = install::unique(&dl, &name);
                let _ = p5.send_event(Ev::Download(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name), None));
                true
            })
            .with_download_completed_handler(move |_, path, ok| {
                let _ = p6.send_event(Ev::Download(path.and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default(), Some(ok)));
            });
        #[cfg(windows)]
        { b = b.with_custom_protocol("crowex".into(), proto).with_https_scheme(true); }
        #[cfg(target_os = "linux")]
        let view = build_on(&self.fixed, b);
        #[cfg(not(target_os = "linux"))]
        let view = build_on(&self.window, b);
        #[cfg(windows)]
        win::attach_blocker(&view, id, self.proxy.clone(), self.shared.clone(), self.blocker.clone());
        #[cfg(target_os = "linux")]
        lin::apply_filter(&view, self.s.privacy.level > 0 && !allowed_here);
        self.tabs.push(Tab { id, view, title: String::new(), url: target, loading: true, blocked: 0, zoom: 1.0, allowed: allowed_here, fresh: !focus, notify: None, remind: None, due: false });
        if focus { self.activate(id) } else { self.push_state() }
        self.save_session();
        id
    }

    fn idx(&self, id: u64) -> Option<usize> { self.tabs.iter().position(|t| t.id == id) }
    fn cur(&self) -> Option<&Tab> { self.tabs.iter().find(|t| t.id == self.active) }

    fn activate(&mut self, id: u64) {
        let Some(i) = self.idx(id) else { return };
        // looking at a tab answers its blue, green and yellow
        let t = &mut self.tabs[i];
        t.fresh = false; t.notify = None; t.due = false;
        self.active = id;
        self.layout();
        self.push_state();
        let _ = self.chrome.evaluate_script("cx.find(false)");
        if let Some(t) = self.cur() {
            if t.url.ends_with("newtab.html") { let _ = self.chrome.evaluate_script("cx.focusAddr()"); } else { let _ = t.view.focus(); }
        }
    }

    fn close_tab(&mut self, id: u64) {
        let Some(i) = self.idx(id) else { return };
        let t = self.tabs.remove(i);
        if !is_internal(&t.url) { self.closed.push(t.url.clone()); if self.closed.len() > 25 { self.closed.remove(0); } }
        drop(t);
        if self.tabs.is_empty() { self.new_tab("", true); return }
        if self.active == id { let j = i.min(self.tabs.len() - 1); let nid = self.tabs[j].id; self.activate(nid) } else { self.push_state() }
        self.save_session();
    }

    fn navigate(&mut self, q: &str) {
        let url = resolve(q, &self.s);
        if let Some(t) = self.tabs.iter().find(|t| t.id == self.active) {
            // a tab's page script and filter are fixed when it is built, so crossing into or out of an exception rebuilds it
            let was = t.allowed;
            let now = allowed(&host_of(&url), &self.s.privacy.allow);
            if was == now { let _ = t.view.load_url(&url); let _ = t.view.focus(); return }
            let id = t.id;
            let i = self.idx(id).unwrap();
            self.tabs.remove(i);
            let nid = self.new_tab(&url, true);
            let j = self.idx(nid).unwrap();
            let t = self.tabs.remove(j);
            self.tabs.insert(i, t);
            self.push_state();
        } else {
            self.new_tab(&url, true);
        }
    }

    /// Rebuild a tab in place, keeping its spot and address. Used when protection settings for it change.
    fn rebuild(&mut self, id: u64) {
        let Some(i) = self.idx(id) else { return };
        let url = self.tabs[i].url.clone();
        let was_active = self.active == id;
        self.tabs.remove(i);
        let nid = self.new_tab(&url, was_active);
        let j = self.idx(nid).unwrap();
        let t = self.tabs.remove(j);
        self.tabs.insert(i, t);
        self.push_state();
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn info(&self) -> String {
        json!({"version": VERSION, "platform": std::env::consts::OS, "engine": wry::webview_version().unwrap_or_default(),
            "domains": self.blocker.domain_count(), "cosmetic": self.blocker.selector_count(),
            "data_dir": self.paths.data.display().to_string(), "installed": install::running_installed()}).to_string()
    }

    fn save_session(&self) {
        if self.mode != Mode::Browse { return }
        let sz = self.window.inner_size().to_logical::<f64>(self.window.scale_factor());
        let max = self.window.is_maximized();
        let old: Session = settings::load(&self.paths.session);
        let (w, h) = if max { (old.w, old.h) } else { (sz.width, sz.height) };
        let tabs: Vec<String> = self.tabs.iter().filter(|t| !is_internal(&t.url) && !t.url.is_empty()).map(|t| t.url.clone()).collect();
        let active = self.tabs.iter().filter(|t| !is_internal(&t.url) && !t.url.is_empty()).position(|t| t.id == self.active).unwrap_or(0);
        settings::store(&self.paths.session, &Session { w, h, max, tabs, active });
    }

    fn set_settings(&mut self, new: Settings) {
        let new = new.sanitize();
        let old = std::mem::replace(&mut self.s, new);
        *self.shared.lock().unwrap() = self.s.clone();
        settings::store(&self.paths.settings, &self.s);
        if old.appearance.bg != self.s.appearance.bg {
            for t in &self.tabs { let _ = t.view.set_background_color(rgba(&self.s.appearance.bg)); }
        }
        #[cfg(target_os = "linux")]
        if old.privacy.level != self.s.privacy.level && self.s.privacy.level > 0 {
            lin::prepare(&self.paths.data, &self.blocker, self.s.privacy.level, self.proxy.clone());
        }
        if old.ai.provider != self.s.ai.provider || old.ai.custom != self.s.ai.custom {
            if let Some(p) = &self.panel { let _ = p.load_url(&provider_url(&self.s)); }
        }
        self.sync_agent();
        self.push_settings();
        self.animate();
        self.push_state();
    }

    /// Keep the agent server in step with Settings: make a key when it is first turned on, start it once.
    fn sync_agent(&mut self) {
        if self.s.agent.enabled && self.s.agent.key.len() < 32 {
            self.s.agent.key = token();
            *self.shared.lock().unwrap() = self.s.clone();
            settings::store(&self.paths.settings, &self.s);
        }
        { let mut g = self.gate.lock().unwrap(); g.enabled = self.s.agent.enabled; g.key = self.s.agent.key.clone(); }
        if self.s.agent.enabled && self.agent_port.is_none() {
            self.agent_port = Some(self.s.agent.port);
            agent::serve(self.s.agent.port, self.gate.clone(), self.proxy.clone());
        }
        if !self.s.agent.enabled && self.agent_seen.take().is_some() { self.push_state() }
    }

    fn open_panel(&mut self, open: bool) {
        if open && self.panel.is_none() {
            let p1 = self.proxy.clone();
            let p2 = self.proxy.clone();
            let mut quiet = self.s.clone();
            quiet.privacy.level = 0;
            quiet.privacy.cookies = 0;
            let script = self.blocker.page_script(&quiet, &self.token, KEYS);
            let url = provider_url(&self.s);
            let bg = self.s.appearance.bg.clone();
            let devtools = self.s.devtools;
            let b = Self::builder(&mut self.ctx, &bg, devtools)
                .with_url(url)
                .with_visible(false)
                .with_initialization_script(script)
                .with_ipc_handler(move |r: http::Request<String>| { let _ = p1.send_event(Ev::Panel(r.body().clone())); })
                .with_on_page_load_handler(move |e, _| { if matches!(e, PageLoadEvent::Finished) { let _ = p2.send_event(Ev::PanelLoaded); } });
            #[cfg(target_os = "linux")]
            let v = build_on(&self.fixed, b);
            #[cfg(not(target_os = "linux"))]
            let v = build_on(&self.window, b);
            self.panel = Some(v);
        }
        self.panel_open = open;
        self.animate();
        self.push_state();
        if let Some(p) = &self.panel { if open { let _ = p.focus(); } else if let Some(t) = self.cur() { let _ = t.view.focus(); } }
    }

    fn send_to_panel(&mut self, text: String) {
        if !self.panel_open || self.panel.is_none() { self.pending_send = Some(text); self.open_panel(true); return }
        let js = format!(r#"(()=>{{const t={};const el=document.querySelector('div.ProseMirror[contenteditable="true"],#prompt-textarea,textarea,[contenteditable="true"]');if(!el)return;el.focus();if(el.tagName==='TEXTAREA'){{el.value=(el.value?el.value+'\n\n':'')+t;el.dispatchEvent(new Event('input',{{bubbles:true}}))}}else document.execCommand('insertText',false,t)}})()"#, json!(text));
        if let Some(p) = &self.panel { let _ = p.evaluate_script(&js); let _ = p.focus(); }
        let name = match self.s.ai.provider.as_str() { "chatgpt" => "ChatGPT", "codex" => "Codex", "custom" => "the panel", _ => "Claude" };
        self.toast(&format!("Added to {name}. Press send in the chat when you’re ready."));
    }

    fn find(&self, q: &str, back: bool, fresh: bool) {
        if let Some(t) = self.cur() {
            let js = format!("(()=>{{{}window.find({},false,{},true)}})()", if fresh { "getSelection().removeAllRanges();" } else { "" }, json!(q), back);
            let _ = t.view.evaluate_script(&js);
        }
    }

    fn key(&mut self, k: &str) {
        let ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        let pos = ids.iter().position(|&i| i == self.active).unwrap_or(0);
        match k {
            "C:t" => { self.new_tab("", true); }
            "C:w" => self.close_tab(self.active),
            "CS:t" => if let Some(u) = self.closed.pop() { self.new_tab(&u, true); },
            "C:l" => { let _ = self.chrome.focus(); let _ = self.chrome.evaluate_script("cx.focusAddr()"); }
            "C:r" | ":f5" => if let Some(t) = self.cur() { let _ = t.view.evaluate_script("location.reload()"); },
            "C:tab" => self.activate(ids[(pos + 1) % ids.len()]),
            "CS:tab" => self.activate(ids[(pos + ids.len() - 1) % ids.len()]),
            "C:f" => { let _ = self.chrome.focus(); let _ = self.chrome.evaluate_script("cx.find(true)"); }
            "C:=" | "C:+" | "C:-" | "C:0" => {
                if let Some(i) = self.idx(self.active) {
                    let z = &mut self.tabs[i].zoom;
                    *z = match k { "C:-" => (*z - 0.1).max(0.3), "C:0" => 1.0, _ => (*z + 0.1).min(3.0) };
                    let z = *z;
                    let _ = self.tabs[i].view.zoom(z);
                    self.toast(&format!("Zoom {}%", (z * 100.0).round()));
                }
            }
            "A:arrowleft" => if let Some(t) = self.cur() { let _ = t.view.evaluate_script("history.back()"); },
            "A:arrowright" => if let Some(t) = self.cur() { let _ = t.view.evaluate_script("history.forward()"); },
            "CS:a" => self.open_panel(!self.panel_open),
            "C:b" => { let mut s = self.s.clone(); s.appearance.side_open = !s.appearance.side_open; self.set_settings(s); }
            "C:," => self.open_settings(),
            "C:d" => if let Some(t) = self.cur() {
                if !is_internal(&t.url) && !t.url.is_empty() {
                    let fav = Fav { name: if t.title.is_empty() { host_of(&t.url) } else { t.title.chars().take(40).collect() }, url: t.url.clone() };
                    if self.s.favorites.iter().any(|f| f.url == fav.url) { self.toast("Already in your favorites") }
                    else if self.s.favorites.len() >= 24 { self.toast("Favorites are full. Remove one on the new tab page.") }
                    else { let mut s = self.s.clone(); s.favorites.push(fav); self.set_settings(s); self.toast("Added to favorites on the new tab page"); }
                }
            },
            "CS:i" | ":f12" => if self.s.devtools { if let Some(t) = self.cur() { t.view.open_devtools(); } } else { self.toast("Turn on developer tools in Settings, Keyboard"); },
            _ => if let Some(n) = k.strip_prefix("C:").and_then(|d| d.parse::<usize>().ok()) {
                if (1..=9).contains(&n) { let j = if n == 9 { ids.len() - 1 } else { (n - 1).min(ids.len() - 1) }; self.activate(ids[j]); }
            },
        }
    }

    fn open_settings(&mut self) {
        if let Some(t) = self.tabs.iter().find(|t| internal_name(&t.url) == "settings") { let id = t.id; self.activate(id); return }
        self.new_tab(&format!("{INTERNAL}settings.html"), true);
    }

    fn start_browsing(&mut self) {
        self.mode = Mode::Browse;
        let sess: Session = settings::load(&self.paths.session);
        if sess.w >= 640.0 && sess.h >= 420.0 { self.window.set_inner_size(LogicalSize::new(sess.w, sess.h)); } else { self.window.set_inner_size(LogicalSize::new(1320.0, 860.0)); }
        if sess.max { self.window.set_maximized(true); }
        let mut urls: Vec<String> = match self.s.startup.mode.as_str() {
            "restore" => sess.tabs.clone(),
            "home" if !self.s.startup.home.is_empty() => vec![self.s.startup.home.clone()],
            _ => vec![],
        };
        let args = std::mem::take(&mut self.open_args);
        urls.extend(args.iter().map(|a| resolve(a, &self.s)));
        if urls.is_empty() { urls.push(String::new()) }
        let focus_last = !args.is_empty();
        let n = urls.len();
        for u in &urls { let id = self.new_tab(u, false); if let Some(i) = self.idx(id) { self.tabs[i].fresh = false } }
        let pick = if focus_last { n - 1 } else if self.s.startup.mode == "restore" { sess.active.min(n - 1) } else { 0 };
        let id = self.tabs[pick].id;
        self.activate(id);
        #[cfg(target_os = "linux")]
        if self.s.privacy.level > 0 { lin::prepare(&self.paths.data, &self.blocker, self.s.privacy.level, self.proxy.clone()); }
    }

    fn chrome_cmd(&mut self, body: &str, target: &EventLoopWindowTarget<Ev>, flow: &mut ControlFlow) {
        let Ok(v) = serde_json::from_str::<Value>(body) else { return };
        let c = v["c"].as_str().unwrap_or("");
        match c {
            "ready" => {
                self.ready = true;
                let _ = self.chrome.evaluate_script(&format!("cx.keys=new Set({})", json!(KEYS)));
                self.push_settings();
                self.push_state();
                if self.mode == Mode::Browse && self.tabs.is_empty() { self.start_browsing(); }
            }
            "drag" => { let _ = self.window.drag_window(); }
            "resize" => {
                let d = match v["d"].as_str().unwrap_or("") {
                    "North" => ResizeDirection::North, "South" => ResizeDirection::South, "East" => ResizeDirection::East, "West" => ResizeDirection::West,
                    "NorthEast" => ResizeDirection::NorthEast, "NorthWest" => ResizeDirection::NorthWest, "SouthEast" => ResizeDirection::SouthEast, _ => ResizeDirection::SouthWest,
                };
                let _ = self.window.drag_resize_window(d);
            }
            "max" => { self.window.set_maximized(!self.window.is_maximized()); self.push_state(); }
            "min" => self.window.set_minimized(true),
            "close" => { self.save_session(); *flow = ControlFlow::Exit; let _ = target; }
            "nav" => if let Some(q) = v["q"].as_str() { self.navigate(q) },
            "back" => if let Some(t) = self.cur() { let _ = t.view.evaluate_script("history.back()"); },
            "fwd" => if let Some(t) = self.cur() { let _ = t.view.evaluate_script("history.forward()"); },
            "reload" => if let Some(t) = self.cur() { let _ = t.view.evaluate_script("location.reload()"); },
            "stop" => if let Some(t) = self.cur() { let _ = t.view.evaluate_script("window.stop()"); },
            "tab" => if let Some(id) = v["id"].as_u64() { self.activate(id) },
            "closeTab" => if let Some(id) = v["id"].as_u64() { self.close_tab(id) },
            "newTab" => { self.new_tab("", true); }
            "side" => self.key("C:b"),
            "panel" => self.open_panel(!self.panel_open),
            "provider" => if let Some(p) = v["p"].as_str() { let mut s = self.s.clone(); s.ai.provider = p.into(); self.set_settings(s); },
            "sendPage" => if let Some(t) = self.cur() {
                if is_internal(&t.url) { self.toast("Open a web page first"); return }
                let px = self.proxy.clone();
                let _ = t.view.evaluate_script_with_callback("JSON.stringify({t:document.title,u:location.href,s:String(getSelection()).slice(0,6000)})", move |r| { let _ = px.send_event(Ev::PageInfo(r)); });
            },
            "shield" => if let Some(t) = self.cur() {
                let host = host_of(&t.url);
                if host.is_empty() || is_internal(&t.url) { return }
                let id = t.id;
                let mut s = self.s.clone();
                let base = s.privacy.allow.iter().find(|a| host == **a || host.ends_with(&format!(".{a}"))).cloned();
                let msg = if let Some(a) = base { s.privacy.allow.retain(|x| *x != a); format!("Protection is back on for {a}") }
                    else { let h = host.trim_start_matches("www.").to_string(); s.privacy.allow.push(h.clone()); format!("Protection is off for {h}") };
                self.set_settings(s);
                self.rebuild(id);
                self.toast(&msg);
            },
            "find" => self.find(v["q"].as_str().unwrap_or(""), v["back"].as_bool().unwrap_or(false), v["fresh"].as_bool().unwrap_or(false)),
            "findNext" | "findPrev" => { let _ = self.chrome.evaluate_script(&format!("send({{c:'find',q:document.querySelector('#fq').value,back:{}}})", c == "findPrev")); }
            "findClose" => { let _ = self.chrome.evaluate_script("cx.find(false)"); if let Some(t) = self.cur() { let _ = t.view.evaluate_script("getSelection().removeAllRanges()"); let _ = t.view.focus(); } }
            "focusPage" => if let Some(t) = self.cur() { let _ = t.view.focus(); },
            "settingsPage" => self.open_settings(),
            "remind" => if let (Some(secs), Some(i)) = (v["secs"].as_u64(), self.idx(self.active)) {
                let secs = secs.clamp(60, 7 * 86400);
                self.tabs[i].remind = Some(Instant::now() + Duration::from_secs(secs));
                self.tabs[i].due = false;
                self.push_state();
                self.toast(&format!("Reminder set for this tab in {}", if secs < 3600 { format!("{} min", secs / 60) } else { format!("{:.1} h", secs as f64 / 3600.0).replace(".0 h", " h") }));
            },
            "remindClear" => if let Some(i) = self.idx(self.active) { self.tabs[i].remind = None; self.tabs[i].due = false; self.push_state(); },
            "agentStop" => { let mut s = self.s.clone(); s.agent.enabled = false; self.set_settings(s); self.toast("Claude control is off. Turn it back on in Settings, AI."); }
            "key" => if let Some(k) = v["k"].as_str() { if KEYS.contains(&k) { self.key(k) } },
            "onboard" => if self.mode == Mode::Onboard {
                if let Ok(mut s) = serde_json::from_value::<Settings>(v["settings"].clone()) { s.onboarded = true; self.set_settings(s); }
                self.start_browsing();
            },
            "install" if self.mode == Mode::Install => {
                self.install["busy"] = json!(true);
                self.push_state();
                match install::install(v["desktop"].as_bool().unwrap_or(true), v["menu"].as_bool().unwrap_or(true)) {
                    Ok(exe) => { let _ = std::process::Command::new(exe).spawn(); *flow = ControlFlow::Exit; }
                    Err(e) => { self.install["busy"] = json!(false); self.push_state(); self.toast(&format!("Install failed: {e}")); }
                }
            }
            "portable" if self.mode == Mode::Install => {
                install::mark_portable(&self.paths.data);
                self.mode = if self.s.onboarded { Mode::Browse } else { Mode::Onboard };
                self.push_state();
                if self.mode == Mode::Browse { self.start_browsing(); }
            }
            "uninstall" if self.mode == Mode::Uninstall => {
                self.install["busy"] = json!(true);
                self.push_state();
                install::uninstall(v["wipe"].as_bool().unwrap_or(false), &self.paths.data);
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    }

    fn page_cmd(&mut self, id: u64, body: &str, uri: &str) {
        let Ok(v) = serde_json::from_str::<Value>(body) else { return };
        let c = v["c"].as_str().unwrap_or("");
        if matches!(c, "key" | "bg" | "notify") {
            if v["t"].as_str() != Some(self.token.as_str()) { return }
            match c {
                "key" => if let Some(k) = v["k"].as_str() { if KEYS.contains(&k) { self.key(k) } },
                "bg" => if let Some(u) = v["u"].as_str() { if u.starts_with("http://") || u.starts_with("https://") { self.new_tab(u, false); } },
                _ => if self.s.privacy.notifications { if let Some(i) = self.idx(id) {
                    self.tabs[i].notify = Some(Instant::now());
                    let host = host_of(&self.tabs[i].url).trim_start_matches("www.").to_string();
                    let title: String = v["title"].as_str().unwrap_or("").chars().take(120).collect();
                    let body: String = v["body"].as_str().unwrap_or("").chars().take(160).collect();
                    self.toast_as(&format!("{host}: {title}{}", if body.is_empty() { String::new() } else { format!(" — {body}") }), "green");
                    if !self.focused { self.window.request_user_attention(Some(tao::window::UserAttentionType::Informational)); }
                    self.push_state();
                } },
            }
            return;
        }
        // everything else is only for our own crowex:// pages
        if !is_internal(uri) { return }
        match c {
            "nav" => if let Some(q) = v["q"].as_str() { self.active = id; self.navigate(q) },
            "panel" => self.open_panel(true),
            "ask" => if let Some(t) = v["text"].as_str() { let t: String = t.trim().chars().take(4000).collect(); if !t.is_empty() { self.send_to_panel(t) } },
            "favorites" => if let Ok(list) = serde_json::from_value::<Vec<Fav>>(v["list"].clone()) { let mut s = self.s.clone(); s.favorites = list; self.set_settings(s); },
            "notes" => if let Some(t) = v["text"].as_str() { let mut s = self.s.clone(); s.notes = t.into(); self.set_settings(s); },
            "todos" => if let Ok(list) = serde_json::from_value::<Vec<settings::Todo>>(v["list"].clone()) { let mut s = self.s.clone(); s.todos = list; self.set_settings(s); },
            "saveSettings" => if let Ok(mut s) = serde_json::from_value::<Settings>(v["settings"].clone()) {
                s.onboarded = true;
                let devtools_changed = s.devtools != self.s.devtools;
                self.set_settings(s);
                if devtools_changed { self.toast("Developer tools apply to tabs you open next"); }
            },
            "resetSettings" => { let mut s = Settings::default(); s.onboarded = true; self.set_settings(s); self.toast("Settings reset to defaults"); }
            "clearData" => if let Some(t) = self.cur() {
                #[cfg(windows)]
                win::clear_data(&t.view);
                #[cfg(target_os = "linux")]
                lin::clear_data(&t.view);
                self.closed.clear();
                self.toast("Browsing data cleared");
            },
            _ => {}
        }
    }

    /// A tab finished loading: answer agent calls that were waiting for it.
    fn wake(&mut self, id: u64) {
        let (now, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiters).into_iter().partition(|(t, _)| *t == id);
        self.waiters = keep;
        for (_, w) in now {
            match w {
                Waiter::Reply(r, msg) => { let _ = r.send(Ok(msg)); }
                Waiter::Read(r, max) => self.read_page(id, r, max),
            }
        }
    }

    fn read_page(&self, id: u64, reply: agent::Reply, max: usize) {
        let Some(t) = self.tabs.iter().find(|t| t.id == id) else { let _ = reply.send(Err("No such tab".into())); return };
        let _ = t.view.evaluate_script_with_callback(&agent::read_js(max), move |r| { let _ = reply.send(Ok(agent::decode(&r))); });
    }

    /// One tool call from Claude. Pages are driven with scripts; Crowex's own pages are off limits.
    fn agent(&mut self, call: agent::Call) {
        let (a, reply) = (&call.args, call.reply);
        self.agent_seen = Some(Instant::now());
        self.push_state();
        let id = a["tab"].as_u64().unwrap_or(self.active);
        let Some(i) = self.idx(id) else { let _ = reply.send(Err(format!("No tab {id}. Call list_tabs."))); return };
        let internal = is_internal(&self.tabs[i].url);
        let run = |t: &Tab, js: String, reply: agent::Reply| { let _ = t.view.evaluate_script_with_callback(&js, move |r| { let _ = reply.send(Ok(agent::decode(&r))); }); };
        match call.tool.as_str() {
            "list_tabs" => {
                let list: Vec<String> = self.tabs.iter().map(|t| format!("{} {}{} — {}", t.id, if t.id == self.active { "(active) " } else { "" },
                    if t.title.is_empty() { "New tab" } else { &t.title }, if is_internal(&t.url) { "crowex://".to_string() + internal_name(&t.url) } else { t.url.clone() })).collect();
                let _ = reply.send(Ok(list.join("\n")));
            }
            "open_tab" => {
                let url = resolve(a["url"].as_str().unwrap_or(""), &self.s);
                let nid = self.new_tab(&url, !a["background"].as_bool().unwrap_or(false));
                self.waiters.push((nid, Waiter::Reply(reply, format!("Opened tab {nid}: {url}"))));
            }
            "navigate" => {
                let q = a["url"].as_str().unwrap_or("").trim().to_string();
                let t = &self.tabs[i];
                let js = match q.as_str() { "back" => "history.back()", "forward" => "history.forward()", "reload" => "location.reload()", _ => "" };
                if !js.is_empty() { let _ = t.view.evaluate_script(js); }
                else {
                    let url = resolve(&q, &self.s);
                    if is_internal(&url) { let _ = reply.send(Err("Crowex's own pages can't be opened by an agent".into())); return }
                    let prev = self.active;
                    self.active = id;
                    self.navigate(&url);
                    if prev != id { self.active = prev; self.push_state(); }
                }
                let nid = if self.idx(id).is_some() { id } else { self.active }; // navigating across a protection exception rebuilds the tab
                self.waiters.push((nid, Waiter::Reply(reply, format!("Loaded in tab {nid}. Call read_page to see it."))));
            }
            "switch_tab" => { self.activate(id); let _ = reply.send(Ok(format!("Showing tab {id}"))); }
            "close_tab" => { self.close_tab(id); let _ = reply.send(Ok(format!("Closed tab {id}"))); }
            _ if internal => { let _ = reply.send(Err("This is a Crowex page (new tab or settings). Navigate to a website first.".into())); }
            "read_page" => {
                let max = a["max_chars"].as_u64().unwrap_or(20_000).clamp(500, 200_000) as usize;
                if self.tabs[i].loading { self.waiters.push((id, Waiter::Read(reply, max))) } else { self.read_page(id, reply, max) }
            }
            "click" => run(&self.tabs[i], agent::click_js(a), reply),
            "type" => run(&self.tabs[i], agent::type_js(a), reply),
            "scroll" => run(&self.tabs[i], agent::scroll_js(a), reply),
            "run_js" => run(&self.tabs[i], agent::run_js(a["code"].as_str().unwrap_or("")), reply),
            other => { let _ = reply.send(Err(format!("Unknown tool {other}"))); }
        }
    }

    /// Timers: reminders falling due and the "Claude is browsing" sign going quiet.
    fn tick(&mut self) {
        let now = Instant::now();
        let mut changed = false;
        let mut due = vec![];
        for t in &mut self.tabs {
            if t.remind.is_some_and(|r| r <= now) { t.remind = None; t.due = true; changed = true; due.push(if t.title.is_empty() { host_of(&t.url) } else { t.title.clone() }); }
            // a notification on the tab you're already looking at only needs a moment
            if t.id == self.active && t.notify.is_some_and(|n| now - n > Duration::from_secs(8)) { t.notify = None; changed = true; }
        }
        if self.agent_seen.is_some_and(|a| now - a > Duration::from_secs(8)) { self.agent_seen = None; changed = true; }
        if let Some(d) = due.first() {
            self.toast_as(&format!("Reminder: {d}"), "yellow");
            if !self.focused { self.window.request_user_attention(Some(tao::window::UserAttentionType::Critical)); }
        }
        if changed { self.push_state() }
    }
    fn next_wake(&self) -> Option<Instant> {
        let rem = self.tabs.iter().filter_map(|t| t.remind);
        let notes = self.tabs.iter().filter(|t| t.id == self.active).filter_map(|t| t.notify.map(|n| n + Duration::from_secs(8)));
        rem.chain(notes).chain(self.agent_seen.map(|a| a + Duration::from_secs(8))).min()
    }

    fn handle(&mut self, ev: Ev, target: &EventLoopWindowTarget<Ev>, flow: &mut ControlFlow) {
        match ev {
            Ev::Chrome(b) => self.chrome_cmd(&b, target, flow),
            Ev::Tab(id, b, uri) => self.page_cmd(id, &b, &uri),
            Ev::Panel(b) => {
                if let Ok(v) = serde_json::from_str::<Value>(&b) {
                    if v["t"].as_str() == Some(self.token.as_str()) { if let Some(k) = v["k"].as_str() { if KEYS.contains(&k) { self.key(k) } } }
                }
            }
            Ev::Title(id, t) => if let Some(i) = self.idx(id) {
                let unread = |s: &str| s.starts_with('(') && s[1..].chars().next().is_some_and(|c| c.is_ascii_digit());
                let tab = &mut self.tabs[i];
                if id != self.active && self.s.privacy.notifications && unread(&t) && !unread(&tab.title) && !tab.loading { tab.notify = Some(Instant::now()) }
                tab.title = t.chars().take(200).collect();
                self.push_state()
            },
            Ev::Load(id, started, url) => if let Some(i) = self.idx(id) {
                let t = &mut self.tabs[i];
                if started && host_of(&url) != host_of(&t.url) { t.blocked = 0; }
                t.loading = started;
                if !url.is_empty() && url != "about:blank" { t.url = url; }
                let host = host_of(&t.url);
                let now_allowed = allowed(&host, &self.s.privacy.allow);
                let changed = now_allowed != t.allowed && !is_internal(&t.url);
                #[cfg(target_os = "linux")]
                if started && changed { lin::apply_filter(&t.view, self.s.privacy.level > 0 && !now_allowed); }
                t.allowed = now_allowed;
                let _ = changed;
                if !started { if let Some(t) = self.tabs.get(i) { let _ = t.view.zoom(t.zoom); } }
                self.push_state();
                if !started { self.save_session(); self.wake(id); }
            },
            Ev::PanelLoaded => if let Some(t) = self.pending_send.take() { self.send_to_panel(t) },
            Ev::NewTab(u) => { if u.starts_with("http://") || u.starts_with("https://") { self.new_tab(&u, true); } }
            Ev::Download(name, done) => match done {
                None => self.toast(&format!("Downloading {name}")),
                Some(true) => self.toast(&format!("Saved {name} to Downloads")),
                Some(false) => self.toast("Download failed"),
            },
            Ev::Blocked(id) => if let Some(i) = self.idx(id) {
                self.tabs[i].blocked += 1;
                // coalesce: the toolbar badge only needs a refresh every few blocks
                if self.tabs[i].blocked <= 3 || self.tabs[i].blocked % 5 == 0 { self.push_state() }
            },
            Ev::PageInfo(r) => {
                let v: Value = serde_json::from_str(&r).ok().map(|v: Value| if let Value::String(s) = &v { serde_json::from_str(s).unwrap_or(v) } else { v }).unwrap_or(Value::Null);
                let (t, u, s) = (v["t"].as_str().unwrap_or(""), v["u"].as_str().unwrap_or(""), v["s"].as_str().unwrap_or("").trim());
                if u.is_empty() { self.toast("Couldn’t read this page"); return }
                let mut text = format!("About this page: {t}\n{u}");
                if !s.is_empty() { text.push_str(&format!("\n\nSelected text:\n\"{s}\"")); }
                text.push_str("\n\n");
                self.send_to_panel(text);
            }
            Ev::Agent(call) => self.agent(call),
            Ev::AgentError(e) => { self.agent_port = None; self.toast(&e) }
            Ev::FilterReady => {
                #[cfg(target_os = "linux")]
                for t in &self.tabs { lin::apply_filter(&t.view, self.s.privacy.level > 0 && !t.allowed); }
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = install::data_dir();
    let _ = std::fs::create_dir_all(&data);
    let paths = Paths {
        settings: data.join("settings.json"), session: data.join("session.json"), web: data.join("web"),
        downloads: dirs::download_dir().unwrap_or_else(|| data.clone()), data: data.clone(),
    };
    let s: Settings = settings::load::<Settings>(&paths.settings).sanitize();
    let mode = if args.iter().any(|a| a == "--uninstall") { Mode::Uninstall }
        else if install::needs_install(&data) && !args.iter().any(|a| a == "--portable") { Mode::Install }
        else if !s.onboarded { Mode::Onboard } else { Mode::Browse };
    let open_args: Vec<String> = args.iter().filter(|a| !a.starts_with("--")).cloned().collect();
    let install_info = install::info();

    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let icon = Icon::from_rgba(include_bytes!("../assets/icon64.rgba").to_vec(), 64, 64).ok();
    let staged = mode != Mode::Browse;
    #[allow(unused_mut)]
    let mut wb = WindowBuilder::new()
        .with_title("Crowex")
        .with_decorations(false)
        .with_window_icon(icon)
        .with_min_inner_size(LogicalSize::new(640.0, 420.0))
        .with_inner_size(if staged { LogicalSize::new(960.0, 680.0) } else { LogicalSize::new(1320.0, 860.0) });
    #[cfg(windows)]
    { use tao::platform::windows::WindowBuilderExtWindows; wb = wb.with_undecorated_shadow(true); }
    let window = wb.build(&event_loop).expect("window");
    #[cfg(windows)]
    win::round_window(&window);

    #[cfg(target_os = "linux")]
    let fixed = {
        use gtk::prelude::*;
        use tao::platform::unix::WindowExtUnix;
        let f = gtk::Fixed::new();
        let vbox = window.default_vbox().expect("gtk box");
        vbox.pack_start(&f, true, true, 0);
        f.show_all();
        f
    };

    let shared = Arc::new(Mutex::new(s.clone()));
    let blocker = Arc::new(Blocker::load());
    let mut ctx = WebContext::new(Some(paths.web.clone()));
    let token = token();
    let info = json!({"version": VERSION, "platform": std::env::consts::OS, "engine": wry::webview_version().unwrap_or_default(),
        "domains": blocker.domain_count(), "cosmetic": blocker.selector_count(), "data_dir": paths.data.display().to_string(), "installed": install::running_installed()}).to_string();
    let pc = proxy.clone();
    let chrome_b = App::builder(&mut ctx, &s.appearance.bg, cfg!(debug_assertions))
        .with_custom_protocol("crowex".into(), protocol(shared.clone(), Arc::new(info)))
        .with_url(format!("{INTERNAL}chrome.html"))
        .with_ipc_handler(move |r: http::Request<String>| { let _ = pc.send_event(Ev::Chrome(r.body().clone())); })
        .with_hotkeys_zoom(false);
    #[cfg(windows)]
    let chrome_b = chrome_b.with_https_scheme(true);
    #[cfg(target_os = "linux")]
    let chrome = { use wry::WebViewBuilderExtUnix; chrome_b.build_gtk(&fixed).expect("chrome view") };
    #[cfg(not(target_os = "linux"))]
    let chrome = chrome_b.build_as_child(&window).expect("chrome view");

    let mut app = App {
        window, proxy, ctx, chrome,
        #[cfg(target_os = "linux")]
        fixed,
        tabs: vec![], active: 0, next_id: 1, closed: vec![], panel: None, panel_open: false, pending_send: None,
        side: 0.0, side_anim: None, panel_w: 0.0, panel_anim: None,
        s: s.clone(), shared, blocker, paths, token, mode, install: install_info, focused: true, ready: false, open_args,
        gate: Arc::new(Mutex::new(agent::Gate::default())), agent_port: None, agent_seen: None, waiters: vec![],
    };
    app.sync_agent();
    app.side = app.side_target();
    app.layout();

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => app.layout(),
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => app.tick(),
            Event::UserEvent(ev) => app.handle(ev, target, flow),
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => { app.layout(); if app.ready { app.push_state(); } }
                WindowEvent::Focused(f) => { app.focused = f; if app.ready { app.push_state(); } }
                WindowEvent::CloseRequested => { app.save_session(); *flow = ControlFlow::Exit; }
                _ => {}
            },
            _ => {}
        }
        if *flow == ControlFlow::Exit { return }
        if (app.side_anim.is_some() || app.panel_anim.is_some()) && app.step() { *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(8)); }
        else if let Some(t) = app.next_wake() { *flow = ControlFlow::WaitUntil(t.max(Instant::now())); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolve_inputs() {
        let s = Settings::default();
        assert_eq!(resolve("example.com", &s), "https://example.com");
        assert_eq!(resolve("localhost:8080/x", &s), "http://localhost:8080/x");
        assert_eq!(resolve("http://a.b/c?d", &s), "http://a.b/c?d");
        assert!(resolve("rust borrow checker", &s).starts_with("https://duckduckgo.com/?q=rust+borrow+checker"));
        assert!(resolve("javascript:alert(1)", &s).starts_with("https://duckduckgo.com/"));
        assert!(resolve("file.txt", &s).starts_with("https://file.txt"));
        assert_eq!(resolve("crowex://settings", &s), format!("{INTERNAL}settings.html"));
        assert_eq!(internal_name(&format!("{INTERNAL}settings.html#privacy")), "settings");
    }
    #[test]
    fn easing_hits_ends() {
        assert!((bezier(0.2, 0.8, 0.2, 1.0, 0.0)).abs() < 1e-6);
        assert!((bezier(0.2, 0.8, 0.2, 1.0, 1.0) - 1.0).abs() < 1e-6);
        assert!(bezier(0.2, 0.8, 0.2, 1.0, 0.5) > 0.8);
    }
}
