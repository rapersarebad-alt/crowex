//! Ad, tracker and cookie-banner blocking.
//!
//! Three layers:
//! 1. Network: requests to known ad and tracker hosts never leave the machine
//!    (WebView2 request filter on Windows, a compiled WebKit content filter on Linux).
//! 2. Cosmetic: CSS that removes ad boxes and the gaps they leave.
//! 3. Page script: cookie-banner rejection, YouTube ad skipping, Global Privacy Control.
use crate::settings::Settings;
use std::collections::HashSet;
use std::io::Read;

static DOMAINS_GZ: &[u8] = include_bytes!("../assets/domains.txt.gz");
static COSMETIC_GZ: &[u8] = include_bytes!("../assets/cosmetic.txt.gz");

fn gunzip(b: &[u8]) -> String {
    let mut s = String::new();
    flate2::read::GzDecoder::new(b).read_to_string(&mut s).expect("bundled list is valid gzip");
    s
}

pub struct Blocker {
    domains: HashSet<String>,
    selectors: Vec<String>,
}

/// Second-level suffixes where the registrable domain has three labels (co.uk, com.au...).
#[cfg_attr(not(windows), allow(dead_code))]
const TWO_PART: &[&str] = &["co.uk", "org.uk", "ac.uk", "gov.uk", "com.au", "net.au", "org.au", "co.jp", "ne.jp", "or.jp", "co.nz", "com.br", "com.mx", "co.in", "co.za", "com.tr", "co.il", "com.cn", "com.hk", "com.sg", "co.kr", "com.ar", "com.tw"];

/// Approximate registrable domain ("news.bbc.co.uk" -> "bbc.co.uk").
/// shortcut: a small suffix table instead of the full public suffix list; good enough to tell first- from third-party.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn site_of(host: &str) -> &str {
    let h = host.trim_end_matches('.');
    let parts: Vec<&str> = h.rsplitn(4, '.').collect();
    if parts.len() >= 3 && TWO_PART.contains(&format!("{}.{}", parts[1], parts[0]).as_str()) {
        let keep = parts[0].len() + parts[1].len() + parts[2].len() + 2;
        return &h[h.len() - keep..];
    }
    if parts.len() >= 2 { let keep = parts[0].len() + parts[1].len() + 1; return &h[h.len() - keep..]; }
    h
}

pub fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase())).unwrap_or_default()
}

pub fn allowed(host: &str, allow: &[String]) -> bool {
    allow.iter().any(|a| host == a || host.ends_with(&format!(".{a}")))
}

impl Blocker {
    pub fn load() -> Self {
        let domains = gunzip(DOMAINS_GZ).lines().map(str::to_owned).collect();
        let selectors = gunzip(COSMETIC_GZ).lines().filter(|l| !l.is_empty() && !l.contains("</")).map(str::to_owned).collect();
        Self { domains, selectors }
    }
    pub fn domain_count(&self) -> usize { self.domains.len() }
    pub fn selector_count(&self) -> usize { self.selectors.len() }

    /// True if `host` or any parent domain of it is on the list.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn listed(&self, host: &str) -> bool {
        let mut h = host;
        loop {
            if self.domains.contains(h) { return true }
            match h.find('.') { Some(i) => h = &h[i + 1..], None => return false }
        }
    }

    /// Should a request for `req_host`, made by a page on `page_host`, be blocked?
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn should_block(&self, req_host: &str, page_host: &str, level: u8) -> bool {
        if level == 0 || req_host.is_empty() || !self.listed(req_host) { return false }
        // Standard only blocks third parties, so a site's own login or CDN on a listed host keeps working.
        level >= 2 || site_of(req_host) != site_of(page_host)
    }

    /// Safari-format content-blocker rules for WebKitGTK.
    pub fn webkit_rules(&self, level: u8) -> String {
        let types = r#"["image","style-sheet","script","font","raw","svg-document","media","popup"]"#;
        let party = if level >= 2 { "" } else { r#","load-type":["third-party"]"# };
        let mut out = String::with_capacity(self.domains.len() * 120);
        out.push('[');
        for (i, d) in self.domains.iter().enumerate() {
            if i > 0 { out.push(',') }
            let esc = d.replace('.', "\\\\.");
            out.push_str(&format!(r#"{{"trigger":{{"url-filter":"^[a-z-]+://([^/]*\\.)?{esc}[:/]","resource-type":{types}{party}}},"action":{{"type":"block"}}}}"#));
        }
        out.push(']');
        out
    }

    /// The script every page gets at document start.
    pub fn page_script(&self, s: &Settings, token: &str, keys: &[&str]) -> String {
        let p = &s.privacy;
        let mut css = String::new();
        if p.level > 0 && p.cosmetic {
            css.push_str(BASE_COSMETIC);
            if p.level >= 2 {
                // :is() forgives selectors the engine does not know, so one bad rule cannot void the rest.
                for chunk in self.selectors.chunks(800) { css.push_str(&format!(":is({}){{display:none!important}}\n", chunk.join(","))); }
            }
        }
        if p.cookies > 0 { css.push_str(COOKIE_CSS) }
        let cfg = serde_json::json!({
            "tok": token, "keys": keys, "css": css, "ck": p.cookies, "gpc": p.gpc,
            "yt": p.level > 0 && p.youtube, "allow": p.allow, "nt": p.notifications,
        });
        format!("(()=>{{const C={cfg};{PAGE_JS}}})();")
    }
}

const BASE_COSMETIC: &str = "ins.adsbygoogle,iframe[src*=\"doubleclick.net\"],iframe[id^=\"google_ads_iframe\"],div[id^=\"div-gpt-ad\"],div[id^=\"google_ads\"],[data-ad-slot],[data-google-query-id],.adsbox,.ad-slot,.ad-container,.ad-banner,.advertisement,.sponsored-content,amp-ad,amp-embed[type=\"taboola\"],#taboola-below-article-thumbnails,.trc_related_container,.OUTBRAIN,[id^=\"outbrain_widget\"]{display:none!important}\n";

const COOKIE_CSS: &str = "#onetrust-consent-sdk,#onetrust-banner-sdk,#CybotCookiebotDialog,#CybotCookiebotDialogBodyUnderlay,#usercentrics-root,#didomi-host,.didomi-popup-backdrop,#qc-cmp2-container,.qc-cmp2-container,.fc-consent-root,#truste-consent-track,.truste_overlay,.truste_box_overlay,#cookie-law-info-bar,.cli-modal-backdrop,#cmplz-cookiebanner-container,.cmplz-cookiebanner,#moove_gdpr_cookie_info_bar,.cc-window,.cc-banner,#cookiescript_injected,#termly-code-snippet-support,.osano-cm-window,#iubenda-cs-banner,.iubenda-cs-container,#sp_message_container,[id^=\"sp_message_container\"],.sp_veil,#gdpr-cookie-message,.cookie-notice,#cookie-notice,#cookieConsent,#cookie-consent,.cookie-consent,.cookie-banner,#cookie-banner,.cookies-banner,[aria-label=\"cookieconsent\"],tp-yt-paper-dialog.ytd-consent-bump-v2-lightbox{display:none!important}\nhtml.cx-unlock,html.cx-unlock body{overflow:auto!important;position:static!important}\n";

/// Runs in every frame at document start. `C` is filled in by Rust.
const PAGE_JS: &str = r#"
if(window.__cxDone)return;window.__cxDone=1;
const post=window.ipc&&window.ipc.postMessage?window.ipc.postMessage.bind(window.ipc):null,top=window===window.top;
if(top&&post)addEventListener('keydown',e=>{const k=e.key.toLowerCase(),mod=e.ctrlKey||e.metaKey;if(!mod&&!e.altKey&&k!=='f5'&&k!=='f12')return;const key=(mod?'C':'')+(e.shiftKey?'S':'')+(e.altKey?'A':'')+':'+k;if(C.keys.includes(key)){e.preventDefault();e.stopImmediatePropagation();post(JSON.stringify({t:C.tok,c:'key',k:key}))}},true);
// Ctrl/middle-click on a link opens it in a background tab (blue until you look at it)
const bg=e=>{if(!(e.button===1||(e.button===0&&(e.ctrlKey||e.metaKey))))return;const a=e.target.closest&&e.target.closest('a[href]');if(!a||!/^https?:/.test(a.href))return;e.preventDefault();e.stopImmediatePropagation();post(JSON.stringify({t:C.tok,c:'bg',u:a.href}))};
if(post){addEventListener('click',bg,true);addEventListener('auxclick',bg,true)}
// site notifications become a green tab and a message in Crowex
if(post){const N=function(title,o){post(JSON.stringify({t:C.tok,c:'notify',title:String(title).slice(0,200),body:String(o&&o.body||'').slice(0,300)}))};
N.permission=C.nt?'granted':'denied';N.requestPermission=cb=>{if(typeof cb==='function')cb(N.permission);return Promise.resolve(N.permission)};
N.prototype.close=function(){};N.prototype.addEventListener=function(){};try{Object.defineProperty(window,'Notification',{value:N,configurable:true,writable:true})}catch(e){}}
if(C.gpc){try{Object.defineProperty(Navigator.prototype,'globalPrivacyControl',{get:()=>true,configurable:true})}catch(e){}}
const h=location.hostname;if(C.allow.some(a=>h===a||h.endsWith('.'+a)))return;
// YouTube: strip ad data from the player responses before the player reads it (first-party video ads cannot be blocked by host)
if(C.yt&&top&&/(^|\.)youtube\.com$/.test(h)){
  const K=['adPlacements','playerAds','adSlots','adBreakHeartbeatParams'];
  const prune=o=>{try{if(o&&typeof o==='object'){for(const k of K)if(k in o)delete o[k];if(o.playerResponse&&typeof o.playerResponse==='object')for(const k of K)if(k in o.playerResponse)delete o.playerResponse[k]}}catch(e){}return o};
  const jp=JSON.parse;JSON.parse=function(){return prune(jp.apply(this,arguments))};
  let ipr;try{Object.defineProperty(window,'ytInitialPlayerResponse',{get:()=>ipr,set:v=>{ipr=prune(v)},configurable:true})}catch(e){}
  const rj=Response.prototype.json;Response.prototype.json=function(){return rj.apply(this,arguments).then(prune)};
}
// WebView2 runs this before the page has a root element, so wait for it
const go=()=>{
if(C.css){const st=document.createElement('style');st.textContent=C.css;const put=()=>{const p=document.head||document.documentElement;if(p&&st.parentNode!==p)p.appendChild(st)};put();new MutationObserver(put).observe(document.documentElement,{childList:true});document.addEventListener('DOMContentLoaded',put)}
if(C.ck===2){
  const SEL=['#onetrust-reject-all-handler','.ot-pc-refuse-all-handler','#CybotCookiebotDialogBodyButtonDecline','#CybotCookiebotDialogBodyLevelButtonLevelOptinDeclineAll','#didomi-notice-disagree-button','.didomi-continue-without-agreeing','.fc-cta-do-not-consent','.cmplz-deny','.cky-btn-reject','#cookiescript_reject','.osano-cm-denyAll','.iubenda-cs-reject-btn','#truste-consent-required','button[data-testid="uc-deny-all-button"]','.sp_choice_type_REJECT_ALL','button[mode="secondary"][aria-label*="isagree"]','[data-cookiefirst-action="reject"]','.cc-deny','#cookie_action_close_header_reject','.moove-gdpr-infobar-reject-btn','button[aria-label*="Reject all" i]','button[aria-label*="Decline" i]'];
  const WORDS=/^(reject all|reject|decline all|decline|deny all|deny|refuse all|refuse|only necessary|necessary only|use necessary cookies only|only essential|essential only|continue without accepting|alle ablehnen|ablehnen|tout refuser|refuser|rechazar todo|rechazar|rifiuta tutto|rifiuta|weigeren|alles weigeren)$/i;
  const box=el=>{for(let n=el,i=0;n&&i<8;n=n.parentElement,i++){if(/cookie|consent|gdpr|privacy|cmp|didomi|onetrust|banner/i.test((n.id||'')+' '+(n.className&&n.className.baseVal===undefined?n.className:'')))return true}return false};
  let done=false;const unlock=()=>document.documentElement.classList.add('cx-unlock');
  const roots=()=>{const r=[document];document.querySelectorAll('#usercentrics-root,#cmpwrapper,[id^="sp_message_iframe"]').forEach(x=>x.shadowRoot&&r.push(x.shadowRoot));return r};
  const tryIt=()=>{if(done)return;for(const r of roots()){for(const s of SEL){const b=r.querySelector(s);if(b){b.click();done=true;unlock();return}}
    for(const b of r.querySelectorAll('button,a[role="button"],[role="button"],input[type="button"]')){const t=(b.innerText||b.value||'').trim();if(t.length<40&&WORDS.test(t)&&box(b)){b.click();done=true;unlock();return}}}};
  const mo=new MutationObserver(tryIt);const start=()=>{tryIt();mo.observe(document.documentElement,{childList:true,subtree:true});setTimeout(()=>mo.disconnect(),20000)};
  if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',start);else start();
}
if(C.ck>0)document.addEventListener('DOMContentLoaded',()=>setTimeout(()=>{if(getComputedStyle(document.body).overflow==='hidden'&&document.querySelector('#onetrust-consent-sdk,#CybotCookiebotDialog,#didomi-host,#usercentrics-root,.qc-cmp2-container,.fc-consent-root,#sp_message_container'))document.documentElement.classList.add('cx-unlock')},800));
if(C.yt&&top&&/(^|\.)youtube\.com$/.test(h)){
  const st=document.createElement('style');st.textContent='ytd-ad-slot-renderer,ytd-in-feed-ad-layout-renderer,ytd-promoted-sparkles-web-renderer,ytd-banner-promo-renderer,#player-ads,#masthead-ad,.ytp-ad-overlay-container,ytd-rich-item-renderer:has(ytd-ad-slot-renderer){display:none!important}';
  document.documentElement.appendChild(st);
  setInterval(()=>{const p=document.querySelector('.html5-video-player.ad-showing');if(p){const v=p.querySelector('video');if(v&&isFinite(v.duration)&&v.duration>0){v.muted=true;v.currentTime=v.duration}const s=p.querySelector('.ytp-skip-ad-button,.ytp-ad-skip-button,.ytp-ad-skip-button-modern');if(s)s.click()}},250);
}
};if(document.documentElement)go();else{const o=new MutationObserver(()=>{if(document.documentElement){o.disconnect();go()}});o.observe(document,{childList:true})}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_and_party() {
        let b = Blocker::load();
        assert!(b.domain_count() > 50_000);
        assert!(b.listed("doubleclick.net"));
        assert!(b.listed("stats.g.doubleclick.net"));
        assert!(!b.listed("duckduckgo.com"));
        assert!(!b.listed("example.org"));
        assert_eq!(site_of("news.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(site_of("a.b.example.com"), "example.com");
        assert_eq!(site_of("localhost"), "localhost");
        // standard level lets a site load its own listed subdomain; aggressive does not
        assert!(b.should_block("ad.doubleclick.net", "news.example.com", 1));
        assert!(!b.should_block("ad.doubleclick.net", "www.doubleclick.net", 1));
        assert!(b.should_block("ad.doubleclick.net", "www.doubleclick.net", 2));
        assert!(!b.should_block("ad.doubleclick.net", "example.com", 0));
        assert!(allowed("www.example.com", &["example.com".into()]));
        assert!(!allowed("badexample.com", &["example.com".into()]));
    }
}
