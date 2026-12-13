//! Windows specifics: rounded corners, the network blocker on WebView2, clearing data,
//! and per-user registration (shortcuts, Apps & features, default-browser capability).
use crate::blocker::{allowed, host_of, Blocker};
use crate::settings::Settings;
use crate::{Ev, VERSION};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, PWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;
use wry::{WebView, WebViewExtWindows};

/// Windows 11 rounds undecorated windows only when asked.
pub fn round_window(window: &Window) {
    let hwnd = HWND(window.hwnd() as _);
    let pref = DWMWCP_ROUND;
    unsafe { let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, std::mem::size_of_val(&pref) as u32); }
}

/// Clip a page view to a rounded rectangle, so pages sit inside soft corners too.
pub fn round(view: &WebView, scale: f64, radius: f64) {
    unsafe {
        let mut hwnd = HWND::default();
        if view.controller().ParentWindow(&mut hwnd).is_err() { return }
        let mut r = RECT::default();
        if GetClientRect(hwnd, &mut r).is_err() { return }
        let d = (radius * scale * 2.0).round() as i32;
        let rgn = CreateRoundRectRgn(0, 0, r.right + 1, r.bottom + 1, d, d);
        SetWindowRgn(hwnd, Some(rgn), true);
    }
}

/// Block listed requests before they leave the machine and add Sec-GPC to the rest.
pub fn attach_blocker(view: &WebView, id: u64, proxy: EventLoopProxy<Ev>, shared: Arc<Mutex<Settings>>, blocker: Arc<Blocker>) {
    unsafe {
        let wv = view.webview();
        let Ok(env) = wv.cast::<ICoreWebView2_2>().and_then(|w| w.Environment()) else { return };
        // the top-level address, to know which party a request belongs to
        let top: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
        let t1 = top.clone();
        let mut token = 0i64;
        let _ = wv.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args { let mut u = PWSTR::null(); a.Uri(&mut u)?; *t1.borrow_mut() = take_pwstr(u); }
                Ok(())
            })),
            &mut token,
        );
        let _ = wv.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
        let _ = wv.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let req = args.Request()?;
                let mut u = PWSTR::null();
                req.Uri(&mut u)?;
                let uri = take_pwstr(u);
                if uri.starts_with("https://crowex.localhost") { return Ok(()) }
                let page = top.borrow().clone();
                let page_host = host_of(&page);
                let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                args.ResourceContext(&mut ctx)?;
                let main_doc = ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && uri == page;
                let (block, gpc) = {
                    let s = shared.lock().unwrap();
                    let b = !main_doc && !allowed(&page_host, &s.privacy.allow) && blocker.should_block(&host_of(&uri), &page_host, s.privacy.level);
                    (b, s.privacy.gpc)
                };
                if block {
                    let resp = env.CreateWebResourceResponse(None, 403, w!("Blocked by Crowex"), w!(""))?;
                    args.SetResponse(&resp)?;
                    let _ = proxy.send_event(Ev::Blocked(id));
                } else if gpc {
                    if let Ok(h) = req.Headers() { let _ = h.SetHeader(w!("Sec-GPC"), w!("1")); }
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

pub fn clear_data(view: &WebView) {
    unsafe {
        let Ok(p) = view.webview().cast::<ICoreWebView2_13>().and_then(|w| w.Profile()) else { return };
        if let Ok(p2) = p.cast::<ICoreWebView2Profile2>() {
            let _ = p2.ClearBrowsingDataAll(&ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(()))));
        }
    }
}

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Crowex";
const CLIENT: &str = r"Software\Clients\StartMenuInternet\Crowex";
const PROGID: &str = r"Software\Classes\CrowexHTML";

fn start_menu() -> std::path::PathBuf { dirs::data_dir().unwrap_or_default().join(r"Microsoft\Windows\Start Menu\Programs\Crowex.lnk") }
fn desktop() -> Option<std::path::PathBuf> { dirs::desktop_dir().map(|d| d.join("Crowex.lnk")) }

fn shortcut(target: &Path, at: &Path) -> std::result::Result<(), String> {
    let mut l = mslnk::ShellLink::new(target).map_err(|e| e.to_string())?;
    l.set_name(Some("Crowex".into()));
    l.set_icon_location(Some(target.display().to_string()));
    l.set_working_dir(target.parent().map(|p| p.display().to_string()));
    l.create_lnk(at).map_err(|e| e.to_string())
}

pub fn register(target: &Path, desk: bool, menu: bool) -> std::result::Result<(), String> {
    if menu { shortcut(target, &start_menu())? }
    if desk { if let Some(d) = desktop() { shortcut(target, &d)? } }
    let exe = target.display().to_string();
    let q = format!("\"{exe}\"");
    let hk = RegKey::predef(HKEY_CURRENT_USER);
    let e = |r: std::io::Result<()>| r.map_err(|e| e.to_string());
    let (u, _) = hk.create_subkey(UNINSTALL).map_err(|e| e.to_string())?;
    e(u.set_value("DisplayName", &"Crowex"))?;
    e(u.set_value("DisplayVersion", &VERSION))?;
    e(u.set_value("Publisher", &"Crowex"))?;
    e(u.set_value("DisplayIcon", &exe))?;
    e(u.set_value("InstallLocation", &target.parent().map(|p| p.display().to_string()).unwrap_or_default()))?;
    e(u.set_value("UninstallString", &format!("{q} --uninstall")))?;
    e(u.set_value("NoModify", &1u32))?;
    e(u.set_value("NoRepair", &1u32))?;
    e(u.set_value("EstimatedSize", &((std::fs::metadata(target).map(|m| m.len()).unwrap_or(0) / 1024) as u32)))?;
    // lets Windows list Crowex under Settings > Default apps
    let (p, _) = hk.create_subkey(PROGID).map_err(|e| e.to_string())?;
    e(p.set_value("", &"Crowex HTML Document"))?;
    e(p.create_subkey("DefaultIcon").and_then(|(k, _)| k.set_value("", &format!("{exe},0"))))?;
    e(p.create_subkey(r"shell\open\command").and_then(|(k, _)| k.set_value("", &format!("{q} \"%1\""))))?;
    let (c, _) = hk.create_subkey(CLIENT).map_err(|e| e.to_string())?;
    e(c.set_value("", &"Crowex"))?;
    e(c.create_subkey(r"shell\open\command").and_then(|(k, _)| k.set_value("", &q)))?;
    e(c.create_subkey("DefaultIcon").and_then(|(k, _)| k.set_value("", &format!("{exe},0"))))?;
    let (cap, _) = c.create_subkey("Capabilities").map_err(|e| e.to_string())?;
    e(cap.set_value("ApplicationName", &"Crowex"))?;
    e(cap.set_value("ApplicationDescription", &"A calm, private browser"))?;
    e(cap.set_value("ApplicationIcon", &format!("{exe},0")))?;
    for (k, sub) in [("http", "URLAssociations"), ("https", "URLAssociations"), (".html", "FileAssociations"), (".htm", "FileAssociations")] {
        e(cap.create_subkey(sub).and_then(|(x, _)| x.set_value(k, &"CrowexHTML")))?;
    }
    e(hk.create_subkey(r"Software\RegisteredApplications").and_then(|(k, _)| k.set_value("Crowex", &format!(r"{CLIENT}\Capabilities"))))?;
    Ok(())
}

pub fn unregister(wipe: bool, data: &Path) {
    let _ = std::fs::remove_file(start_menu());
    if let Some(d) = desktop() { let _ = std::fs::remove_file(d); }
    let hk = RegKey::predef(HKEY_CURRENT_USER);
    for k in [UNINSTALL, CLIENT, PROGID] { let _ = hk.delete_subkey_all(k); }
    if let Ok(r) = hk.open_subkey_with_flags(r"Software\RegisteredApplications", winreg::enums::KEY_SET_VALUE) { let _ = r.delete_value("Crowex"); }
    // the running exe and WebView2's files are locked until we exit, so a short-lived cmd removes them after
    let dir = crate::install::install_dir();
    let mut script = format!("timeout /T 3 /NOBREAK >NUL & rmdir /S /Q \"{}\"", dir.display());
    if wipe { script.push_str(&format!(" & rmdir /S /Q \"{}\"", data.display())); }
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("cmd").args(["/C", &script]).creation_flags(0x0800_0000).spawn();
}
