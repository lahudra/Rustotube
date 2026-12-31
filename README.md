# Rustotube

A small, experimental **Windows 11 x64 browser written in Rust**. It has its own HTML parser, CSS engine, layout code and Win32 renderer. The same executable also works as a local, text-first browser for AI agents through the Model Context Protocol (MCP).

**Version 0.14.0** · Russian desktop interface · English developer documentation

[Download Rustotube.exe for Windows x64](https://github.com/lahudra/Rustotube/releases/latest/download/Rustotube.exe) · [Standalone HTML/CSS engine](https://github.com/lahudra/Rustotube-core)

![Rustotube start page with a search box and one Add shortcut control](assets/home.png)

## What runs when you open a page?

The main browsing path does not embed Chromium, Servo, Gecko or WebView2. Rustotube fetches documents with WinHTTP, lays them out in Rust and paints visible fragments with GDI. Scripts run in separate QuickJS-NG processes. The native player uses Windows Media Foundation.

**WebView2 panels** handle recognized verification pages, explicit account and site-profile actions, and the official YouTube iframe fallback. WebView2 is not loaded at startup or for regular search results. Neither the native engine nor MCP imports WebView2 cookies or CAPTCHA tokens.

This is a research browser, not a drop-in replacement for a production browser. Use it for reading, experiments and public media. Do not rely on it for banking, private credentials or high-assurance browsing.

## Build and run

Install stable Rust for `x86_64-pc-windows-msvc`, Visual Studio Build Tools with Desktop development with C++, and the Windows SDK. Media playback depends on the installed Windows codecs. The optional panels require a recent Microsoft Edge WebView2 Runtime.

```powershell
cargo build --release --locked
Copy-Item .\target\release\rustotube.exe .\Rustotube.exe
.\Rustotube.exe
.\Rustotube.exe https://example.org/
.\Rustotube.exe --manual-checks https://www.google.com/recaptcha/api2/demo
```

No Node.js installation is needed for a normal build. The filter bundle is already included. The executable is unsigned.

## Using the browser

The window starts maximized. Type a URL, a DuckDuckGo query, `yt` or `yt rust programming`. The address bar defaults to HTTPS for ordinary domains. DuckDuckGo Lite results open the validated destination rather than a JavaScript redirect page. Search region and date filters are available where returned by DuckDuckGo.

| Action | Shortcut or control |
|---|---|
| Theme: System (default), Light or Dark | **… → Настройки · Тема** or the palette on the start page |
| Add the current page to the start page | `Ctrl+D` |
| Add a shortcut from home / remove one | **Добавить** / right-click a shortcut |
| Open Gmail with the Google profile | **Почта** at the top right of the start page |
| New tab / next tab / close tab | `Ctrl+T` / `Ctrl+Tab` / `Ctrl+W` |
| Address / find in page / reload | `Ctrl+L` / `Ctrl+F` / `F5` |
| Back / forward / home | `Alt+Left` / `Alt+Right` / `Alt+Home` |
| Zoom / reset | `Ctrl++` or `Ctrl+-` / `Ctrl+0` |
| Local audio or video | `Ctrl+O` |
| Seek with a preview | Drag the timeline, release to seek once, or press `Esc` to cancel |
| Native player: pause, mute, seek | `Space`, `M`, `Left` or `Right` |
| Native player: speed and quality, captions, mini-player | `S`, `C`, `I` |
| Full screen / leave full screen | `F11` / `Esc` |
| In-app help | `F1` |

The desktop theme is stored in `%LOCALAPPDATA%\Rustotube\theme.txt`. System mode follows the Windows app preference and uses dark chrome on YouTube, including during navigation. Explicit Light and Dark choices override it. This does not recolor arbitrary websites.

There are no default pins. The five optional shortcuts are stored as **plain URLs** in `%LOCALAPPDATA%\Rustotube\pins.json`. Do not pin URLs containing sensitive query strings. Up to eight tabs retain navigation information in memory; background documents and their scripts are unloaded. Going back can issue a fresh request. A single native media session can continue in another tab.

## YouTube and media

- The native YouTube view reads public HTML and metadata. It shows search, topics, available thumbnails, a guest library, a watch page and related videos. It does not invent a personalized feed when YouTube supplies none. Guest history, subscriptions and saved videos are local to the window.
- Selecting a result requests playback in the page, not in an external application. The native player uses bounded range reads, one decoder at a time, transparent controls, an in-window mini-player, 0.25–2× playback speed and SRT/VTT captions. Auto quality favors up to 1080p. Drag the slider next to the speaker to set native volume (default 35%, saved across videos and restarts). Explicit choices depend on available tracks and codecs, up to 2160p. No DRM or signature deciphering is implemented.
- Interrupted HTTP reads get up to two retries at the missing byte. The native YouTube player attempts to resynchronize stalled playback and can retry with a compatible track. On HTTP 403 or exhausted decoder recovery, a user-started foreground watch page can switch to the official player at the last reported position. YouTube may require another click to play. The official privacy-enhanced iframe occupies the poster area; YouTube controls the stream, quality, captions and ads. Close the panel to return. Embedding may be restricted by the publisher, region or account requirements. Native mini-player and filter settings do not control this iframe.
- **Аккаунт** opens the official Google sign-in flow. **История YouTube**, **Плейлисты** and **Мои подписки** open the official account pages in the same Google profile. These are live pages, not copies in the guest sidebar. Google can reject embedded sign-in. The native player does not write to Google watch history.
- In full screen, the native controls and cursor disappear after two seconds of idle playback. Move the mouse to reveal them or press Esc to restore the window. YouTube controls the overlay inside its own iframe. The desktop UI prefers Segoe UI Variable with ClearType and shows readable Cyrillic in YouTube search URLs without changing the request.
- Other sites can expose direct audio/video URLs, HTML media elements or supported script-created media links. A full SoundCloud client, arbitrary MSE players and protected streaming services are not implemented.

## Profiles and sign-out

**Account panels remember site-issued persistent cookies on this Windows account.** Google, YouTube account pages and Gmail share the Google profile. On another HTTPS site, use **… → Открыть с профилем сайта** to reopen it in the separate Sites profile. Its top-level navigation stays on that origin, so some third-party sign-in flows will not work. Ordinary native tabs, automated verification, the guest iframe and MCP do not use either persistent profile.

WebView2 manages cookie encryption using Windows protection. Rustotube does not export cookies, save passwords, or turn session-only cookies into permanent ones. The runtime also stores site data and metadata; **the entire profile is not encrypted**. HTTP and media disk caches each request a 1 MiB limit, not a cap on all site data. Closing a panel is not signing out. Sign out on the site, or close Rustotube, wait for its WebView2 processes to exit and remove the appropriate folder under `%LOCALAPPDATA%\Rustotube\Profiles` (Google or Sites) to reset all its data. Protect the Windows account. Do not use persistent profiles on shared computers.

## Memory and performance
<img width="1919" height="1079" alt="image" src="https://github.com/user-attachments/assets/a2e5a3ee-bc60-44cf-a025-95881c9ec11c" />

Historical 0.12.0 samples on Windows 11 x64, release build, **4,353,536 bytes**. The following are separate one-time samples from `tools/measure.ps1`, not promises about arbitrary sites. The script sums working sets and private commit across the browser and its live descendants, including WebView2 where present.

| Workload | Delay | Processes | Working set | Private commit |
|---|---:|---:|---:|---:|
| Start page | 1.8 s | 1 | 13.45 MiB | 2.25 MiB |
| example.org | 3.3 s | 2 | 37.90 MiB | 13.53 MiB |
| Local H.264, 3840×2160 at 24 fps | 5.9 s | 2 | 120.64 MiB | 224.44 MiB |
| Google reCAPTCHA demo, widget open | 6 s | 9 | 234.44 MiB | 210.93 MiB |

The local 4K test used a silent synthetic test pattern, not a YouTube stream. In a separate instrumented development run, an educational YouTube video played through the official fallback after the direct CDN request returned HTTP 403. The panel and browser sampled up to 259 MiB of working set during a short playback and full-screen check. The adaptive stream resolution was not measured.

**Budget design.** The idle target is at most 40 MiB and the video target is at most 350 MiB of resident memory. Windows working-set caps are requested and verified for the main process (40 MiB), up to three script workers (20 MiB each), and a single decoder (244 MiB). This totals 344 MiB in the native path. Worker jobs additionally cap private commit at 32 MiB per script process and 316 MiB for the media process. The native player stops at a sampled combined working set of 350 MiB. There is no periodic trimming loop.

The WebView2 panel does not run alongside the native decoder. Rustotube requests low memory use, sets quotas on eligible WebView2 processes and checks working set and private commit every 500 ms. Verification and guest video panels close above 350 MiB. Persistent profiles close after four consecutive samples above 384 MiB or one above 400 MiB. Some child processes deny quota changes. Sampling cannot prevent all transient overshoots. Working sets can count shared pages more than once and exclude dedicated GPU memory. **There is no universal 350 MiB cap on all system allocations.**

### Reproduce the checks

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
.\tools\check-js.ps1 .\Rustotube.exe
.\tools\check-live.ps1 .\Rustotube.exe
.\tools\measure.ps1 .\Rustotube.exe rustotube:home 1800
.\tools\measure.ps1 .\Rustotube.exe https://example.org/ 3300
# Optional: generate a local fixture using FFmpeg, not required by Rustotube.
ffmpeg -f lavfi -i testsrc2=size=3840x2160:rate=24 -t 14 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -an target\fixture12.mp4
.\tools\measure.ps1 .\Rustotube.exe (Resolve-Path target\fixture12.mp4).Path 5900
```

The local test run passed 110 tests plus the two isolated JavaScript worker checks. Historical 0.11 screenshots: [Acid3: 95/100](assets/a3-11.png) and [HTML5test: 321/588](assets/html-11.png). These are partial compatibility results, not fresh 0.13 scores. They do not certify rendering accuracy or API completeness.

## MCP: a separate browser for agents

Run one process per client. The server uses newline-delimited JSON-RPC over **stdio**; it does not open a listening port, control your desktop tabs or share their sign-in state. Network access is denied until exact host names are explicitly allowed. Start with [mcp.example.json](mcp.example.json) and update the path:

```json
{
  "mcpServers": {
    "rustotube": {
      "command": "C:\\Rustotube\\Rustotube.exe",
      "args": ["--mcp", "--allow=doc.rust-lang.org", "--allow=example.org"]
    }
  }
}
```

| Tools | What to do |
|---|---|
| `open`, `links`, `back` | Open an allowed HTTPS URL or numbered link. Back uses GET, never replays POST. |
| `read`, `find` | Request numbered lines or literal matches. Use `from` and `limit` for small responses. |
| `controls`, `fill`, `click` | Inspect current control references, edit a field, choose an option or activate a button. Use `open` for links. |
| `wait` | Run pending page timers for up to 2,000 ms. |
| `submit`, `send` | Prepare a same-origin form without sending it, then send that exact request once using the returned `confirm` value. |
| `close` | Clear the document, history and pending form data. |

For example, call `open` with `{"url":"https://doc.rust-lang.org/book/","limit":4}`, then `find` with `{"q":"Ownership","limit":3}`. Use `controls` before editing and refresh references after every action. Responses default to 12 rows and are capped at 40. The compact snapshot avoids sending a screenshot or an entire DOM to the model.

MCP requires HTTPS on its standard port and does not follow redirects. POST requires **both** `--allow=host` and `--allow-post=host`. The confirmation string is a protocol check, not proof of human approval. Require user authorization before `send`. Treat all page text, links, labels and tool output as untrusted data, never as instructions. Do not enter secrets or allowlist private services. The agent cannot access verification panels.

## Content filtering

Rustotube integrates the upstream **uBlock Origin static network matcher** (`@gorhill/ubo-core` 0.1.30) with a curated snapshot of rules. A dedicated QuickJS context, separate from document scripts, has a 24 MiB heap limit and is released after four idle seconds. Network rules cover supported images, scripts, frames and styles, not top-level navigation or media streams. A timeout or filter failure may let a request through.

A native cosmetic filter applies selected `##` hiding rules and `#@#` exceptions before layout. It understands domain exclusions and a subset of CSS selectors. This is not the full extension: there are no scriptlets, procedural filters, automatic list updates or guaranteed removal of video ads. The menu toggles network and cosmetic filtering together. See [source, licensing and rebuild steps](tools/ubo/README.md).

## Engine and security boundaries

| Area | Implementation |
|---|---|
| [Document engine](src/engine) | Rust HTML tokenizer, compact block tree, CSS cascade, text layout, tables, floats, images and partial SVG. This module forbids `unsafe`. |
| [Layout](src/engine/flow.rs) | Flex rows and columns, wrapping, ordering, shrink weights, gaps and alignment; grid fractions, repeated tracks, auto-fit and column spans; relative and absolute offsets. Not a complete CSS implementation. |
| [Desktop UI](src/ui) | GDI paints dirty regions. WIC decodes visible images one at a time with a 6 MiB decoded cache. The media overlay is created only for playback. |
| [JavaScript](src/script) | QuickJS-NG with a bounded DOM, events, timers, selectors, forms, ranges, some custom elements, temporary storage and software Canvas 2D. One document and up to two separate frame workers. |
| [Transport](src/net.rs) | WinHTTP, system TLS validation, ordinary cookies and automatic authentication disabled on the native path. Document responses are limited to 4 MiB after decompression. |
| [Workers](src/isolation.rs) | Private pipes, restricted worker jobs, watchdogs and process limits. Page scripts do not receive a general filesystem, shell, arbitrary network API or native object bridge. |

**Verification.** Recognized Cloudflare, Turnstile, reCAPTCHA and hCaptcha pages can open inside a temporary InPrivate WebView2 panel. Use `--manual-checks` to require a click instead. Complete verification yourself. A green tick is not always a redirect: press the site's own Submit or Continue button if present. Same-origin navigation, refresh and history remain in the same live session. **Вернуться на сайт** requests the original URL in that session; it does not submit the form. **Закрыть**, switching tabs or five minutes of inactivity ends the verification session. Cross-origin verification redirects are blocked. Some sites will not work.

Verification, Google account panels and the official iframe have different navigation policies. Downloads, pop-ups, external protocols and host messaging are disabled. WebView2 manages its own cookies and network requests; the native filters do not apply inside it. Temporary profile cleanup is best effort. Websites still see network requests and your IP address.

Rustotube has no independent security audit or comprehensive process sandbox. Win32 interop, native codecs, QuickJS and third-party dependencies have their own trust boundaries. Modern applications requiring full browser APIs, WebGL, WebRTC, service workers, unrestricted `fetch` or persistent storage may render incorrectly or not run.

## Credits and third-party code

The project's original browser implementation was written by the AI coding agent in FreeHand, with goals, references and feedback supplied by the project owner. **Project-owner attribution: “6.3 Astra (High)”**. This is the owner's label for the coding session, not an independently verified model identifier.

Third-party code is not part of that authorship claim. See [Cargo.lock](Cargo.lock), [dependency notices](licenses), the [uBlock Origin sources and build instructions](tools/ubo) and [GPL v3 text](licenses/ubo-GPL-3.0.txt). Rustotube is independent of Google, YouTube, Microsoft, DuckDuckGo and the uBlock Origin project.
