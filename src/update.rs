//! New versions: ask GitHub which one is the newest, fetch it, check it, and put it in place of this one.
//!
//! Every release holds a small file with the names and checksums of its downloads. That file alone
//! says which version is the newest, so looking for one sends nothing but the request for it.

use crate::VERSION;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where people find the releases.
pub const PAGE: &str = "https://github.com/fsiuhgshiqoih32/texture-maker/releases/latest";
const FILES: &str = "https://github.com/fsiuhgshiqoih32/texture-maker/releases";
const LIST: &str = "SHA256SUMS.txt";
/// Nothing that belongs to a release is anywhere near this large.
const MOST: usize = 400_000_000;

/// A version newer than this one.
#[derive(Clone, PartialEq, Debug)]
pub struct New { pub version: String, file: String, sum: String }

/// For tests only: another place to look.
fn elsewhere() -> Option<String> { if cfg!(feature = "drive") { std::env::var("TEXMAKER_UPDATES").ok() } else { None } }

fn numbers(version: &str) -> Option<[u32; 3]> {
    let list: Vec<u32> = version.split('.').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    list.try_into().ok()
}

/// The download for Windows that a list of checksums names, if it is newer than `than`.
pub fn read_list(text: &str, than: &str) -> Result<Option<New>, String> {
    for line in text.lines() {
        let Some((sum, file)) = line.trim().split_once(char::is_whitespace) else { continue };
        let file = file.trim().trim_start_matches('*');
        let Some(version) = file.strip_prefix("texture-maker-").and_then(|f| f.strip_suffix("-windows.zip")) else { continue };
        let Some(new) = numbers(version) else { continue };
        if sum.len() != 64 || !sum.bytes().all(|c| c.is_ascii_hexdigit()) { continue }
        return Ok((Some(new) > numbers(than)).then(|| New { version: version.into(), file: file.into(), sum: sum.to_lowercase() }));
    }
    Err("the list of the newest version could not be read".into())
}

/// Is there a newer version?
pub fn look() -> Result<Option<New>, String> {
    let from = elsewhere().unwrap_or_else(|| format!("{FILES}/latest/download"));
    let list = get(&format!("{from}/{LIST}"), 100_000, |_, _| true)?;
    read_list(&String::from_utf8_lossy(&list), VERSION)
}

/// Download it and compare the checksum. `told` hears how far it is, from 0 to 1, and ends it by answering false.
pub fn fetch(new: &New, told: impl Fn(f32) -> bool) -> Result<Vec<u8>, String> {
    let from = elsewhere().unwrap_or_else(|| format!("{FILES}/download/v{}", new.version));
    let zip = get(&format!("{from}/{}", new.file), MOST, |have, all| told(all.map_or(0.5, |a| have as f32 / a.max(1) as f32)))?;
    if sha256(&zip) != new.sum { return Err("the download arrived damaged, so nothing was changed. Try again later".into()) }
    Ok(zip)
}

/// The folder of this program, if it is an unpacked release.
pub fn home() -> Option<PathBuf> {
    let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
    PROGRAMS.iter().all(|p| folder.join(p).is_file()).then_some(folder)
}

const PROGRAMS: [&str; 2] = ["Texture Maker.exe", "texmaker.exe"];

/// Put the files of a release in place of the old ones. Programs that are running go on as they are
/// and are the new version the next time they start. If anything goes wrong, all stays as it was.
pub fn put(zip: &[u8], folder: &Path) -> Result<(), String> {
    let mut files = vec![];
    for (name, data) in unzip(zip)? {
        // Everything is inside one folder that is named after the version.
        let Some((_, name)) = name.split_once('/') else { continue };
        if name.is_empty() || name.ends_with('/') { continue }
        if name.split('/').any(|p| p.is_empty() || p.starts_with('.') || p.contains(['\\', ':'])) { return Err(format!("the download holds a file with an odd name: {name}")) }
        files.push((name.to_string(), data));
    }
    if let Some(p) = PROGRAMS.iter().find(|p| !files.iter().any(|f| f.0 == **p)) { return Err(format!("{p} is missing in the download")) }
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let beside = |name: &str, end: &str| folder.join(format!("{name}{end}"));
    let clean = |files: &[(String, Vec<u8>)]| files.iter().for_each(|f| { let _ = std::fs::remove_file(beside(&f.0, ".new")); });
    // First all new files next to the old ones: a full disk or a folder without permission shows here.
    for (name, data) in &files {
        let at = beside(name, ".new");
        if let Err(e) = std::fs::create_dir_all(at.parent().unwrap()).and_then(|_| std::fs::write(&at, data)) {
            clean(&files);
            return Err(format!("{} cannot be written: {e}", folder.display()));
        }
    }
    let old = format!(".old-{time}");
    let mut done: Vec<(&str, bool)> = vec![];
    for (name, _) in &files {
        let at = folder.join(name);
        let had = at.exists();
        let moved = if had { std::fs::rename(&at, beside(name, &old)) } else { Ok(()) };
        if let Err(e) = moved.and_then(|_| std::fs::rename(beside(name, ".new"), &at).inspect_err(|_| if had { let _ = std::fs::rename(beside(name, &old), &at); })) {
            for (name, had) in done { // back to how it was
                let _ = std::fs::rename(folder.join(name), beside(name, ".new"));
                if had { let _ = std::fs::rename(beside(name, &old), folder.join(name)); }
            }
            clean(&files);
            return Err(format!("{name} cannot be replaced: {e}"));
        }
        done.push((name, had));
    }
    tidy(folder);
    Ok(())
}

/// Remove what earlier updates left behind. What is still running stays until next time.
pub fn tidy(folder: &Path) {
    for at in [folder.to_path_buf(), folder.join("docs")] {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.rsplit_once(".old-").is_some_and(|(_, t)| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit())) { let _ = std::fs::remove_file(e.path()); }
        }
    }
}

/// The files of a zip.
fn unzip(z: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let bad = || "the download is not a zip that can be read".to_string();
    let two = |at: usize| z.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(bad);
    let four = |at: usize| z.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(bad);
    let end = (0..z.len().saturating_sub(21)).rev().take(66_000).find(|i| z[*i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
    let (count, mut at) = (two(end + 10)?, four(end + 16)? as usize);
    let (mut out, mut sum) = (vec![], 0usize);
    for _ in 0..count {
        if four(at)? != 0x0201_4b50 { return Err(bad()) }
        let (method, crc, packed, full, start) = (two(at + 10)?, four(at + 16)?, four(at + 20)? as usize, four(at + 24)? as usize, four(at + 42)? as usize);
        let (name, extra, note) = (two(at + 28)?, two(at + 30)?, two(at + 32)?);
        let title = String::from_utf8(z.get(at + 46..at + 46 + name).ok_or_else(bad)?.to_vec()).map_err(|_| bad())?;
        at += 46 + name + extra + note;
        sum += full;
        if sum > MOST { return Err("the download is far too large".into()) }
        if four(start)? != 0x0403_4b50 { return Err(bad()) }
        let from = start + 30 + two(start + 26)? + two(start + 28)?;
        let data = z.get(from..from + packed).ok_or_else(bad)?;
        let data = match method {
            0 => data.to_vec(),
            8 => { let mut v = Vec::with_capacity(full); std::io::Read::read_to_end(&mut std::io::Read::take(flate2::read::DeflateDecoder::new(data), full as u64 + 1), &mut v).map_err(|_| bad())?; v }
            _ => return Err(bad()),
        };
        if data.len() != full || crc32fast::hash(&data) != crc { return Err(bad()) }
        out.push((title, data));
    }
    Ok(out)
}

/// SHA-256 as text.
pub fn sha256(data: &[u8]) -> String {
    // The first 32 bits of the fractional parts of the cube roots (k) and square roots (h) of the first primes.
    let primes: Vec<u64> = (2..312u64).filter(|n| (2..*n).all(|d| n % d != 0)).collect();
    let root = |p: u64, cube: bool| -> u32 { // whole numbers only, so that no rounding can creep in
        let (mut lo, mut hi) = (0u128, 1u128 << 40);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            let fits = if cube { mid * mid * mid <= (p as u128) << 96 } else { mid * mid <= (p as u128) << 64 };
            if fits { lo = mid } else { hi = mid }
        }
        lo as u32
    };
    let k: Vec<u32> = primes[..64].iter().map(|p| root(*p, true)).collect();
    let mut h: Vec<u32> = primes[..8].iter().map(|p| root(*p, false)).collect();
    let mut tail = data[data.len() / 64 * 64..].to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 { tail.push(0) }
    tail.extend((data.len() as u64 * 8).to_be_bytes());
    for block in data.chunks_exact(64).chain(tail.chunks_exact(64)) {
        let mut w = [0u32; 64];
        for i in 0..16 { w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]) }
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let (s0, s1) = (a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3), b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10));
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v: [u32; 8] = h[..].try_into().unwrap();
        for i in 0..64 {
            let (a, e) = (v[0], v[4]);
            let one = v[7].wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25)).wrapping_add((e & v[5]) ^ (!e & v[6])).wrapping_add(k[i]).wrapping_add(w[i]);
            let two = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22)).wrapping_add((a & v[1]) ^ (a & v[2]) ^ (v[1] & v[2]));
            v = [one.wrapping_add(two), a, v[1], v[2], v[3].wrapping_add(one), e, v[5], v[6]];
        }
        h.iter_mut().zip(v).for_each(|(h, v)| *h = h.wrapping_add(v));
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// Fetch a file with what Windows has for it: its certificates and its proxy settings.
#[cfg(windows)]
fn get(url: &str, most: usize, told: impl Fn(usize, Option<usize>) -> bool) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::*;
    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle { fn drop(&mut self) { if !self.0.is_null() { unsafe { WinHttpCloseHandle(self.0) }; } } }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let gone = || "GitHub could not be reached. Is this computer online?".to_string();
    let open = |h: *mut core::ffi::c_void| if h.is_null() { Err(gone()) } else { Ok(Handle(h)) };
    let (safe, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://127.0.0.1:")) {
        (Some(r), _) => (true, r.to_string()),
        (_, Some(r)) if cfg!(feature = "drive") => (false, format!("127.0.0.1:{r}")), // for tests
        _ => return Err(format!("{url} is not a safe address")),
    };
    let (host, path) = rest.split_once('/').ok_or("that is not an address of a file")?;
    let (host, port) = host.split_once(':').map_or((host, 443), |(h, p)| (h, p.parse().unwrap_or(0)));
    unsafe {
        let session = open(WinHttpOpen(wide(&format!("TextureMaker/{VERSION}")).as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let line = open(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0))?;
        let ask = open(WinHttpOpenRequest(line.0, wide("GET").as_ptr(), wide(&format!("/{path}")).as_ptr(), null(), null(), null(), if safe { WINHTTP_FLAG_SECURE } else { 0 }))?;
        if WinHttpSendRequest(ask.0, null(), 0, null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(ask.0, null_mut()) == 0 { return Err(gone()) }
        let number = |what: u32| {
            let (mut v, mut size) = (0u32, 4u32);
            (WinHttpQueryHeaders(ask.0, what | WINHTTP_QUERY_FLAG_NUMBER, null(), (&raw mut v).cast(), &mut size, null_mut()) != 0).then_some(v as usize)
        };
        match number(WINHTTP_QUERY_STATUS_CODE) { Some(200) => {} other => return Err(format!("GitHub did not hand out the file (answer {})", other.unwrap_or(0))) }
        let all = number(WINHTTP_QUERY_CONTENT_LENGTH);
        let mut out = Vec::with_capacity(all.unwrap_or(0).min(most));
        let mut part = vec![0u8; 256 * 1024];
        loop {
            let mut got = 0u32;
            if WinHttpReadData(ask.0, part.as_mut_ptr().cast(), part.len() as u32, &mut got) == 0 { return Err("the connection broke off, so nothing was changed. Try again later".into()) }
            if got == 0 { break }
            out.extend_from_slice(&part[..got as usize]);
            if out.len() > most { return Err("the download is far too large".into()) }
            if !told(out.len(), all) { return Err("stopped".into()) }
        }
        if all.is_some_and(|a| a != out.len()) { return Err("the connection broke off, so nothing was changed. Try again later".into()) }
        Ok(out)
    }
}

#[cfg(not(windows))]
fn get(_: &str, _: usize, _: impl Fn(usize, Option<usize>) -> bool) -> Result<Vec<u8>, String> { Err(format!("new versions are at {PAGE}")) }
