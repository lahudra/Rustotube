//! Exactly one network/decode operation outstanding. A completion message only
//! wakes the UI; image bytes never travel in a window message or a disk cache.
use super::*;
use crate::{
    engine::{Item, Picture},
    net::photos::Client,
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
};
use windows::Win32::{Graphics::Imaging::*, System::Com::*};
pub const DONE: u32 = WM_APP + 7;
const CACHE: usize = 6 * 1024 * 1024;
struct Bitmap {
    width: i32,
    height: i32,
    pixels: Vec<u32>,
}
fn decode(factory: &IWICImagingFactory, bytes: &[u8], target: u32, bg: u32) -> Option<Bitmap> {
    // Explicit codecs only. Do not let file extensions or arbitrary registered
    // decoders decide which code handles a remote image.
    let codec = if bytes.starts_with(b"\xff\xd8\xff") {
        CLSID_WICJpegDecoder
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        CLSID_WICPngDecoder
    } else if bytes.starts_with(b"GIF89a") || bytes.starts_with(b"GIF87a") {
        CLSID_WICGifDecoder
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        CLSID_WICWebpDecoder
    } else if bytes.len() <= crate::engine::svg::LIMIT && bytes.contains(&b'<') {
        let image = crate::engine::svg::draw(bytes, target, bg)?;
        return Some(Bitmap {
            width: image.width() as i32,
            height: image.height() as i32,
            pixels: image
                .pixels()
                .iter()
                .map(|p| u32::from_be_bytes([255, p.red(), p.green(), p.blue()]))
                .collect(),
        });
    } else {
        return None;
    };
    // COM and the stream stay on this worker. The borrowed input outlives all
    // objects referencing it. Only a bounded array of BGRA pixels leaves WIC.
    unsafe {
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder: IWICBitmapDecoder =
            CoCreateInstance(&codec, None, CLSCTX_INPROC_SERVER).ok()?;
        decoder
            .Initialize(&stream, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 8192 || h > 8192 || w * h > 8_000_000 {
            return None;
        }
        let factor = (target.clamp(64, 960) as f64 / w as f64)
            .min(720. / h as f64)
            .min(1.);
        let nw = ((w as f64 * factor).round() as u32).max(1);
        let nh = ((h as f64 * factor).round() as u32).max(1);
        let source = if w != nw || h != nh {
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&frame, nw, nh, WICBitmapInterpolationModeFant)
                .ok()?;
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &scaler).ok()?
        } else {
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame).ok()?
        };
        let mut pixels = vec![0u32; (nw * nh) as usize];
        let buf =
            std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), pixels.len() * 4);
        source.CopyPixels(null(), nw * 4, buf).ok()?;
        if codec != CLSID_WICJpegDecoder {
            for px in &mut pixels {
                let a = *px >> 24;
                if a != 255 {
                    *px = mix(bg, *px & 0xffffff, a as f32 / 255.);
                }
            }
        }
        Some(Bitmap {
            width: nw as i32,
            height: nh as i32,
            pixels,
        })
    }
}
struct Job {
    epoch: u64,
    id: u16,
    base: String,
    src: String,
    bytes: Option<Vec<u8>>,
    width: u32,
    bg: u32,
}
struct Entry {
    id: u16,
    bitmap: Option<Bitmap>,
}
impl Entry {
    fn bytes(&self) -> usize {
        self.bitmap.as_ref().map_or(0, |b| b.pixels.len() * 4)
    }
}
struct Worker {
    tx: Sender<Job>,
    rx: Receiver<(u64, Entry)>,
    epoch: Arc<AtomicU64>,
}
impl Worker {
    fn start(hwnd: isize) -> Option<Self> {
        let (tx, jobs) = mpsc::channel::<Job>();
        let (done, rx) = mpsc::channel();
        let epoch = Arc::new(AtomicU64::new(0));
        let current = epoch.clone();
        std::thread::Builder::new()
            .name("pictures".into())
            .spawn(move || {
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
                let factory: Option<IWICImagingFactory> = if com {
                    unsafe {
                        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()
                    }
                } else {
                    None
                };
                let mut client = None;
                let mut generation = None;
                while let Ok(job) = jobs.recv() {
                    let cancelled = || current.load(Ordering::Acquire) != job.epoch;
                    if generation != Some(job.epoch) {
                        client = None;
                        generation = Some(job.epoch);
                    }
                    let bitmap = (|| {
                        if cancelled() {
                            return None;
                        }
                        let bytes = match job.bytes {
                            Some(b) => b,
                            None => {
                                if client.is_none() {
                                    client = Client::new();
                                }
                                client.as_ref()?.load(&job.src, &job.base, cancelled)?
                            }
                        };
                        if cancelled() {
                            return None;
                        }
                        decode(factory.as_ref()?, &bytes, job.width, job.bg)
                    })();
                    if done
                        .send((job.epoch, Entry { id: job.id, bitmap }))
                        .is_err()
                    {
                        break;
                    }
                    unsafe {
                        PostMessageW(hwnd as _, DONE, 0, 0);
                    }
                }
                drop(factory);
                if com {
                    unsafe {
                        CoUninitialize();
                    }
                }
            })
            .ok()?;
        Some(Self { tx, rx, epoch })
    }
}
#[derive(Default)]
pub(super) struct Photos {
    worker: Option<Worker>,
    busy: bool,
    cache: HashMap<u16, (Entry, u64)>,
    clock: u64,
    used: usize,
    requested: usize,
}
impl Photos {
    pub fn reset(&mut self) {
        if let Some(worker) = &self.worker {
            worker.epoch.fetch_add(1, Ordering::AcqRel);
        }
        self.cache.clear();
        self.used = 0;
        self.requested = 0;
    }
    fn store(&mut self, entry: Entry) {
        if let Some((old, _)) = self.cache.remove(&entry.id) {
            self.used -= old.bytes();
        }
        self.used += entry.bytes();
        while self.used > CACHE {
            let Some((&id, _)) = self.cache.iter().min_by_key(|(_, (_, age))| age) else {
                break;
            };
            self.used -= self.cache.remove(&id).unwrap().0.bytes();
        }
        self.cache.insert(entry.id, (entry, self.clock));
    }
    pub fn wallpaper(&self, c: &Canvas, r: RECT, pic: &Picture, pos: [i16; 2]) {
        let Some(b) = self.cache.get(&pic.key).and_then(|e| e.0.bitmap.as_ref()) else {
            return;
        };
        let scale = |n| n * c.scale / 100;
        let offset = |p: i16, room: i32| {
            if p > 100 {
                scale(i32::from(p) - 10000)
            } else {
                (i64::from(p) * i64::from(room) / 100) as i32
            }
        };
        let (w, h) = (scale(b.width), scale(b.height));
        let x = r.left + offset(pos[0], r.right - r.left - w);
        let y = r.top + offset(pos[1], r.bottom - r.top - h);
        if w > 0 && h > 0 {
            c.masked(r, 0, || {
                c.image(rect(x, y, w, h), b.width, b.height, &b.pixels)
            });
        }
    }
    pub fn draw(
        &self,
        c: &mut Canvas,
        r: RECT,
        pic: &Picture,
        hover: bool,
        images: bool,
        cover: bool,
    ) {
        let scale = c.scale;
        let p = |v: i32| (v * scale + 50) / 100;
        let compact = pic.card.is_some() && r.bottom - r.top == p(108);
        let mut slot = r;
        if compact {
            slot.right = slot.left + p(164)
        }
        let width = slot.right - slot.left;
        if pic.card.is_some() {
            slot.bottom = r.top + width * 9 / 16;
        }
        let height = slot.bottom - slot.top;
        let entry = self
            .cache
            .get(&pic.key)
            .map(|(entry, _)| entry)
            .filter(|_| !pic.src.is_empty() || pic.encoded.is_some());
        if let Some(bitmap) = entry.and_then(|e| e.bitmap.as_ref()) {
            let (w, h) = (bitmap.width, bitmap.height);
            let (a, b) = (width as f64 / w as f64, height as f64 / h as f64);
            let k = if cover { a.max(b) } else { a.min(b) };
            let (dw, dh) = ((k * w as f64).round() as i32, (k * h as f64).round() as i32);
            let paint = || {
                c.image(
                    rect(
                        slot.left + (width - dw) / 2,
                        slot.top + (height - dh) / 2,
                        dw,
                        dh,
                    ),
                    w,
                    h,
                    &bitmap.pixels,
                )
            };
            if cover {
                c.masked(slot, p(13), paint)
            } else {
                paint()
            }
        } else {
            if pic.src.is_empty() && pic.encoded.is_some() {
                return;
            }
            c.rounded(slot, p(10), if cover { 0x242424 } else { 0xf0f3f6 });
            if width >= p(45) && height >= p(16) {
                let label = if !images {
                    "Фото выключены"
                } else if !pic.alt.is_empty() && pic.card.is_none() {
                    &pic.alt
                } else if entry.is_none() && !pic.src.is_empty() {
                    "…"
                } else {
                    "Нет изображения"
                };
                c.text(inset(slot, p(3)), label, p(13), 0, MUTED);
            }
        }
        if let Some(card) = &pic.card {
            if !card.duration.is_empty() {
                let w = (p(14) + p(8) * card.duration.len().min(10) as i32).min(width);
                let badge = rect(slot.right - w - p(6), slot.bottom - p(27), w, p(21));
                c.rounded(badge, p(5), 0x14171b);
                c.text(badge, &card.duration, p(12), MEDIUM, WHITE);
            }
            if compact {
                let x = slot.right + p(12);
                let w = r.right - x;
                c.wrap(
                    rect(x, slot.top + p(1), w, p(43)),
                    &pic.alt,
                    p(15),
                    if hover { 0x9dcfff } else { WHITE },
                );
                c.left(
                    rect(x, slot.top + p(47), w, p(22)),
                    &card.byline,
                    p(14),
                    0,
                    0xb7b7b7,
                );
                return;
            }
            c.wrap(
                rect(r.left, slot.bottom + p(7), width, p(41)),
                &pic.alt,
                p(16),
                if hover { 0x9dcfff } else { WHITE },
            );
            c.left(
                rect(r.left, slot.bottom + p(48), width, p(20)),
                &card.byline,
                p(14),
                0,
                0xb7b7b7,
            );
        }
    }
}
impl Browser {
    pub(super) fn photo_ready(&mut self) {
        let Some(worker) = &self.photos.worker else {
            return;
        };
        let Ok((epoch, entry)) = worker.rx.try_recv() else {
            return;
        };
        self.photos.busy = false;
        if worker.epoch.load(Ordering::Acquire) == epoch
            && let Some(doc) = &self.page
        {
            for b in self
                .layout
                .visible(self.scroll, self.scroll + self.screen.view())
            {
                if let Item::Image { id, .. } = doc.items[b.item as usize]
                    && doc.pictures[id as usize].key == entry.id
                {
                    self.dirty(rect(
                        b.x,
                        self.screen.bar() + b.y - self.scroll,
                        b.width,
                        b.height,
                    ));
                }
            }
            if self
                .layout
                .panels
                .iter()
                .any(|p| p.wallpaper != 0 && doc.pictures[p.wallpaper as usize - 1].key == entry.id)
            {
                self.redraw()
            }
            self.photos.store(entry);
        }
        self.next_photo();
    }
    pub(super) fn next_photo(&mut self) {
        if self.challenge.is_some() && !self.embedded()
            || !self.images
            || self.photos.busy
            || self.photos.requested >= 192
        {
            return;
        }
        let playing = self.current_media();
        let Some(doc) = &mut self.page else { return };
        if doc.pictures.is_empty() {
            return;
        }
        let mut wanted = None;
        self.photos.clock += 1;
        let mut visible_bytes = 0;
        for b in self
            .layout
            .visible(self.scroll, self.scroll + self.screen.view())
        {
            let Item::Image { id, style, .. } = doc.items[b.item as usize] else {
                continue;
            };
            if doc.pictures[id as usize].src.is_empty()
                && doc.pictures[id as usize].encoded.is_none()
            {
                continue;
            }
            let key = doc.pictures[id as usize].key;
            if let Some((entry, age)) = self.photos.cache.get_mut(&key) {
                if *age != self.photos.clock {
                    visible_bytes += entry.bytes();
                    *age = self.photos.clock;
                }
            } else if wanted.is_none() {
                let pic = &doc.pictures[id as usize];
                if playing && pic.card.is_none() {
                    continue;
                }
                let w = if pic.card.is_some()
                    && b.height == (108 * self.screen.dpi * self.zoom / 96 + 50) / 100
                {
                    b.width.min(240)
                } else {
                    b.width
                };
                wanted = Some((id, w, style.bg));
            }
        }
        for p in &self.layout.panels {
            if p.wallpaper == 0
                || p.y + p.height < self.scroll
                || p.y >= self.scroll + self.screen.view()
            {
                continue;
            }
            let id = p.wallpaper - 1;
            let photo = &doc.pictures[id as usize];
            if photo.src.is_empty() {
                continue;
            }
            if let Some((entry, age)) = self.photos.cache.get_mut(&photo.key) {
                if *age != self.photos.clock {
                    visible_bytes += entry.bytes();
                    *age = self.photos.clock
                }
            } else if wanted.is_none() {
                wanted = Some((id, 960, p.fill.unwrap_or(doc.background)))
            }
        }
        let Some((id, width, bg)) = wanted else {
            return;
        };
        let pic = &mut doc.pictures[id as usize];
        // Do not evict and immediately refetch a large image still on screen.
        let width = width.clamp(64, 960) as u32;
        if visible_bytes + width as usize * 720 * 4 > CACHE {
            return;
        }
        if self.photos.worker.is_none() {
            self.photos.worker = Worker::start(self.hwnd as isize);
        }
        if let Some(worker) = &self.photos.worker {
            let job = Job {
                epoch: worker.epoch.load(Ordering::Acquire),
                id: pic.key,
                base: self.history[self.index].url.clone(),
                src: pic.src.clone(),
                // Small embedded icons have no network URL. Keep them for cache eviction.
                bytes: if pic.src.is_empty() {
                    pic.encoded.clone()
                } else {
                    pic.encoded.take()
                },
                width,
                bg,
            };
            self.photos.busy = worker.tx.send(job).is_ok();
            self.photos.requested += 1;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_is_bounded() {
        let mut p = Photos::default();
        for id in 0..12 {
            p.store(Entry {
                id,
                bitmap: Some(Bitmap {
                    width: 512,
                    height: 512,
                    pixels: vec![0; 512 * 512],
                }),
            });
        }
        let old = p.used;
        p.store(Entry {
            id: 11,
            bitmap: None,
        });
        assert_eq!(p.used, old - 512 * 512 * 4);
        assert_eq!(p.cache.len(), 6);
        assert!(p.used <= CACHE);
        p.reset();
        assert!(p.cache.is_empty());
    }
    #[test]
    fn decode_first_frame() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let f: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let gif =
                b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
            let b = decode(&f, gif, 64, 0xffffff).unwrap();
            assert_eq!(b.pixels[0] & 0xffffff, 0xff0000);
            assert!(decode(&f, b"\xff\xd8\xff", 120, 0).is_none());
            drop(f);
            CoUninitialize();
        }
    }
}
