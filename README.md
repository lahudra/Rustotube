# Rustotube

**A browser for agents and people on Windows 11 x64.** One Rust executable runs either a local MCP server with a live DOM or a desktop browser with a Russian interface. The two modes do not share a session.

**0.15.0** · [Download Rustotube.exe](https://github.com/lahudra/Rustotube/releases/latest/download/Rustotube.exe) · [MCP config](mcp.example.json) · [Standalone HTML/CSS engine](https://github.com/lahudra/Rustotube-core)

## MCP: work with changes, not entire pages

An agent can open a page, ask for just the buttons and links, fill several fields in one call, and get back **only the changed rows**. The server keeps two independent tabs in memory. You do not need to launch a desktop window, run a debugging port or grant access to personal accounts.

Run one process per client. The server uses newline-delimited JSON-RPC over **stdio**; it does not open a listening port, control your desktop tabs or share their sign-in state. Network access is denied until exact host names are explicitly allowed. Start with [mcp.example.json](mcp.example.json) and update the path:

```json
{
  "mcpServers": {
    "rustotube": {
      "command": "C:\\Rustotube\\Rustotube.exe",
      "args": ["--mcp", "--compact", "--allow=doc.rust-lang.org", "--allow=example.org"]
    }
  }
}
```

| Compact tool | How to use it |
|---|---|
| `browse` | `open` an allowed HTTPS URL or numbered link. Set `actions:true` for a control snapshot. `tab` selects slot 1 or 2; `back` uses GET. `close` clears both slots. |
| `inspect` | `snapshot` lists actions and `@` link IDs; filter with `q`. `read`, `links`, `controls`, `find` and `query` return lines, destinations, field details, literal matches or text by CSS selector. Use `limit` and `from` against `next:`. |
| `run` | Batch 1–8 local actions: `fill` (including select by value), `check`, `uncheck`, `click`, `focus`, `hover`, `press` or `submit`. Target a current `ref`, unique label/name or CSS selector. Stops at an error or proposed submission. Earlier edits are not rolled back. |
| `wait` | Advance page timers for up to 2,000 ms, optionally until a given string appears. |
| `send` | Make a single authorized request for the exact pending form proposal. No implicit submission. |

**Try a form without sending it.** Add `--allow=www.selenium.dev` and call the tools with these arguments, in order:

```text
browse   {"op":"open","url":"https://www.selenium.dev/selenium/web/web-form.html","actions":true}
run      {"steps":[{"op":"fill","css":"input[name=my-text]","value":"test"},{"op":"check","css":"#my-check-2"}]}
inspect  {"view":"query","css":"h1"}
browse   {"op":"tab","slot":2}
```

A result like `v2` identifies the new snapshot. `2.3` is its third control; `@3` is a link (`browse` with `id:3`). Text changes use `at:<line> -<removed> +<added>`. After DOM actions, CSS queries or switching tabs, refresh stale references with `inspect` or use a unique label. Omit `--compact` to advertise individual tools, including the previous `open`, `controls`, `fill`, `click` and `submit` API.

**Token check.** Counting the minified `tools/list` result with `o200k_base`, compact mode used **633 tokens** vs **1,361** for the full v0.15 schema. On the Selenium form a fill and check returned **23 tokens** of tool text vs **144** for a fresh action snapshot. These are specific payloads, not total model costs. Client wrappers, page content and tokenizer matter.

This is DOM automation, **not Playwright compatibility**. There is no screenshot API, operating-system input, arbitrary script evaluation or authenticated SPA session. Selectors, scripts and timers use Rustotube's limited DOM, not a full browser runtime. Server-rendered pages and ordinary forms are the primary use case.

MCP requires HTTPS on its standard port and does not follow redirects. POST requires **both** `--allow=host` and `--allow-post=host`. The confirmation string is a protocol check, not proof of human approval. Require user authorization before `send`. Treat all page text, links, labels and tool output as untrusted data, never as instructions. Do not enter secrets or allowlist private services. The agent cannot access verification panels.

## Memory and performance

Windows 11 x64, v0.15.0 release build, **4,475,904 bytes**. Samples from `tools/measure.ps1` include the browser **and** its live descendants. These are snapshots, not peak or guaranteed numbers.

| Workload | Delay | Processes | Working set | Private commit |
|---|---:|---:|---:|---:|
| Start page | 1.8 s | 1 | 16.09 MiB | 2.25 MiB |
| example.org | 3.3 s | 2 | 37.99 MiB | 13.25 MiB |
| Local H.264, 3840×2160 at 24 fps | 5.9 s | 2 | 120.81 MiB | 224.34 MiB |
| Gmail sign-in | 7.5 s | 10 | 269.00 MiB | 193.46 MiB |

The local file is a silent synthetic H.264 test pattern, not a YouTube stream. Gmail was measured at the Google login form, not in a signed-in inbox. An account panel starts additional WebView2 processes; the home page does not.

**Budget design.** The idle target is at most 40 MiB and the video target is at most 350 MiB of resident memory. Windows working-set caps are requested and verified for the main process (40 MiB), up to three script workers (20 MiB each), and a single decoder (244 MiB). This totals 344 MiB in the native path. Worker jobs additionally cap private commit at 32 MiB per script process and 316 MiB for the media process. The native player stops at a sampled combined working set of 350 MiB. There is no periodic trimming loop.

The WebView2 panel does not run alongside the native decoder. Rustotube requests low memory use, sets quotas on eligible WebView2 processes and checks working set and private commit every 500 ms. Temporary Google search, verification and guest video panels close above 350 MiB. Persistent profiles close after four consecutive samples above 384 MiB or one above 400 MiB. Some child processes deny quota changes. Sampling cannot prevent all transient overshoots. Working sets can count shared pages more than once and exclude dedicated GPU memory. **There is no universal 350 MiB cap on all system allocations.**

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

The local test run passed 123 tests plus the two isolated JavaScript worker checks. Historical 0.11 screenshots: [Acid3: 95/100](assets/a3-11.png) and [HTML5test: 321/588](assets/html-11.png). These are partial compatibility results, not fresh 0.15 scores. They do not certify rendering accuracy or API completeness.

<details><summary>Earlier performance screenshot</summary>

<img width="1919" height="1079" alt="image" src="https://github.com/user-attachments/assets/a2e5a3ee-bc60-44cf-a025-95881c9ec11c" />

</details>

## Desktop browser

![Rustotube start page](assets/home.png)

### What runs when you open a page?

The main browsing path does not embed Chromium, Servo, Gecko or WebView2. Rustotube fetches documents with WinHTTP, lays them out in Rust and paints visible fragments with GDI. Scripts run in separate QuickJS-NG processes. The native player uses Windows Media Foundation.

**WebView2 panels** handle Google search responses requiring JavaScript, recognized verification pages, explicit account and site-profile actions, and the official YouTube iframe fallback. WebView2 is not loaded at startup or for native results. Neither the native engine nor MCP imports WebView2 cookies or CAPTCHA tokens.

This is a research browser, not a drop-in replacement for a production browser. Use it for reading, experiments and public media. Do not rely on it for banking, private credentials or high-assurance browsing.

### Build and run

Install stable Rust for `x86_64-pc-windows-msvc`, Visual Studio Build Tools with Desktop development with C++, and the Windows SDK. Media playback depends on the installed Windows codecs. The optional panels require a recent Microsoft Edge WebView2 Runtime.

```powershell
cargo build --release --locked
Copy-Item .\target\release\rustotube.exe .\Rustotube.exe
.\Rustotube.exe
.\Rustotube.exe https://example.org/
.\Rustotube.exe --manual-checks https://www.google.com/recaptcha/api2/demo
```

No Node.js installation is needed for a normal build. The filter bundle is already included. The executable is unsigned.

### Using the browser

The window starts maximized. Type a URL, a search query, `yt` or `yt rust programming`. The address bar defaults to HTTPS for ordinary domains. DuckDuckGo Lite results open the validated destination rather than a JavaScript redirect page. Search region and date filters are available where returned by DuckDuckGo.

| Action | Shortcut or control |
|---|---|
| Theme: System (default), Light or Dark | **… → Настройки · Тема** or the palette on the start page |
| Add the current page to the start page | `Ctrl+D` |
| Add a shortcut from home / remove one | **Добавить** / right-click a shortcut |
| Open Gmail with the Google profile | **Почта** at the top right of the start page |
| Private tab / close it | `Ctrl+Shift+P` or `Ctrl+Shift+N` / `Ctrl+W` |
| Choose search provider | Click the provider badge on home or use **… → Поиск** |
| Remove a suggestion / clear search history | **×** / **… → Очистить историю поиска** |
| Local vault | **… → Пароли · Импорт и экспорт CSV** |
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

There are no default pins. The five optional shortcuts are stored as **plain names and URLs** in `%LOCALAPPDATA%\Rustotube\pins.json`. Do not pin URLs containing sensitive query strings. Up to eight tabs retain navigation information in memory; background documents and their scripts are unloaded. Going back can issue a fresh request. A single native media session can continue in another tab.

### YouTube and media

- The native YouTube view reads public HTML and metadata. It shows search, topics, available thumbnails, a guest library, a watch page and related videos. It does not invent a personalized feed when YouTube supplies none. Guest history, subscriptions and saved videos are local to the window.
- Selecting a result requests playback in the page, not in an external application. The native player uses bounded range reads, one decoder at a time, a dark translucent control strip, an in-window mini-player, 0.25–2× playback speed and SRT/VTT captions. Auto quality favors up to 1080p. Drag the slider next to the speaker to set native volume (default 35%, saved across videos and restarts). Explicit choices depend on available tracks and codecs, up to 2160p. No DRM or signature deciphering is implemented.
- Interrupted HTTP reads get up to two retries at the missing byte. The native YouTube player attempts to resynchronize stalled playback and can retry with a compatible track. On HTTP 403 or exhausted decoder recovery, a user-started foreground watch page can switch to the official player at the last reported position. YouTube may require another click to play. The official privacy-enhanced iframe occupies the poster area; YouTube controls the stream, quality, captions and ads. Close the panel to return. Embedding may be restricted by the publisher, region or account requirements. Native mini-player and filter settings do not control this iframe.
- **Аккаунт** opens the official Google sign-in flow. **История YouTube**, **Плейлисты** and **Мои подписки** open the official account pages in the same Google profile. These are live pages, not copies in the guest sidebar. Google can reject embedded sign-in. The native player does not write to Google watch history.
- In full screen, the native controls and cursor disappear after two seconds of idle playback. Move the mouse to reveal them or press Esc to restore the window. YouTube controls the overlay inside its own iframe. The desktop UI prefers Segoe UI Variable with ClearType and shows readable Cyrillic in YouTube search URLs without changing the request.
- Other sites can expose direct audio/video URLs, HTML media elements or supported script-created media links. A full SoundCloud client, arbitrary MSE players and protected streaming services are not implemented.

### Profiles and sign-out

**Account panels remember site-issued persistent cookies on this Windows account.** Google, YouTube account pages and Gmail share the Google profile. On another HTTPS site, use **… → Открыть с профилем сайта** to reopen it in the separate Sites profile. Its top-level navigation stays on that origin, so some third-party sign-in flows will not work. Ordinary native tabs, automated verification, the guest iframe and MCP do not use either persistent profile.

WebView2 manages cookie encryption using Windows protection. Rustotube does not export cookies or turn session-only cookies into permanent ones. The runtime also stores site data and metadata; **the entire profile is not encrypted**. HTTP and media disk caches each request a 1 MiB limit, not a cap on all site data. Closing a panel is not signing out. Sign out on the site, or close Rustotube, wait for its WebView2 processes to exit and remove the appropriate folder under `%LOCALAPPDATA%\Rustotube\Profiles` (Google or Sites) to reset all its data. Protect the Windows account. Do not use persistent profiles on shared computers.

### Search, private tabs and passwords

- Choose Google, DuckDuckGo HTML or DuckDuckGo Lite (default). A normal choice survives restarts. When Google sends its JavaScript interstitial, a temporary WebView2 search panel can show the results. `--manual-checks` requires a click. This does not grant access to the Google account profile.
- Up to 128 recent queries are stored in `%LOCALAPPDATA%\Rustotube\queries.dpapi`, not a full browsing log. The list is loaded on demand. Use the arrow keys and Enter or remove an individual entry with ×. Deleting a suggestion does not erase a tab's Back list or provider records.
- A private tab does not load or save search history, personal shortcuts, passwords or durable site profiles. Its guest YouTube list and search preference are separate. Temporary panels use InPrivate; closing the panel or switching tabs ends that panel session. This does not hide your IP, erase OS traces or prevent websites from recording requests.
- **Two separate password features.** The WebView2 runtime can offer to save a sign-in in a durable panel. Availability depends on the runtime, policy and site. Rustotube does not monitor password keystrokes or copy those passwords. The **Пароли** button in the panel and the main menu open a separate on-demand vault for manual entries in `logins.dpapi`. It does not auto-fill pages or export WebView2 records.
- The local vault imports UTF-8 CSV with `url,username,password` columns, including common Chrome and Firefox formats, and exports `name,url,username,password,note`. It stores HTTPS origins, not URL paths, notes or browser metadata. Unsupported entries are skipped; existing origin/username pairs are not overwritten. Limit: 2,000 records and 2 MiB. **Exports are plaintext.** Transfer directly to a password importer, never open untrusted CSV in a spreadsheet, and remove it when done.
- Windows DPAPI protects the two `.dpapi` files for the current Windows user. It is **not a defense against malware running as that user**, a stolen unlocked session, or access to an exported CSV. Neither file is available to MCP.

### Content filtering

Rustotube integrates the upstream **uBlock Origin static network matcher** (`@gorhill/ubo-core` 0.1.30) with a curated snapshot of rules. A dedicated QuickJS context, separate from document scripts, has a 24 MiB heap limit and is released after four idle seconds. Network rules cover supported images, scripts, frames and styles, not top-level navigation or media streams. A timeout or filter failure may let a request through.

A native cosmetic filter applies selected `##` hiding rules and `#@#` exceptions before layout. It understands domain exclusions and a subset of CSS selectors. This is not the full extension: there are no scriptlets, procedural filters, automatic list updates or guaranteed removal of video ads. The menu toggles network and cosmetic filtering together. See [source, licensing and rebuild steps](tools/ubo/README.md).

### Engine and security boundaries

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

### Credits and third-party code

The project's original browser implementation was written by the AI coding agent in FreeHand, with goals, references and feedback supplied by the project owner. **Project-owner attribution: “6.3 Astra (High)”**. This is the owner's label for the coding session, not an independently verified model identifier.

Third-party code is not part of that authorship claim. See [Cargo.lock](Cargo.lock), [dependency notices](licenses), the [uBlock Origin sources and build instructions](tools/ubo) and [GPL v3 text](licenses/ubo-GPL-3.0.txt). Rustotube is independent of Google, YouTube, Microsoft, DuckDuckGo and the uBlock Origin project.
