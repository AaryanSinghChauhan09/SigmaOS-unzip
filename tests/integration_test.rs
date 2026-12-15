use sigmaos_unzip::*;
use std::io::Write;

/// Build a minimal ZIP in memory (store + deflate entries).
fn build_zip() -> Vec<u8> {
    let mut out = Vec::new();
    let mut centrals = Vec::new();
    let entries: Vec<(&str, &[u8], u16)> = vec![
        ("hello.txt", b"hello world".as_slice(), 0),
        ("dir/", b"".as_slice(), 0),
    ];
    // deflate entry
    let raw = b"deflated content here".as_slice();
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(raw).unwrap();
    let deflated = enc.finish().unwrap();
    let all: Vec<(String, Vec<u8>, u16)> = entries
        .into_iter()
        .map(|(n, d, m)| (n.to_string(), d.to_vec(), m))
        .chain(std::iter::once(("data.bin".to_string(), deflated, 8u16)))
        .collect();
    let raw_map: Vec<Vec<u8>> = vec![
        b"hello world".to_vec(),
        Vec::new(),
        b"deflated content here".to_vec(),
    ];

    for (i, (name, comp, method)) in all.iter().enumerate() {
        let offset = out.len() as u32;
        let crc = crc32(&raw_map[i]);
        // local header
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&20u16.to_le_bytes()); // version
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&(raw_map[i].len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(comp);
        // central header
        centrals.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        centrals.extend_from_slice(&20u16.to_le_bytes()); // version made by
        centrals.extend_from_slice(&20u16.to_le_bytes()); // version needed
        centrals.extend_from_slice(&0u16.to_le_bytes()); // flags
        centrals.extend_from_slice(&method.to_le_bytes());
        centrals.extend_from_slice(&0u16.to_le_bytes());
        centrals.extend_from_slice(&0u16.to_le_bytes());
        centrals.extend_from_slice(&crc.to_le_bytes());
        centrals.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        centrals.extend_from_slice(&(raw_map[i].len() as u32).to_le_bytes());
        centrals.extend_from_slice(&(name.len() as u16).to_le_bytes());
        centrals.extend_from_slice(&0u16.to_le_bytes()); // extra
        centrals.extend_from_slice(&0u16.to_le_bytes()); // comment
        centrals.extend_from_slice(&0u16.to_le_bytes()); // disk
        centrals.extend_from_slice(&0u16.to_le_bytes()); // int attrs
        centrals.extend_from_slice(&0u32.to_le_bytes()); // ext attrs
        centrals.extend_from_slice(&offset.to_le_bytes());
        centrals.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&centrals);
    let cd_size = centrals.len() as u32;
    // EOCD
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(all.len() as u16).to_le_bytes());
    out.extend_from_slice(&(all.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn parses_entries() {
    let zip = build_zip();
    let entries = parse_central_directory(&zip).unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].name, "hello.txt");
    assert_eq!(entries[2].method, 8);
    assert!(entries[1].is_dir());
}

#[test]
fn extracts_store_and_deflate() {
    let zip = build_zip();
    let entries = parse_central_directory(&zip).unwrap();
    assert_eq!(extract_entry(&zip, &entries[0]).unwrap(), b"hello world");
    assert_eq!(
        extract_entry(&zip, &entries[2]).unwrap(),
        b"deflated content here"
    );
}

#[test]
fn crc32_known() {
    // CRC-32("123456789") = 0xCBF43926
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn rejects_non_zip() {
    assert!(matches!(
        parse_central_directory(b"not a zip"),
        Err(ComponentError::NotZip(_))
    ));
}

#[test]
fn safe_join_blocks_traversal() {
    assert!(safe_join(std::path::Path::new("/tmp/x"), "../evil").is_err());
    assert!(safe_join(std::path::Path::new("/tmp/x"), "/abs").is_err());
    assert!(safe_join(std::path::Path::new("/tmp/x"), "ok/f.txt").is_ok());
}

#[test]
fn extract_to_dir() {
    let zip = build_zip();
    let dir = std::env::temp_dir().join(format!("unzip{}", std::process::id()));
    let opts = UnzipOptions {
        dest: Some(dir.clone()),
        overwrite: true,
        ..Default::default()
    };
    let (done, _) = extract(&zip, &opts).unwrap();
    assert_eq!(done, 3);
    assert_eq!(
        std::fs::read(dir.join("hello.txt")).unwrap(),
        b"hello world"
    );
    assert_eq!(
        std::fs::read(dir.join("data.bin")).unwrap(),
        b"deflated content here"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
