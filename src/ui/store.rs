//! Per-user data, independent of the document and script workers.
use super::*;
use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
};
use windows_sys::Win32::Security::Cryptography::*;
use zeroize::{Zeroize, Zeroizing};

pub(super) fn path(name: &str) -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(io::ErrorKind::NotFound)?;
    Ok(base.join("Rustotube").join(name))
}
pub(super) fn write(name: &str, data: &[u8]) -> io::Result<()> {
    let p = path(name)?;
    let dir = p.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.persist(p)?;
    Ok(())
}
pub(super) fn bounded(file: fs::File, limit: usize) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut data = Zeroizing::new(vec![]);
    file.take(limit as u64 + 1).read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}
pub(super) fn crypt(data: &[u8], purpose: &str, protect: bool) -> io::Result<Zeroizing<Vec<u8>>> {
    let blob = |s: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: s.len() as u32,
        pbData: s.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI authenticates both bytes and purpose under the interactive user's key.
    // Inputs are borrowed for the call, output is allocated with LocalAlloc.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &blob(data),
                null(),
                &blob(purpose.as_bytes()),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &blob(data),
                null_mut(),
                &blob(purpose.as_bytes()),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if output.pbData.is_null() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}
pub(super) fn save<T: serde::Serialize>(name: &str, value: &T, max: usize) -> io::Result<()> {
    let plain = Zeroizing::new(serde_json::to_vec(value)?);
    if plain.len() > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    write(name, &crypt(&plain, name, true)?)
}
pub(super) fn load<T: serde::de::DeserializeOwned + Default>(
    name: &str,
    max: usize,
) -> io::Result<T> {
    let file = match fs::File::open(path(name)?) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        other => other?,
    };
    let raw = bounded(file, max + 4096)?;
    Ok(serde_json::from_slice(&crypt(&raw, name, false)?)?)
}
#[test]
fn dpapi_rejects_wrong_store_and_changed_bytes() {
    let mut data = crypt(b"test query", "history", true).unwrap();
    assert!(!data.windows(10).any(|w| w == b"test query"));
    assert_eq!(&**crypt(&data, "history", false).unwrap(), b"test query");
    assert!(crypt(&data, "vault", false).is_err());
    *data.last_mut().unwrap() ^= 1;
    assert!(crypt(&data, "history", false).is_err());
}
