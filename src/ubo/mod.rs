//! The upstream static matcher runs in a private JS runtime on the filter thread.
//! No page code or callbacks. The only inputs are strings, not JS source.
use rquickjs::{Context, Function, Runtime};
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        mpsc::{self, SyncSender},
    },
    time::{Duration, Instant},
};
use url::Url;
mod cosmetic;
pub use cosmetic::for_url;
static ENABLED: AtomicBool = AtomicBool::new(true);
static COUNT: AtomicUsize = AtomicUsize::new(0);
static FAILED: AtomicBool = AtomicBool::new(false);
struct Query {
    origin: String,
    url: String,
    kind: &'static str,
    reply: SyncSender<bool>,
}
pub fn enabled() -> bool {
    ENABLED.load(Relaxed)
}
pub fn toggle() {
    ENABLED.fetch_xor(true, Relaxed);
}
pub fn label() -> String {
    let status = if !ENABLED.load(Relaxed) {
        "выкл.".into()
    } else if FAILED.load(Relaxed) {
        "ошибка фильтра".into()
    } else {
        format!("вкл. · заблокировано: {}", COUNT.load(Relaxed))
    };
    format!("uBlock Origin · сеть и CSS: {status}")
}
fn worker(rx: &mpsc::Receiver<Query>, first: Query) -> Option<()> {
    let rt = Runtime::new().ok()?;
    rt.set_memory_limit(24 * 1024 * 1024);
    rt.set_max_stack_size(768 * 1024);
    let start = Instant::now();
    let deadline = std::sync::Arc::new(AtomicUsize::new(4000));
    let max = deadline.clone();
    rt.set_interrupt_handler(Some(Box::new(move || {
        start.elapsed().as_millis() as usize > max.load(Relaxed)
    })));
    let ctx = Context::full(&rt).ok()?;
    ctx.with(|ctx| {
        let err = |_: rquickjs::Error| {
            let _exception = ctx.catch();
            #[cfg(test)]
            eprintln!("{_exception:?}");
        };
        ctx.eval::<(), _>(include_bytes!("core.js").as_slice())
            .map_err(err)
            .ok()?;
        let init: Function = ctx.globals().get("init").ok()?;
        let check: Function = init.call((include_str!("rules.txt"),)).map_err(err).ok()?;
        ctx.run_gc();
        for q in std::iter::once(first).chain(std::iter::from_fn(|| {
            rx.recv_timeout(Duration::from_secs(4)).ok()
        })) {
            deadline.store(start.elapsed().as_millis() as usize + 50, Relaxed);
            let blocked = check
                .call::<_, bool>((q.origin, q.url, q.kind))
                .map_err(err)
                .ok()?;
            let _ = q.reply.send(blocked);
        }
        Some(())
    })
}
pub fn blocked(page: &Url, url: &Url, kind: &'static str) -> bool {
    if !ENABLED.load(Relaxed) || FAILED.load(Relaxed) {
        return false;
    }
    static TX: OnceLock<SyncSender<Query>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(4);
        let _ = std::thread::Builder::new()
            .name("ubo".into())
            .stack_size(3 * 1024 * 1024)
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    if worker(&rx, first).is_none() {
                        FAILED.store(true, Relaxed);
                        break;
                    }
                }
            });
        tx
    });
    let (reply, rx) = mpsc::sync_channel(1);
    if tx
        .try_send(Query {
            origin: page.origin().ascii_serialization(),
            url: url.to_string(),
            kind,
            reply,
        })
        .is_err()
    {
        return false;
    }
    if matches!(rx.recv_timeout(Duration::from_millis(1500)), Ok(true)) {
        COUNT.fetch_add(1, Relaxed);
        return true;
    }
    false
}
#[test]
fn upstream_matcher() {
    let p = Url::parse("https://example.org/news").unwrap();
    let ad = Url::parse("https://ads.doubleclick.net/a").unwrap();
    assert!(blocked(&p, &ad, "image"));
    assert!(!blocked(&p, &p, "script"));
    assert!(!blocked(&ad, &ad, "image"));
    assert!(!FAILED.load(Relaxed));
}
