//! Make a bounded ISO BMFF random access index from the stream's own sidx.
//! Media Foundation otherwise probes every fragment to find random access points.
const BLOCK: usize = 256 * 1024;
fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
pub(super) fn trailer(b: &[u8], length: u64) -> Option<Vec<u8>> {
    let mut at = 0;
    let end = loop {
        let size = word(b, at)? as usize;
        if size < 8 || size > b.len() - at {
            return None;
        }
        match &b[at + 4..at + 8] {
            b"sidx" => break at + size,
            b"ftyp" | b"free" | b"moov" | b"styp" => at += size,
            _ => return None,
        }
    };
    let s = b.get(at..end)?;
    let track = word(s, 12)?;
    if track == 0 || word(s, 16)? == 0 {
        return None;
    }
    let (mut time, offset, n) = match word(s, 8)? {
        0 => (word(s, 20)? as u64, word(s, 24)? as u64, 28),
        0x0100_0000 => (
            u64::from_be_bytes(s.get(20..28)?.try_into().ok()?),
            u64::from_be_bytes(s.get(28..36)?.try_into().ok()?),
            36,
        ),
        _ => return None,
    };
    let count = word(s, n)?;
    if !(1..=4096).contains(&count) || n + 4 + count as usize * 12 != s.len() {
        return None;
    }
    let mut pos = (end as u64).checked_add(offset)?;
    if b.get(usize::try_from(pos.checked_add(4)?).ok()?..)?
        .get(..4)?
        != b"moof"
    {
        return None;
    }
    let tfra = 24 + 19 * count;
    let size = tfra + 24;
    let pad = BLOCK - (length as usize % BLOCK);
    let free = if pad < 8 { pad + BLOCK } else { pad };
    let mut bytes = vec![0u8; free];
    bytes[..4].copy_from_slice(&(free as u32).to_be_bytes());
    bytes[4..8].copy_from_slice(b"free");
    bytes.extend(size.to_be_bytes());
    bytes.extend(b"mfra");
    bytes.extend(tfra.to_be_bytes());
    bytes.extend(b"tfra\x01\0\0\0");
    bytes.extend(track.to_be_bytes());
    bytes.extend([0; 4]);
    bytes.extend(count.to_be_bytes());
    for entry in s[n + 4..].as_chunks::<12>().0 {
        let len = word(entry, 0)?;
        let delta = word(entry, 4)?;
        if !(8..0x80000000).contains(&len) || delta == 0 || word(entry, 8)? >> 31 != 1 {
            return None;
        }
        bytes.extend(time.to_be_bytes());
        bytes.extend(pos.to_be_bytes());
        bytes.extend([1, 1, 1]);
        pos = pos.checked_add(len.into())?;
        time = time.checked_add(delta.into())?;
    }
    if pos != length {
        return None;
    }
    bytes.extend(b"\0\0\0\x10mfro\0\0\0\0");
    bytes.extend(size.to_be_bytes());
    Some(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn index() -> Vec<u8> {
        let mut v = Vec::from(*b"\0\0\0,sidx");
        for n in [0u32, 1, 1000, 0, 0, 1, 32, 2500, 0x90000000] {
            v.extend(n.to_be_bytes());
        }
        v.extend(b"\0\0\0 moof");
        v
    }
    #[test]
    fn bounded_random_access_index() {
        let b = index();
        let t = trailer(&b, 76).unwrap();
        assert_eq!(&t[4..8], b"free");
        let at = word(&t, 0).unwrap() as usize;
        assert_eq!(&t[at + 4..at + 8], b"mfra");
        assert_eq!(&t[at + 40..at + 48], &44u64.to_be_bytes());
        assert_eq!(word(&t, t.len() - 4), Some(67));
    }
    #[test]
    fn version_one_has_64_bit_time_and_offset() {
        let mut b = index();
        b[3] = 52;
        b[8] = 1;
        b.splice(20..28, [0; 16]);
        b[23] = 1;
        let t = trailer(&b, 84).unwrap();
        let at = word(&t, 0).unwrap() as usize;
        assert_eq!(&t[at + 32..at + 40], &(1u64 << 32).to_be_bytes());
        assert_eq!(&t[at + 40..at + 48], &52u64.to_be_bytes());
    }
    #[test]
    fn malformed_index_falls_back() {
        let mut b = index();
        for n in 0..b.len() {
            assert!(trailer(&b[..n], 76).is_none());
        }
        assert!(trailer(&b, 75).is_none());
        for i in [0, 8, 28, 32, 40] {
            let old = b[i];
            b[i] = 0x70;
            assert!(trailer(&b, 76).is_none());
            b[i] = old;
        }
    }
}
