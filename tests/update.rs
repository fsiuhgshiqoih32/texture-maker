//! Updating from a release that a small server on this computer hands out.
use std::io::{Read, Write};
use texmaker::update::{self, sha256};

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut list) = (vec![], vec![]);
    for (name, data) in files {
        let mut e = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::fast());
        e.write_all(data).unwrap();
        let packed = e.finish().unwrap();
        let at = out.len() as u32;
        let mut shared = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0];
        for x in [crc32fast::hash(data), packed.len() as u32, data.len() as u32] { shared.extend(x.to_le_bytes()) }
        shared.extend((name.len() as u16).to_le_bytes());
        shared.extend([0, 0]);
        out.extend(b"PK\x03\x04"); out.extend(&shared); out.extend(name.as_bytes()); out.extend(&packed);
        list.extend(b"PK\x01\x02\x14\x00"); list.extend(&shared); list.extend([0u8; 10]); list.extend(at.to_le_bytes()); list.extend(name.as_bytes());
    }
    let at = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0"); for _ in 0..2 { out.extend((files.len() as u16).to_le_bytes()) }
    out.extend((list.len() as u32).to_le_bytes()); out.extend(at.to_le_bytes()); out.extend([0, 0]);
    out
}

fn folder(name: &str) -> std::path::PathBuf {
    let f = std::env::temp_dir().join(format!("texmaker_update_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&f);
    std::fs::create_dir_all(f.join("docs")).unwrap();
    for (n, t) in [("Texture Maker.exe", "old window"), ("texmaker.exe", "old tool"), ("README.md", "old text"), ("my notes.txt", "mine"), ("docs/a.png", "old picture"), ("texmaker.exe.old-123", "older")] { std::fs::write(f.join(n), t).unwrap() }
    f
}

fn text(f: &std::path::Path, n: &str) -> String { std::fs::read_to_string(f.join(n)).unwrap_or_else(|_| "-".into()) }

#[test]
fn checksums_are_right() {
    assert_eq!(sha256(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(sha256(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    assert_eq!(sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
}

#[test]
fn only_newer_versions_count() {
    let list = |v: &str| format!("{}  texture-maker-{v}.mcpb\n{}  texture-maker-{v}-windows.zip\n", "a".repeat(64), "B".repeat(64));
    let is = |v: &str, than: &str| update::read_list(&list(v), than).unwrap().map(|n| n.version);
    assert_eq!(is("1.4.0", "1.3.9"), Some("1.4.0".into()));
    assert_eq!(is("1.10.0", "1.9.9"), Some("1.10.0".into()));
    assert_eq!(is("1.4.0", "1.4.0"), None);
    assert_eq!(is("1.3.0", "1.4.0"), None);
    for bad in ["", "hello", "<html>no such page</html>", "abc  texture-maker-9.0.0-windows.zip", "../../x  texture-maker-../..-windows.zip"] { assert!(update::read_list(bad, "1.0.0").is_err(), "{bad}") }
}

#[test]
fn files_are_replaced_and_yours_stay() {
    let f = folder("good");
    update::put(&zip(&[("Texture Maker 9.0.0/Texture Maker.exe", b"new window"), ("Texture Maker 9.0.0/texmaker.exe", b"new tool"), ("Texture Maker 9.0.0/README.md", b"new text"), ("Texture Maker 9.0.0/docs/b.png", b"new picture")]), &f).unwrap();
    assert_eq!([text(&f, "Texture Maker.exe"), text(&f, "texmaker.exe"), text(&f, "README.md"), text(&f, "docs/b.png"), text(&f, "docs/a.png"), text(&f, "my notes.txt")], ["new window", "new tool", "new text", "new picture", "old picture", "mine"]);
    let left: Vec<_> = std::fs::read_dir(&f).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".old-") || n.ends_with(".new")).collect();
    assert!(left.is_empty(), "{left:?}");
    std::fs::remove_dir_all(f).unwrap();
}

#[test]
fn a_bad_download_changes_nothing() {
    let good: [(&str, &[u8]); 2] = [("T/Texture Maker.exe", b"new window"), ("T/texmaker.exe", b"new tool")];
    let mut broken = zip(&good);
    broken[60] ^= 0x55;
    let whole = zip(&good);
    let f = folder("bad");
    for z in [vec![], b"hello".to_vec(), broken, whole[..whole.len() - 30].to_vec(), zip(&good[..1]), zip(&[good[0], good[1], ("T/../../outside.txt", b"x")]), zip(&[good[0], good[1], ("T/C:/outside.txt", b"x")]), zip(&[good[0], good[1], ("T/a\\..\\b", b"x")])] {
        assert!(update::put(&z, &f).is_err());
        assert_eq!([text(&f, "Texture Maker.exe"), text(&f, "texmaker.exe"), text(&f, "README.md")], ["old window", "old tool", "old text"]);
    }
    // One file cannot be replaced: the others go back.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(f.join("texmaker.exe")).unwrap();
        assert!(update::put(&whole, &f).is_err());
        drop(held);
        assert_eq!([text(&f, "Texture Maker.exe"), text(&f, "texmaker.exe")], ["old window", "old tool"]);
        assert!(!f.join("Texture Maker.exe.new").exists() && !f.join("texmaker.exe.new").exists());
    }
    std::fs::remove_dir_all(f).unwrap();
}

#[test]
#[cfg(all(windows, feature = "drive"))]
fn the_whole_way() {
    let file = zip(&[("T/Texture Maker.exe", &vec![7u8; 900_000]), ("T/texmaker.exe", b"new tool")]);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    unsafe { std::env::set_var("TEXMAKER_UPDATES", format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())) };
    let list = |sum: &str| format!("{sum}  texture-maker-9.8.7-windows.zip\n").into_bytes();
    let answers = [Some(list(&sha256(&file))), Some(file.clone()), Some(list(&"0".repeat(64))), Some(file.clone()), None];
    let server = std::thread::spawn(move || answers.into_iter().map(|a| {
        let (mut c, _) = listener.accept().unwrap();
        let mut ask = [0u8; 4096];
        let n = c.read(&mut ask).unwrap();
        match a { Some(a) => { write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", a.len()).unwrap(); let _ = c.write_all(&a); } None => write!(c, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap() }
        String::from_utf8_lossy(&ask[..n]).lines().next().unwrap().to_string()
    }).collect::<Vec<_>>());
    let new = update::look().unwrap().unwrap();
    assert_eq!(new.version, "9.8.7");
    let seen = std::cell::Cell::new(0.0);
    assert_eq!(update::fetch(&new, |x| { seen.set(x); true }).unwrap(), file);
    assert_eq!(seen.get(), 1.0);
    let wrong = update::look().unwrap().unwrap();
    assert!(update::fetch(&wrong, |_| true).unwrap_err().contains("damaged"));
    assert!(update::look().unwrap_err().contains("404"));
    let asked = server.join().unwrap();
    assert!(asked[0].starts_with("GET /SHA256SUMS.txt") && asked[1].starts_with("GET /texture-maker-9.8.7-windows.zip"), "{asked:?}");
}
