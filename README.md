# Crowex

A calm, private browser for Windows and Linux, written in Rust.

- **Blocks ads, trackers and cookie banners** — 135k known ad and tracking domains, 13k element-hiding rules, automatic "reject all" on cookie banners, video-ad skipping, Global Privacy Control.
- **DuckDuckGo by default**, with ads turned off in the results. Switch to Startpage, Brave, Google, Bing or your own engine.
- **AI side panel** — Claude, ChatGPT or Codex next to any page. *Send page* drops the page's title, address and your selection into the prompt.
- **Everything is customizable** — colors, presets, mirror shine, glow, corner roundness, fonts, interface size, sidebar, spacing, animation speed, shortcuts, privacy level per site.
- **Tabs on the side or on top** — a vertical sidebar or a classic tab strip, switchable any time.
- **Colors that tell you something** — yellow: a reminder you set is due; red: the page isn't secure; green: a site sent a notification; blue: a tab opened in the background you haven't looked at.
- **Claude can use Crowex** — turn on *Settings → AI and Claude → Claude control* and add Crowex to Claude Code or Claude Desktop (MCP, local only, key required). Claude can list and open tabs, read pages, click, type, scroll and run scripts; a purple sign with a Stop button shows while it works.
- **Wallpapers and clear glass** — five original colorful wallpapers (or none) behind a see-through sidebar and toolbar, eight light and dark themes, macOS-style window controls and 60 fps animations.

## Install

Download from [Releases](https://github.com/oi3h/crowex/releases/latest):

| System | File |
|---|---|
| Windows 10/11 (x64) | `Crowex-Setup.exe` — run it and press **Install**, or **Try it first** to run without installing |
| Debian / Ubuntu | `crowex_amd64.deb` |
| Other Linux | `Crowex-linux-x64.tar.gz` (needs WebKitGTK 4.1) |

Windows uses the built-in WebView2 runtime. Linux uses WebKitGTK.

Uninstall on Windows from *Settings → Apps*; on Linux from the app menu's *Uninstall* action or `crowex --uninstall`.

## Shortcuts

| | |
|---|---|
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | New, close, reopen tab |
| Ctrl+L | Address bar |
| Ctrl+Tab, Ctrl+1–9 | Switch tabs |
| Ctrl+F | Find in page |
| Ctrl+B | Collapse sidebar |
| Ctrl+Shift+A | AI panel |
| Ctrl+, | Settings |
| Ctrl+click or middle-click a link | Open in a background tab (blue) |
| Ctrl+ +/−/0 | Zoom |

## Build

```sh
# Linux
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev
cargo build --release
# Windows
cargo build --release
```

Data lives in `%LOCALAPPDATA%\Crowex` or `~/.local/share/crowex`.

Licensed MIT. Bundled filter lists and fonts keep their own licenses — see [NOTICE](NOTICE).
