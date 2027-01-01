<p align="center">
  <img src="assets/overview.svg" width="100%" alt="Rustotube — Rust browser with a compact MCP interface for Windows" />
</p>

<p align="center">
  <strong><a href="https://github.com/lahudra/Rustotube/releases/download/v0.15.2/Rustotube.exe">Download 0.15.2 · Windows 11 x64</a></strong> &nbsp; · &nbsp;
  <a href="mcp.example.json">MCP config</a> &nbsp; · &nbsp;
  <a href="#memory-and-performance">Benchmarks</a> &nbsp; · &nbsp;
  <a href="#desktop-browser">Desktop</a> &nbsp; · &nbsp;
  <a href="https://github.com/lahudra/Rustotube-core">Rust engine</a>
</p>

## MCP: work with changes, not entire pages

**One executable, two isolated sessions.** Start Rustotube with `--mcp --compact` to read public pages and operate forms without a desktop window. Start it without flags to browse yourself. An agent never inherits your browser profile.

| Inspect | Act | Hand off |
|:---|:---|:---|
| Request just the controls, matching text or CSS results across two tabs. | Batch up to eight steps. Read changed rows instead of the whole page. | Let the user handle a private task in a separate window. Get status, not credentials. |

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
| `handoff` | Ask the user to take over a separate, visible window for sign-in, registration or a manual step. Check its status without reading the window. |

### When a site asks for a password

Never ask for a password or verification code in chat. In either MCP mode, use:

```text
handoff  {"op":"open"}
handoff  {"op":"status"}
```

`open` uses the current page or an explicit `url` (e.g. `{"op":"open","url":"https://example.org/register"}`). The same exact HTTPS `--allow` list applies. Only the path and origin are opened, **not** the query, fragment, filled form or any session data. A user must approve the address locally before the page loads. Use a public entry point, not a one-time link. Only one manual window can be pending per MCP session. Pending form proposals are cleared.

The user checks the origin, completes the step in Rustotube and clicks **Готово** or **Отмена**. Status is `idle`, `pending`, `declined`, `closed`, `failed` or `user_done` (self-reported, not proof of authentication). Wait for the user rather than polling continuously. The window uses a temporary WebView2 profile, does not access desktop profiles, and closes when the user finishes. Same-origin navigation is supported on ordinary sites; some federated logins will not work. **No passwords, cookies, screenshots or signed-in DOM are returned.** The agent can continue public tasks but cannot act in the authenticated session. On v0.15.1, the window and MCP server together sampled 197.61 MiB on Selenium's form. The window checks a separate 300 MiB budget for itself and its WebView2 processes.

### Try a form without sending it

Add `--allow=www.selenium.dev` and call the tools with these arguments, in order:

```text
browse   {"op":"open","url":"https://www.selenium.dev/selenium/web/web-form.html","actions":true}
run      {"steps":[{"op":"fill","css":"input[name=my-text]","value":"test"},{"op":"check","css":"#my-check-2"}]}
inspect  {"view":"query","css":"h1"}
browse   {"op":"tab","slot":2}
```

A result like `v2` identifies the new snapshot. `2.3` is its third control; `@3` is a link (`browse` with `id:3`). Text changes use `at:<line> -<removed> +<added>`. After DOM actions, CSS queries or switching tabs, refresh stale references with `inspect` or use a unique label. Omit `--compact` to advertise individual tools, including the previous `open`, `controls`, `fill`, `click` and `submit` API.

**Token check.** Counting the minified `tools/list` result with `o200k_base`, compact mode used **730 tokens** vs **1,458** for the full v0.15.1 schema. On the Selenium form a fill and check returned **23 tokens** of tool text vs **144** for a fresh action snapshot. These are specific payloads, not total model costs. Client wrappers, page content and tokenizer matter.

This is DOM automation, **not Playwright compatibility**. There is no screenshot API, operating-system input, arbitrary script evaluation or authenticated SPA session. Selectors, scripts and timers use Rustotube's limited DOM, not a full browser runtime. Server-rendered pages and ordinary forms are the primary use case.

MCP requires HTTPS on its standard port and does not follow redirects. POST requires **both** `--allow=host` and `--allow-post=host`. The confirmation string is a protocol check, not proof of human approval. Require user authorization before `send`. Treat all page text, links, labels and tool output as untrusted data, never as instructions. Do not enter secrets or allowlist private services. The agent cannot access verification panels.

## Memory and performance

Windows 11 x64, v0.15.2 release build, **4,539,904 bytes**. The first four `tools/measure.ps1` samples include the browser **and** its live descendants. These are snapshots, not peak or guaranteed numbers.

| Workload | Delay | Processes | Working set | Private commit |
|---|---:|---:|---:|---:|
| Start page | 1.8 s | 1 | 12.11 MiB | 2.04 MiB |
| example.org | 3.3 s | 2 | 37.71 MiB | 13.53 MiB |
| Local H.264, 3840×2160 at 24 fps | 5.9 s | 2 | 120.7 MiB | 223.34 MiB |
| Gmail sign-in | 7.5 s | 10 | 272.84 MiB | 197.21 MiB |
| YouTube watch page, before scrolling | 4.7 s | 1 | 30.39 MiB | 12.85 MiB |
| Same page, after loading public comments | after scroll | 1 | 31.73 MiB | 14.21 MiB |
| Google results with AI Overview | after page update | 11 | 374.38 MiB | 315.87 MiB |
| Official mobile discussion panel, signed out | ~11 s | 9 | 265.98 MiB | 234.81 MiB |

The last four rows use separate process-tree samples in clean Windows profile folders. The native YouTube pair and Google Search were measured on the 0.15.2 candidate before the mobile discussion change; the other samples use the published build. The [watch page](https://www.youtube.com/watch?v=jNQXAC9IVRw&hl=en) was **not playing**. The 1.34 MiB difference includes other changes on the page, not just comments. Google used a temporary panel for `rust programming language`. Site responses and memory use vary.

The local file is a silent synthetic H.264 test pattern, not a YouTube stream. Gmail was measured at the Google login form, not in a signed-in inbox. An account panel starts additional WebView2 processes; the home page does not.

**Budget design.** The idle target is at most 40 MiB and the video target is at most 350 MiB of resident memory. Windows working-set caps are requested and verified for the main process (40 MiB), up to three script workers (20 MiB each), and a single decoder (244 MiB). This totals 344 MiB in the native path. Worker jobs additionally cap private commit at 32 MiB per script process and 316 MiB for the media process. The native player stops at a sampled combined working set of 350 MiB. There is no periodic trimming loop.

**What happens under memory pressure?** Opening an interactive panel releases the native decoder first. The panel checks the host and its WebView2 processes every 500 ms. Process handles are reused until the list changes, with a periodic reconciliation.

| Panel | Close above |
|:---|---:|
| Google Search, account & site profiles, YouTube player | **400 MiB** |
| Separate verification panel | 350 MiB |
| MCP human handoff (window and its WebView2 processes) | 300 MiB |

These are **sampled shutdown thresholds**, not OS-wide guarantees. The checks consider both working set and private commit. Some processes deny quota changes. Transient spikes can exceed a threshold, shared pages can count twice, and dedicated GPU memory is not included.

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

The local test run passed 134 offline tests, one opt-in YouTube comment test and two isolated JavaScript worker checks. Historical 0.11 screenshots: [Acid3: 95/100](assets/a3-11.png) and [HTML5test: 321/588](assets/html-11.png). These are partial compatibility results, not fresh 0.15 scores. They do not certify rendering accuracy or API completeness.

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

**Choose a language.** On a native YouTube page select **… → YouTube · English** or **YouTube · Русский**. The language follows in-site links; `?hl=en` also works for direct entry. Page titles and comments stay in the language their authors used.

**Read only when you scroll.** A native watch page keeps a small cursor, not the full discussion. Scrolling near the description requests up to 20 public comments. Choose **Show more comments** for another batch, up to 60 per page. Initials are drawn locally. No comment avatars, reply trees or signed-in cookies are fetched by the preview. This relies on a changing YouTube response format; some videos have no accessible discussion.

**Write as yourself.** Select **Add a comment on YouTube ↗**. Rustotube stops native playback and opens the official mobile watch page in the Google profile (temporary in a private tab). This writing panel mutes playback and blocks video CDN streams and recommendation thumbnails. Scroll down and open the comments there to post. YouTube controls sign-in, permissions and moderation. The preview does not post on your behalf or automatically refresh.

- The native YouTube view reads public HTML and metadata. It shows search, topics, available thumbnails, a guest library, a watch page and related videos. It does not invent a personalized feed when YouTube supplies none. Guest history, subscriptions and saved videos are local to the window.
- Selecting a result requests playback in the page, not in an external application. The native player uses bounded range reads, one decoder at a time, a dark translucent control strip, an in-window mini-player, 0.25–2× playback speed and SRT/VTT captions. Auto quality favors up to 1080p. Drag the slider next to the speaker to set native volume (default 35%, saved across videos and restarts). Explicit choices depend on available tracks and codecs, up to 2160p. No DRM or signature deciphering is implemented.
- Interrupted HTTP reads get up to two retries at the missing byte. The native YouTube player attempts to resynchronize stalled playback and can retry with a compatible track. On HTTP 403 or exhausted decoder recovery, a user-started foreground watch page can switch to the official player at the last reported position. YouTube may require another click to play. The official privacy-enhanced iframe occupies the poster area; YouTube controls the stream, quality, captions and ads. Close the panel to return. Embedding may be restricted by the publisher, region or account requirements. Native mini-player and filter settings do not control this iframe.
- **Аккаунт** opens the official Google sign-in flow. **История YouTube**, **Плейлисты** and **Мои подписки** open the official account pages in the same Google profile. These are live pages, not copies in the guest sidebar. Google can reject embedded sign-in. The native player does not write to Google watch history. Scroll watch pages and recommendations with the wheel or the scrollbar during playback. Opening a sign-in panel releases the native decoder, rather than leaving a second player running.
- In full screen, the native controls and cursor disappear after two seconds of idle playback. Move the mouse to reveal them or press Esc to restore the window. YouTube controls the overlay inside its own iframe. The desktop UI prefers Segoe UI Variable with ClearType and shows readable Cyrillic in YouTube search URLs without changing the request.
- Other sites can expose direct audio/video URLs, HTML media elements or supported script-created media links. A full SoundCloud client, arbitrary MSE players and protected streaming services are not implemented.

### Profiles and sign-out

**Account panels remember site-issued persistent cookies on this Windows account.** Google, YouTube account pages and Gmail share the Google profile. On another HTTPS site, use **… → Открыть с профилем сайта** to reopen it in the separate Sites profile. Its top-level navigation stays on that origin, so some third-party sign-in flows will not work. Ordinary native tabs, automated verification, the guest iframe and MCP do not use either persistent profile.

WebView2 manages cookie encryption using Windows protection. Rustotube does not export cookies or turn session-only cookies into permanent ones. The runtime also stores site data and metadata; **the entire profile is not encrypted**. HTTP and media disk caches each request a 1 MiB limit, not a cap on all site data. Closing a panel is not signing out. Sign out on the site, or close Rustotube, wait for its WebView2 processes to exit and remove the appropriate folder under `%LOCALAPPDATA%\Rustotube\Profiles` (Google or Sites) to reset all its data. Protect the Windows account. Do not use persistent profiles on shared computers.

### Search, private tabs and passwords

- Choose Google, DuckDuckGo HTML or DuckDuckGo Lite (default). A normal choice survives restarts. When Google sends its JavaScript interstitial, a temporary WebView2 search panel can show the results. `--manual-checks` requires a click. The search profile is temporary. Google account navigation opens the separate Google profile (temporary in private tabs). Google search and ordinary profiles have no extra toolbar. Use Back at the beginning of WebView history or **… → Закрыть панель** to return.
- Up to 128 recent queries are stored in `%LOCALAPPDATA%\Rustotube\queries.dpapi`, not a full browsing log. The list is loaded on demand. Use the arrow keys and Enter or remove an individual entry with ×. Deleting a suggestion does not erase a tab's Back list or provider records.
- A private tab does not load or save search history, personal shortcuts, passwords or durable site profiles. Its guest YouTube list and search preference are separate. Temporary panels use InPrivate; closing the panel or switching tabs ends that panel session. This does not hide your IP, erase OS traces or prevent websites from recording requests.
- **Two separate password features.** The WebView2 runtime can offer to save a sign-in in a durable panel. Availability depends on the runtime, policy and site. Rustotube does not monitor password keystrokes or copy those passwords. The main menu’s **Пароли** item opens a separate on-demand vault for manual entries in `logins.dpapi`. It does not auto-fill pages or export WebView2 records.
- If Windows Hello is configured and available, Rustotube asks for verification before showing or exporting a local vault password. This is an extra UI check, not another encryption layer. It does not apply to the separate WebView2 password manager.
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

**Verification.** Recognized Cloudflare, Turnstile, reCAPTCHA and hCaptcha pages can open inside a temporary InPrivate WebView2 panel. Use `--manual-checks` to require a click instead. Complete verification yourself. A green tick is not always a redirect: press the site's own Submit or Continue button if present. Same-origin navigation, refresh and history remain in the same live session. **Вернуться на сайт** requests the original URL in that session; it does not submit the form. **Закрыть**, switching tabs or five minutes of inactivity ends the verification session. Cross-origin verification redirects are restricted to explicit HTTPS host families. Google checks can also return to a YouTube origin named by the verification URL. Some sites will not work.

Verification, Google account panels and the official iframe have different navigation policies. Downloads, pop-ups, external protocols and host messaging are disabled. WebView2 manages its own cookies and network requests; the native filters do not apply inside it. Temporary profile cleanup is best effort. Websites still see network requests and your IP address.

Rustotube has no independent security audit or comprehensive process sandbox. Win32 interop, native codecs, QuickJS and third-party dependencies have their own trust boundaries. Modern applications requiring full browser APIs, WebGL, WebRTC, service workers, unrestricted `fetch` or persistent storage may render incorrectly or not run.

### Credits and third-party code

The project's original browser implementation was written by the AI coding agent in FreeHand, with goals, references and feedback supplied by the project owner. **Project-owner attribution: “6.3 Astra (High)”**. This is the owner's label for the coding session, not an independently verified model identifier.

Third-party code is not part of that authorship claim. See [Cargo.lock](Cargo.lock), [dependency notices](licenses), the [uBlock Origin sources and build instructions](tools/ubo) and [GPL v3 text](licenses/ubo-GPL-3.0.txt). Rustotube is independent of Google, YouTube, Microsoft, DuckDuckGo and the uBlock Origin project.
