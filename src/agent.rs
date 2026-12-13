//! Lets Claude drive Crowex, like Claude in Chrome: a local MCP server (streamable HTTP, JSON replies)
//! on 127.0.0.1. Off until the user turns it on; every request needs the key shown in Settings.
use crate::Ev;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

pub type Reply = mpsc::Sender<Result<String, String>>;
pub struct Call { pub tool: String, pub args: Value, pub reply: Reply }

/// What the server thread needs to know about the user's choice, updated from Settings.
#[derive(Default)]
pub struct Gate { pub enabled: bool, pub key: String }

pub fn serve(port: u16, gate: Arc<Mutex<Gate>>, proxy: EventLoopProxy<Ev>) {
    std::thread::spawn(move || {
        let l = match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => l,
            Err(e) => { let _ = proxy.send_event(Ev::AgentError(format!("Claude control could not start on port {port}: {e}"))); return }
        };
        for s in l.incoming().flatten() {
            let (g, p) = (gate.clone(), proxy.clone());
            std::thread::spawn(move || { let _ = conn(s, port, &g, &p); });
        }
    });
}

fn respond(s: &mut TcpStream, code: &str, body: &str) -> std::io::Result<()> {
    write!(s, "HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\r\n{body}", body.len())?;
    s.flush()
}

fn conn(mut s: TcpStream, port: u16, gate: &Mutex<Gate>, proxy: &EventLoopProxy<Ev>) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(120)))?;
    let mut r = BufReader::new(s.try_clone()?);
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 { return Ok(()) }
        let mut parts = line.split_whitespace();
        let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
        let (mut len, mut host, mut origin, mut auth) = (0usize, String::new(), false, String::new());
        loop {
            let mut h = String::new();
            if r.read_line(&mut h)? == 0 { return Ok(()) }
            let h = h.trim_end();
            if h.is_empty() { break }
            let Some((k, v)) = h.split_once(':') else { continue };
            match k.trim().to_ascii_lowercase().as_str() {
                "content-length" => len = v.trim().parse().unwrap_or(0),
                "host" => host = v.trim().to_ascii_lowercase(),
                "origin" => origin = true,
                "authorization" => auth = v.trim().to_string(),
                _ => {}
            }
        }
        if len > 1 << 20 { return respond(&mut s, "413 Payload Too Large", "{}") }
        let mut body = vec![0; len];
        r.read_exact(&mut body)?;
        // web pages always send Origin and can't choose Host, so both shut out sites in the user's browsers
        let host_ok = host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
        let (enabled, key) = { let g = gate.lock().unwrap(); (g.enabled, g.key.clone()) };
        if origin || !host_ok { respond(&mut s, "403 Forbidden", r#"{"error":"forbidden"}"#)?; continue }
        if !enabled { respond(&mut s, "503 Service Unavailable", r#"{"error":"Claude control is off in Crowex settings"}"#)?; continue }
        if key.len() < 32 || !same(auth.strip_prefix("Bearer ").unwrap_or(""), &key) { respond(&mut s, "401 Unauthorized", r#"{"error":"wrong key"}"#)?; continue }
        if path.split('?').next() != Some("/mcp") { respond(&mut s, "404 Not Found", "{}")?; continue }
        if method != "POST" { respond(&mut s, "405 Method Not Allowed", "{}")?; continue }
        let out = match serde_json::from_slice::<Value>(&body) {
            Ok(Value::Array(a)) => { let v: Vec<Value> = a.iter().filter_map(|m| rpc(m, proxy)).collect(); if v.is_empty() { None } else { Some(Value::Array(v)) } }
            Ok(m) => rpc(&m, proxy),
            Err(_) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}})),
        };
        match out {
            Some(v) => respond(&mut s, "200 OK", &v.to_string())?,
            None => { write!(s, "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n")?; s.flush()? }
        }
    }
}

/// Compare without stopping at the first difference.
fn same(a: &str, b: &str) -> bool { a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0 }

fn rpc(m: &Value, proxy: &EventLoopProxy<Ev>) -> Option<Value> {
    let id = m.get("id")?.clone(); // notifications get no reply
    let p = &m["params"];
    let res: Result<Value, (i64, String)> = match m["method"].as_str().unwrap_or("") {
        "initialize" => Ok(json!({
            "protocolVersion": p["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "crowex", "version": crate::VERSION},
            "instructions": "You are controlling the user's Crowex browser. Call read_page to see a page; its numbered refs are what click and type take. Refs change when the page changes, so read again after acting. Ask the user before buying, sending messages, posting or deleting anything."
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let (tx, rx) = mpsc::channel();
            let call = Call { tool: p["name"].as_str().unwrap_or("").into(), args: p["arguments"].clone(), reply: tx };
            let r = if proxy.send_event(Ev::Agent(call)).is_err() { Err("Crowex is closing".into()) }
                else { rx.recv_timeout(Duration::from_secs(45)).unwrap_or_else(|_| Err("Timed out waiting for the page".into())) };
            Ok(match r {
                Ok(t) => json!({"content": [{"type": "text", "text": t}]}),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            })
        }
        _ => Err((-32601, "Method not found".into())),
    };
    Some(match res {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((c, msg)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": c, "message": msg}}),
    })
}

fn tools() -> Value {
    let tab = json!({"type": "integer", "description": "Tab id from list_tabs. Defaults to the active tab."});
    let t = |name: &str, desc: &str, props: Value, req: &[&str]| json!({"name": name, "description": desc, "inputSchema": {"type": "object", "properties": props, "required": req}});
    json!([
        t("list_tabs", "List open tabs with id, title, address and which one is active.", json!({}), &[]),
        t("open_tab", "Open a new tab with an address or search words and wait for it to load.", json!({"url": {"type": "string"}, "background": {"type": "boolean", "description": "Open without switching to it"}}), &["url"]),
        t("navigate", "Go to an address or search in a tab, or go back, forward or reload. Waits for the page to load.", json!({"url": {"type": "string", "description": "Address, search words, or back / forward / reload"}, "tab": tab}), &["url"]),
        t("switch_tab", "Show a tab.", json!({"tab": tab}), &["tab"]),
        t("close_tab", "Close a tab.", json!({"tab": tab}), &["tab"]),
        t("read_page", "Read the page: title, address, numbered interactive elements (refs) and visible text.", json!({"tab": tab, "max_chars": {"type": "integer", "description": "Text limit, default 20000"}}), &[]),
        t("click", "Click an element by ref from read_page, or by CSS selector.", json!({"ref": {"type": "integer"}, "selector": {"type": "string"}, "tab": tab}), &[]),
        t("type", "Type into a field by ref or CSS selector. Replaces its text unless append is true. submit presses Enter.", json!({"ref": {"type": "integer"}, "selector": {"type": "string"}, "text": {"type": "string"}, "append": {"type": "boolean"}, "submit": {"type": "boolean"}, "tab": tab}), &["text"]),
        t("scroll", "Scroll the page by pixels (positive is down), or bring a ref into view.", json!({"dy": {"type": "integer"}, "ref": {"type": "integer"}, "tab": tab}), &[]),
        t("run_js", "Run JavaScript in the page and return the JSON of its value. Use `return` for the result.", json!({"code": {"type": "string"}, "tab": tab}), &["code"]),
    ])
}

/// Labels every visible control with data-cx="n" and returns a text view of the page.
pub fn read_js(max: usize) -> String {
    format!(r#"(()=>{{document.querySelectorAll('[data-cx]').forEach(e=>e.removeAttribute('data-cx'));let n=0;const out=[];
const vis=e=>{{const r=e.getBoundingClientRect();if(r.width<2||r.height<2)return false;const s=getComputedStyle(e);return s.visibility!=='hidden'&&s.display!=='none'}};
document.querySelectorAll('a[href],button,input:not([type=hidden]),select,textarea,summary,[role=button],[role=link],[role=tab],[role=checkbox],[role=menuitem],[role=option],[contenteditable=""],[contenteditable=true]').forEach(e=>{{if(!vis(e)||n>=500)return;n++;e.setAttribute('data-cx',n);
const tag=e.tagName.toLowerCase(),role=e.getAttribute('role')||(tag==='a'?'link':tag==='input'?'input '+(e.type||'text'):tag);
const name=(e.getAttribute('aria-label')||e.innerText||e.value||e.placeholder||e.title||e.alt||'').trim().replace(/\s+/g,' ').slice(0,80);
out.push('['+n+'] '+role+' "'+name+'"'+(tag==='a'?' -> '+e.href.slice(0,140):'')+(e.checked?' (checked)':'')+(e.disabled?' (disabled)':''))}});
const text=(document.body?document.body.innerText:'').replace(/\n{{3,}}/g,'\n\n').slice(0,{max});
return 'Title: '+document.title+'\nURL: '+location.href+'\nScrolled: '+Math.round(scrollY)+' of '+Math.max(0,document.documentElement.scrollHeight-innerHeight)+' px\n\n## Interactive elements (ref, role, name)\n'+out.join('\n')+'\n\n## Text\n'+text}})()"#)
}

fn target(args: &Value) -> String {
    match (args["ref"].as_u64(), args["selector"].as_str()) {
        (Some(r), _) => format!("document.querySelector('[data-cx=\"{r}\"]')"),
        (None, Some(sel)) => format!("document.querySelector({})", json!(sel)),
        _ => "document.activeElement".into(),
    }
}

pub fn click_js(args: &Value) -> String {
    format!(r#"(()=>{{const e={};if(!e)return 'No such element. Call read_page again, refs change when the page changes.';e.scrollIntoView({{block:'center'}});
const r=e.getBoundingClientRect(),o={{bubbles:true,cancelable:true,view:window,clientX:r.x+r.width/2,clientY:r.y+r.height/2}};
for(const t of ['pointerdown','mousedown','pointerup','mouseup'])e.dispatchEvent(new (t.startsWith('pointer')?PointerEvent:MouseEvent)(t,o));if(e.focus)e.focus();e.click();
return 'Clicked '+e.tagName.toLowerCase()+' "'+(e.innerText||e.value||e.getAttribute('aria-label')||'').trim().slice(0,60)+'"'}})()"#, target(args))
}

pub fn type_js(args: &Value) -> String {
    let text = json!(args["text"].as_str().unwrap_or(""));
    let (append, submit) = (args["append"].as_bool().unwrap_or(false), args["submit"].as_bool().unwrap_or(false));
    format!(r#"(()=>{{const e={};if(!e)return 'No such element. Call read_page again.';e.scrollIntoView({{block:'center'}});e.focus();const t={text};
if(e.tagName==='SELECT'){{const o=[...e.options].find(o=>o.value===t||o.text.trim()===t);if(!o)return 'No option "'+t+'"';e.value=o.value}}
else if(e.isContentEditable){{if(!{append})document.execCommand('selectAll');document.execCommand('insertText',false,t)}}
else{{const d=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),'value');const v=({append}?e.value:'')+t;d&&d.set?d.set.call(e,v):(e.value=v)}}
e.dispatchEvent(new Event('input',{{bubbles:true}}));e.dispatchEvent(new Event('change',{{bubbles:true}}));
if({submit}){{const k={{key:'Enter',code:'Enter',keyCode:13,which:13,bubbles:true,cancelable:true}};const go=e.dispatchEvent(new KeyboardEvent('keydown',k));e.dispatchEvent(new KeyboardEvent('keypress',k));e.dispatchEvent(new KeyboardEvent('keyup',k));
if(go&&e.form){{e.form.requestSubmit?e.form.requestSubmit():e.form.submit()}}}}
return 'Typed into '+e.tagName.toLowerCase()+({submit}?' and pressed Enter':'')}})()"#, target(args))
}

pub fn scroll_js(args: &Value) -> String {
    if args["ref"].is_u64() {
        format!("(()=>{{const e={};if(!e)return 'No such element';e.scrollIntoView({{block:'center'}});return 'Scrolled to it'}})()", target(args))
    } else {
        let dy = args["dy"].as_i64().unwrap_or(600);
        format!("(()=>{{scrollBy(0,{dy});return 'Scrolled to '+Math.round(scrollY)+' of '+Math.max(0,document.documentElement.scrollHeight-innerHeight)+' px'}})()")
    }
}

pub fn run_js(code: &str) -> String {
    format!("(()=>{{try{{const v=(function(){{{code}\n}})();return v===undefined?'(no value)':typeof v==='string'?v:JSON.stringify(v)}}catch(e){{return 'Error: '+e}}}})()")
}

/// Script results arrive as JSON; a returned string arrives JSON-encoded once more on some engines.
pub fn decode(r: &str) -> String {
    match serde_json::from_str::<Value>(r) {
        Ok(Value::String(s)) => s,
        Ok(Value::Null) | Err(_) if r.is_empty() => "(no value)".into(),
        Ok(v) => v.to_string(),
        Err(_) => r.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rpc_basics_and_key_check() {
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
        assert_eq!(decode("\"hi\""), "hi");
        assert_eq!(decode("3"), "3");
        assert_eq!(decode(""), "(no value)");
        assert!(target(&json!({"selector": "a'\"b"})).contains(r#""a'\"b""#));
        let names: Vec<String> = tools().as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        assert!(names.contains(&"read_page".to_string()) && names.contains(&"click".to_string()));
    }
}
