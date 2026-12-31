//! Read-only IStream bridge. Only bytes cross into Media Foundation, never a network URL.
use crate::net::Remote;
use std::{
    ffi::c_void,
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::Win32::{Foundation::*, System::Com::*};
use windows_core::{HRESULT, Ref, Result, implement};

// A decoder process owns exactly one playback session. A failed separate audio
// stream need not stop the presentation clock, so report it independently.
static AUDIO_FAULT: AtomicBool = AtomicBool::new(false);
pub(super) fn audio_failed() -> bool {
    AUDIO_FAULT.swap(false, Ordering::Relaxed)
}
enum Source {
    Disk(File),
    Http(Box<Remote>),
}
struct Cursor {
    source: Source,
    pos: u64,
}
#[implement(IStream)]
struct Bytes {
    is_audio: bool,
    cursor: Mutex<Cursor>,
    length: u64,
}

pub fn open(url: &str, mime: &str) -> std::result::Result<IStream, String> {
    let (source, length) = if url.starts_with("file:///") {
        let path = url::Url::parse(url)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .ok_or("Путь не найден")?;
        let file = File::open(path).map_err(|e| e.to_string())?;
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        (Source::Disk(file), length)
    } else {
        let input = Remote::connect(url, mime)?;
        let length = input.length + input.trailer();
        (Source::Http(Box::new(input)), length)
    };
    Ok(Bytes {
        is_audio: mime == "audio/mp4" && matches!(&source, Source::Http(_)),
        cursor: Mutex::new(Cursor { source, pos: 0 }),
        length,
    }
    .into())
}
impl ISequentialStream_Impl for Bytes_Impl {
    fn Read(&self, p: *mut c_void, count: u32, read: *mut u32) -> HRESULT {
        // COM supplies an output region of count bytes. Write from initialized scratch
        // storage rather than constructing a Rust slice over uninitialized COM memory.
        if !read.is_null() {
            unsafe {
                *read = 0;
            }
        }
        if count == 0 {
            return S_OK;
        }
        if p.is_null() {
            return E_POINTER;
        }
        let Ok(mut c) = self.cursor.lock() else {
            return E_FAIL;
        };
        let mut n = 0usize;
        let mut buf = [0u8; 32768];
        while n < count as usize && c.pos < self.length {
            let pos = c.pos;
            let amount = buf
                .len()
                .min(count as usize - n)
                .min((self.length - pos) as usize);
            let target = &mut buf[..amount];
            let got = match &mut c.source {
                Source::Disk(file) => file.read(target).ok(),
                Source::Http(r) => r.read_at(pos, target).ok(),
            };
            let Some(got) = got else {
                if self.is_audio {
                    AUDIO_FAULT.store(true, Ordering::Relaxed);
                }
                return STG_E_READFAULT;
            };
            if got == 0 {
                break;
            }
            unsafe { std::ptr::copy_nonoverlapping(buf.as_ptr(), p.cast::<u8>().add(n), got) }
            n += got;
            c.pos += got as u64;
        }
        if !read.is_null() {
            unsafe {
                *read = n as u32;
            }
        }
        if n == count as usize { S_OK } else { S_FALSE }
    }
    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}
impl IStream_Impl for Bytes_Impl {
    fn Seek(&self, delta: i64, origin: STREAM_SEEK, new: *mut u64) -> Result<()> {
        let mut c = self.cursor.lock().map_err(|_| E_FAIL)?;
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => c.pos,
            STREAM_SEEK_END => self.length,
            _ => return Err(E_INVALIDARG.into()),
        };
        let at = base
            .checked_add_signed(delta)
            .ok_or(STG_E_INVALIDFUNCTION)?;
        if let Source::Disk(f) = &mut c.source {
            f.seek(SeekFrom::Start(at)).map_err(|_| STG_E_SEEKERROR)?;
        }
        c.pos = at;
        if !new.is_null() {
            unsafe {
                *new = at;
            }
        }
        Ok(())
    }
    fn Stat(&self, out: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        if out.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            out.write(STATSTG {
                r#type: STGTY_STREAM.0 as _,
                cbSize: self.length,
                grfMode: STGM_READ,
                ..Default::default()
            })
        }
        Ok(())
    }
    fn SetSize(&self, _: u64) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }
    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }
    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}
