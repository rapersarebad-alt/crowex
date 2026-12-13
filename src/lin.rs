//! Linux specifics: the WebKit content filter, desktop integration and clearing data.
use crate::{blocker::Blocker, Ev, VERSION};
use std::cell::RefCell;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use tao::event_loop::EventLoopProxy;
use webkit2gtk::ffi;
use webkit2gtk::glib::translate::ToGlibPtr;
use webkit2gtk::WebViewExt;
use wry::{WebView, WebViewExtUnix};

thread_local! {
    /// The compiled filter, shared by every tab once ready.
    static FILTER: RefCell<Option<usize>> = const { RefCell::new(None) };
}

struct Job { store: *mut ffi::WebKitUserContentFilterStore, id: CString, json: Option<String>, proxy: EventLoopProxy<Ev> }

unsafe extern "C" fn loaded(_: *mut webkit2gtk::glib::gobject_ffi::GObject, res: *mut webkit2gtk::gio::ffi::GAsyncResult, data: webkit2gtk::glib::ffi::gpointer) {
    let mut job = unsafe { Box::from_raw(data as *mut Job) };
    let mut err = std::ptr::null_mut();
    let f = unsafe { ffi::webkit_user_content_filter_store_load_finish(job.store, res, &mut err) };
    if !f.is_null() { return ready(f, &job.proxy) }
    if !err.is_null() { unsafe { webkit2gtk::glib::ffi::g_error_free(err) } }
    // not cached yet: compile it (takes a few seconds once, then loads instantly)
    let json = job.json.take().unwrap_or_default();
    let bytes = webkit2gtk::glib::Bytes::from_owned(json.into_bytes());
    let (store, id) = (job.store, job.id.as_ptr());
    unsafe { ffi::webkit_user_content_filter_store_save(store, id, bytes.to_glib_none().0, std::ptr::null_mut(), Some(saved), Box::into_raw(job) as _) };
}

unsafe extern "C" fn saved(_: *mut webkit2gtk::glib::gobject_ffi::GObject, res: *mut webkit2gtk::gio::ffi::GAsyncResult, data: webkit2gtk::glib::ffi::gpointer) {
    let job = unsafe { Box::from_raw(data as *mut Job) };
    let mut err = std::ptr::null_mut();
    let f = unsafe { ffi::webkit_user_content_filter_store_save_finish(job.store, res, &mut err) };
    if f.is_null() {
        if !err.is_null() {
            let msg = unsafe { std::ffi::CStr::from_ptr((*err).message) }.to_string_lossy().into_owned();
            eprintln!("crowex: content filter failed to compile: {msg}");
            unsafe { webkit2gtk::glib::ffi::g_error_free(err) }
        }
        return;
    }
    ready(f, &job.proxy)
}

fn ready(f: *mut ffi::WebKitUserContentFilter, proxy: &EventLoopProxy<Ev>) {
    FILTER.with(|c| {
        if let Some(old) = c.borrow_mut().replace(f as usize) { unsafe { ffi::webkit_user_content_filter_unref(old as *mut _) } }
    });
    let _ = proxy.send_event(Ev::FilterReady);
}

/// Load (or compile and cache) the network filter for `level`.
pub fn prepare(data: &Path, blocker: &Blocker, level: u8, proxy: EventLoopProxy<Ev>) {
    let dir = data.join("filters");
    let _ = std::fs::create_dir_all(&dir);
    let Ok(cdir) = CString::new(dir.to_string_lossy().as_bytes()) else { return };
    let store = unsafe { ffi::webkit_user_content_filter_store_new(cdir.as_ptr()) };
    let id = CString::new(format!("crowex-{VERSION}-{level}-{}", blocker.domain_count())).unwrap();
    let job = Box::new(Job { store, id, json: Some(blocker.webkit_rules(level)), proxy });
    let idp = job.id.as_ptr();
    unsafe { ffi::webkit_user_content_filter_store_load(store, idp, std::ptr::null_mut(), Some(loaded), Box::into_raw(job) as _) };
}

/// Turn the network filter on or off for one tab.
pub fn apply_filter(view: &WebView, on: bool) {
    let Some(ucm) = view.webview().user_content_manager() else { return };
    let ptr: *mut ffi::WebKitUserContentManager = ucm.to_glib_none().0;
    unsafe { ffi::webkit_user_content_manager_remove_all_filters(ptr) };
    if on {
        FILTER.with(|c| if let Some(f) = *c.borrow() { unsafe { ffi::webkit_user_content_manager_add_filter(ptr, f as *mut _) } });
    }
}

pub fn clear_data(view: &WebView) {
    use webkit2gtk::WebsiteDataManagerExtManual;
    if let Some(m) = view.webview().website_data_manager() {
        m.clear(webkit2gtk::WebsiteDataTypes::ALL, webkit2gtk::glib::TimeSpan::from_seconds(0), None::<&webkit2gtk::gio::Cancellable>, |_| {});
    }
}

fn apps_dir() -> PathBuf { dirs::data_dir().unwrap_or_default().join("applications") }
fn icon_path() -> PathBuf { dirs::data_dir().unwrap_or_default().join("icons/hicolor/256x256/apps/crowex.png") }
fn bin_link() -> PathBuf { dirs::home_dir().unwrap_or_default().join(".local/bin/crowex") }
fn desktop_link() -> Option<PathBuf> { dirs::desktop_dir().map(|d| d.join("crowex.desktop")) }

fn entry(exe: &Path) -> String {
    let e = exe.display();
    format!("[Desktop Entry]\nType=Application\nName=Crowex\nGenericName=Web Browser\nComment=A calm, private browser\nExec=\"{e}\" %U\nIcon=crowex\nTerminal=false\nCategories=Network;WebBrowser;\nMimeType=text/html;x-scheme-handler/http;x-scheme-handler/https;\nStartupWMClass=crowex\nActions=new-window;uninstall;\n\n[Desktop Action new-window]\nName=New Window\nExec=\"{e}\"\n\n[Desktop Action uninstall]\nName=Uninstall Crowex\nExec=\"{e}\" --uninstall\n")
}

pub fn register(exe: &Path, desktop: bool, menu: bool) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(exe, std::fs::Permissions::from_mode(0o755));
    let ip = icon_path();
    let _ = std::fs::create_dir_all(ip.parent().unwrap());
    std::fs::write(&ip, include_bytes!("../assets/icon256.png")).map_err(|e| e.to_string())?;
    if menu {
        std::fs::create_dir_all(apps_dir()).map_err(|e| e.to_string())?;
        std::fs::write(apps_dir().join("crowex.desktop"), entry(exe)).map_err(|e| e.to_string())?;
    }
    if desktop {
        if let Some(d) = desktop_link() {
            if std::fs::write(&d, entry(exe)).is_ok() { let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)); }
        }
    }
    let bl = bin_link();
    let _ = std::fs::create_dir_all(bl.parent().unwrap());
    let _ = std::fs::remove_file(&bl);
    let _ = std::os::unix::fs::symlink(exe, &bl);
    Ok(())
}

pub fn unregister(wipe: bool, data: &Path) {
    let _ = std::fs::remove_file(apps_dir().join("crowex.desktop"));
    if let Some(d) = desktop_link() { let _ = std::fs::remove_file(d); }
    let _ = std::fs::remove_file(icon_path());
    let _ = std::fs::remove_file(bin_link());
    let _ = std::fs::remove_dir_all(crate::install::install_dir());
    if wipe { let _ = std::fs::remove_dir_all(data); }
}

/// Clip a page view to rounded corners with the X11 SHAPE extension (the GTK twin of SetWindowRgn).
/// Only views with their own native window can be shaped; otherwise this does nothing.
pub fn round(view: &WebView, w: f64, h: f64, radius: f64) {
    use gtk::prelude::*;
    let wv = view.webview();
    if !wv.has_window() { return }
    let Some(gw) = wv.window() else { return };
    let (w, h, r) = (w.round() as i32, h.round() as i32, radius.min(w / 2.0).min(h / 2.0));
    let ri = r.ceil() as i32;
    let region = gtk::cairo::Region::create();
    for y in 0..ri {
        let d = r - y as f64 - 0.5;
        let inset = (r - (r * r - d * d).max(0.0).sqrt()).round() as i32;
        let row = gtk::cairo::RectangleInt::new(inset, y, (w - 2 * inset).max(0), 1);
        let _ = region.union_rectangle(&row);
        let _ = region.union_rectangle(&gtk::cairo::RectangleInt::new(inset, h - 1 - y, (w - 2 * inset).max(0), 1));
    }
    let _ = region.union_rectangle(&gtk::cairo::RectangleInt::new(0, ri, w, (h - 2 * ri).max(0)));
    gw.shape_combine_region(Some(&region), 0, 0);
}
