use super::*;
use std::{
    io::BufReader,
    os::windows::io::AsRawHandle,
    process::Child,
    sync::{Mutex, Weak},
};
// Only weak references, so neither accounting nor a busy UI can pin a Job.
static CHILDREN: Mutex<Vec<Weak<Child>>> = Mutex::new(Vec::new());
pub fn script_bytes() -> usize {
    CHILDREN
        .lock()
        .unwrap()
        .iter()
        .filter_map(Weak::upgrade)
        .filter_map(|c| isolation::working_set(c.as_raw_handle()).ok())
        .sum()
}

// Pipe I/O must not block navigation or keep the job alive on cancellation.
struct Pipe {
    _job: isolation::Job,
    _process: Arc<Child>,
    tx: mpsc::SyncSender<Vec<u8>>,
    rx: mpsc::Receiver<Vec<u8>>,
}
impl Pipe {
    fn start() -> Option<Self> {
        // One document plus two child frames, including a cancelled load still winding down.
        // Independent tests run multiple browsers concurrently in a single test process.
        let mut list = CHILDREN.lock().unwrap();
        list.retain(|weak| weak.strong_count() > 0);
        if !cfg!(test) && list.len() >= 3 {
            return None;
        }
        let (job, mut child) = isolation::Job::spawn("--script-worker", 20, 32).ok()?;
        let mut writer = child.stdin.take()?;
        let mut reader = BufReader::new(child.stdout.take()?);
        let (tx, requests) = mpsc::sync_channel::<Vec<u8>>(1);
        let (responses, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("dom-pipe".into())
            .spawn(move || -> Option<()> {
                for packet in requests {
                    writer.write_all(&packet).ok()?;
                    writer.write_all(b"\n").ok()?;
                    responses.send(read_line(&mut reader, MAX_OUTPUT)?).ok()?;
                }
                Some(())
            })
            .ok()?;
        let child = Arc::new(child);
        list.push(Arc::downgrade(&child));
        Some(Self {
            _job: job,
            _process: child,
            tx,
            rx,
        })
    }
    fn request(&self, input: Vec<u8>, cancel: impl Fn() -> bool) -> Option<Vec<u8>> {
        if cancel() {
            return None;
        }
        self.tx.try_send(input).ok()?;
        let start = Instant::now();
        while !cancel() && start.elapsed() < WATCHDOG {
            match self.rx.recv_timeout(Duration::from_millis(15)) {
                Ok(out) => return Some(out),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                _ => break,
            }
        }
        None
    }
}
pub struct Live {
    pipe: Option<Pipe>,
    pub snapshot: Snapshot,
    due: Option<Instant>,
}
impl Live {
    pub fn start(
        source: &str,
        url: &Url,
        scripts: &[String],
        options: V,
        cancel: impl Fn() -> bool,
    ) -> Option<Self> {
        let input = serde_json::to_vec(&(source, url.as_str(), scripts, options)).ok()?;
        if input.len() >= MAX_INPUT || cancel() {
            return None;
        }
        let mut live = Self {
            pipe: Some(Pipe::start()?),
            snapshot: Snapshot {
                html: String::new(),
                title: String::new(),
                media: vec![],
                extra: V::Null,
            },
            due: None,
        };
        live.exchange(input, cancel)?;
        Some(live)
    }
    fn exchange(&mut self, input: Vec<u8>, cancel: impl Fn() -> bool) -> Option<bool> {
        // Poison and close both ends on any failure. Late responses can never
        // be consumed by another command.
        let pipe = self.pipe.take()?;
        self.due = None;
        let output = pipe.request(input, cancel)?;
        let (title, html, media, extra): (String, Option<String>, Vec<(String, String)>, V) =
            serde_json::from_slice(&output).ok()?;
        if !extra.is_object() {
            return None;
        }
        self.due = extra["wait"]
            .as_u64()
            .map(|ms| Instant::now() + Duration::from_millis(ms.min(2147483647)));
        let changed = html.as_ref().is_some_and(|s| s != &self.snapshot.html)
            || self.snapshot.title != title
            || self.snapshot.media != media;
        self.snapshot.title = title
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect();
        if let Some(html) = html
            && changed
        {
            self.snapshot.html = html
        }
        self.snapshot.media = media;
        self.snapshot.extra = extra;
        self.pipe = Some(pipe);
        Some(changed)
    }
    pub fn action(&mut self, command: V, cancel: impl Fn() -> bool) -> Option<bool> {
        let input = serde_json::to_vec(&command).ok()?;
        if input.len() >= 65536 {
            return None;
        }
        self.exchange(input, cancel)
    }
}

pub struct Program {
    pub widget: Option<&'static str>,
    pub styles: crate::engine::PageStyles,
    pub source: String,
    pub url: Url,
    pub main: Live,
    pub frames: Vec<(Url, Live)>,
    pending: Option<u8>,
    pace: u32,
}
impl Program {
    pub fn prepare(
        source: &str,
        url: &Url,
        load: impl FnMut(Url, usize) -> Option<String>,
        frames: Vec<(Url, Live)>,
        cancel: impl Fn() -> bool,
    ) -> Option<Box<Self>> {
        if source.len() > isolation::MIB {
            return None;
        }
        let scripts = plan(source, url, load)?
            .into_iter()
            .map(|s| s.into_owned())
            .collect::<Vec<_>>();
        let main = Live::start(
            source,
            url,
            &scripts,
            json!({"frames":frames.len()}),
            &cancel,
        )?;
        let mut p = Box::new(Self {
            widget: None,
            styles: Default::default(),
            source: source.into(),
            url: url.clone(),
            main,
            frames,
            pending: None,
            pace: 60,
        });
        p.messages(cancel);
        Some(p)
    }
    pub fn click(&mut self, id: u8) -> bool {
        if id as usize / 64 > self.frames.len() {
            return false;
        }
        self.pending = Some(id);
        true
    }
    pub fn wait(&self) -> Option<u32> {
        std::iter::once(&self.main)
            .chain(self.frames.iter().map(|f| &f.1))
            .filter_map(|vm| vm.due)
            .min()
            .map(|t| {
                t.saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(u128::from(self.pace), 2147483647) as u32
            })
    }
    pub fn update(&mut self, cancel: impl Fn() -> bool) -> bool {
        let started = Instant::now();
        let mut changed = false;
        for (index, vm) in std::iter::once(&mut self.main)
            .chain(self.frames.iter_mut().map(|f| &mut f.1))
            .enumerate()
        {
            let cmd = if let Some(id) = self.pending.filter(|i| *i as usize / 64 == index) {
                json!(id % 64)
            } else if vm.due.is_some_and(|d| d <= Instant::now()) {
                json!({"op":"timer"})
            } else {
                continue;
            };
            changed |= vm.action(cmd, &cancel).unwrap_or(false);
        }
        self.pending = None;
        changed |= self.messages(cancel);
        // Throttle heavy recurring callbacks, not clicks. No polling when idle.
        self.pace = (started.elapsed().as_millis() * 4).clamp(60, 2000) as u32;
        changed
    }
    // Only the broker sets source and origin. No DOM objects or VM handles
    // cross the boundary. A small hop limit prevents ping-pong loops.
    fn messages(&mut self, cancel: impl Fn() -> bool) -> bool {
        let mut changed = false;
        let parent = self.url.origin().ascii_serialization();
        let mut outgoing = self.main.snapshot.extra["messages"].take();
        for _ in 0..4 {
            let mut next = vec![];
            for (i, (url, child)) in self.frames.iter_mut().enumerate() {
                let origin = url.origin().ascii_serialization();
                // Preserve a child's initial load event if the parent also sent
                // something during startup. Replies from siblings cannot clobber one another.
                let mut replies = batch(&child.snapshot.extra["messages"].take(), -1, &parent);
                let events = batch(&outgoing, i as i32, &origin);
                if !events.is_empty() {
                    changed |= child
                        .action(
                            json!({"op":"message","from":-1,"origin":parent,"events":events}),
                            &cancel,
                        )
                        .unwrap_or(false);
                    replies.extend(batch(&child.snapshot.extra["messages"].take(), -1, &parent));
                }
                if !replies.is_empty() {
                    replies.truncate(8);
                    changed |= self
                        .main
                        .action(
                            json!({"op":"message","from":i,"origin":origin,"events":replies}),
                            &cancel,
                        )
                        .unwrap_or(false);
                    if let V::Array(messages) = self.main.snapshot.extra["messages"].take() {
                        next.extend(messages.into_iter().take(8))
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            outgoing = V::Array(next);
        }
        changed
    }
}
fn batch(messages: &V, slot: i32, target: &str) -> Vec<V> {
    messages
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m[0] == slot && (m[1] == "*" || m[1] == target))
        .take(8)
        .filter(|m| m[2].to_string().len() <= 4096)
        .map(|m| m[2].clone())
        .collect()
}

#[test]
fn only_deliver_to_target_origin_and_slot() {
    let events = json!([
        [0, "*", 1],
        [1, "*", 2],
        [1, "https://evil.test", 3],
        [1, "https://demo.test", 4],
        [-1, "*", 5]
    ]);
    assert_eq!(
        batch(&events, 1, "https://demo.test"),
        vec![json!(2), json!(4)]
    );
}
