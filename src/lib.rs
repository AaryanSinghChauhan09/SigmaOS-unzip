//! SigmaOS-unzip — unzip(1)-compatible ZIP archive reader/extractor.
//!
//! Parses the End Of Central Directory record, the central directory,
//! and local file headers; extracts stored (method 0) and deflated
//! (method 8) entries. Supports `-l` listing, `-t` test, `-o`
//! overwrite, `-d dir`, and member selection.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Errors raised by this component.
#[derive(Debug, thiserror::Error)]
pub enum ComponentError {
    /// I/O failure.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// Not a ZIP file.
    #[error("{0}: not a Zip file")]
    NotZip(String),
    /// Unsupported compression method.
    #[error("unsupported compression method {0}")]
    UnsupportedMethod(u16),
    /// CRC mismatch.
    #[error("CRC error for {0}")]
    CrcMismatch(String),
}

/// Result alias.
pub type ComponentResult<T> = Result<T, ComponentError>;

/// One central-directory entry.
#[derive(Debug, Clone)]
pub struct ZipEntry {
    /// Entry name (UTF-8 lossy).
    pub name: String,
    /// Compression method (0=store, 8=deflate).
    pub method: u16,
    /// CRC-32 of uncompressed data.
    pub crc: u32,
    /// Compressed size.
    pub compressed_size: u64,
    /// Uncompressed size.
    pub size: u64,
    /// Local header offset.
    pub local_offset: u64,
    /// External attributes (DOS directory bit etc.).
    pub external_attrs: u32,
}

impl ZipEntry {
    /// True if this entry is a directory.
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/') || (self.external_attrs & 0x10) != 0
    }
}

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes(b[..2].try_into().unwrap_or([0; 2]))
}
fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap_or([0; 4]))
}

/// Find the End Of Central Directory record offset.
pub fn find_eocd(data: &[u8]) -> Option<usize> {
    // EOCD signature 0x06054b50; search backwards within last 64KiB+22.
    let sig = [0x50, 0x4b, 0x05, 0x06];
    let start = data.len().saturating_sub(22 + 65536);
    (start..data.len().saturating_sub(3))
        .rev()
        .find(|&i| &data[i..i + 4] == sig)
}

/// Parse the central directory into entries.
pub fn parse_central_directory(data: &[u8]) -> ComponentResult<Vec<ZipEntry>> {
    let eocd = find_eocd(data).ok_or_else(|| ComponentError::NotZip("missing EOCD".into()))?;
    let count = le16(&data[eocd + 10..]) as usize;
    let cd_offset = le32(&data[eocd + 16..]) as usize;
    let mut entries = Vec::with_capacity(count);
    let mut pos = cd_offset;
    for _ in 0..count {
        if pos + 46 > data.len() || &data[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err(ComponentError::NotZip("bad central header".into()));
        }
        let method = le16(&data[pos + 10..]);
        let crc = le32(&data[pos + 16..]);
        let csize = le32(&data[pos + 20..]) as u64;
        let usize_ = le32(&data[pos + 24..]) as u64;
        let nlen = le16(&data[pos + 28..]) as usize;
        let elen = le16(&data[pos + 30..]) as usize;
        let clen = le16(&data[pos + 32..]) as usize;
        let attrs = le32(&data[pos + 38..]);
        let loff = le32(&data[pos + 42..]) as u64;
        let name_start = pos + 46;
        let name_end = name_start + nlen;
        if name_end > data.len() {
            return Err(ComponentError::NotZip("truncated name".into()));
        }
        let raw = &data[name_start..name_end];
        let name = String::from_utf8_lossy(raw).into_owned();
        entries.push(ZipEntry {
            name,
            method,
            crc,
            compressed_size: csize,
            size: usize_,
            local_offset: loff,
            external_attrs: attrs,
        });
        pos = name_end + elen + clen;
    }
    Ok(entries)
}

/// Read an entry's compressed data slice from the archive.
pub fn entry_data<'a>(data: &'a [u8], e: &ZipEntry) -> ComponentResult<&'a [u8]> {
    let lo = e.local_offset as usize;
    if lo + 30 > data.len() || &data[lo..lo + 4] != [0x50, 0x4b, 0x03, 0x04] {
        return Err(ComponentError::NotZip(format!(
            "bad local header for {}",
            e.name
        )));
    }
    let nlen = le16(&data[lo + 26..]) as usize;
    let elen = le16(&data[lo + 28..]) as usize;
    let start = lo + 30 + nlen + elen;
    let end = start + e.compressed_size as usize;
    if end > data.len() {
        return Err(ComponentError::NotZip(format!(
            "truncated data for {}",
            e.name
        )));
    }
    Ok(&data[start..end])
}

/// CRC-32 (IEEE) implementation.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Decompress one entry to bytes.
pub fn extract_entry(data: &[u8], e: &ZipEntry) -> ComponentResult<Vec<u8>> {
    let comp = entry_data(data, e)?;
    let out = match e.method {
        0 => comp.to_vec(),
        8 => {
            let mut o = Vec::new();
            flate2::read::DeflateDecoder::new(comp).read_to_end(&mut o)?;
            o
        }
        m => return Err(ComponentError::UnsupportedMethod(m)),
    };
    if crc32(&out) != e.crc {
        return Err(ComponentError::CrcMismatch(e.name.clone()));
    }
    Ok(out)
}

/// unzip options.
#[derive(Debug, Clone, Default)]
pub struct UnzipOptions {
    /// Extract to this directory (default: cwd).
    pub dest: Option<PathBuf>,
    /// Overwrite existing files without prompting.
    pub overwrite: bool,
    /// Test only — don't write files.
    pub test: bool,
    /// Quiet.
    pub quiet: bool,
    /// Member name filters.
    pub members: Vec<String>,
}

/// Safe join that refuses `..` escapes.
pub fn safe_join(dest: &Path, name: &str) -> ComponentResult<PathBuf> {
    let rel = Path::new(name);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(ComponentError::NotZip(format!("unsafe path: {name}")));
    }
    Ok(dest.join(rel))
}

/// Extract selected entries; returns (extracted, skipped) counts.
pub fn extract(data: &[u8], opts: &UnzipOptions) -> ComponentResult<(usize, usize)> {
    let entries = parse_central_directory(data)?;
    let dest = opts.dest.clone().unwrap_or_else(|| PathBuf::from("."));
    let mut done = 0usize;
    let mut skipped = 0usize;
    for e in entries {
        if !opts.members.is_empty() && !opts.members.iter().any(|m| e.name.contains(m)) {
            skipped += 1;
            continue;
        }
        let bytes = match extract_entry(data, &e) {
            Ok(b) => b,
            Err(err) => {
                if opts.test {
                    return Err(err);
                }
                eprintln!("unzip: warning: {err}");
                skipped += 1;
                continue;
            }
        };
        if opts.test {
            done += 1;
            continue;
        }
        let path = safe_join(&dest, &e.name)?;
        if e.is_dir() {
            fs::create_dir_all(&path)?;
        } else {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            if path.exists() && !opts.overwrite {
                skipped += 1;
                continue;
            }
            fs::write(&path, &bytes)?;
        }
        done += 1;
    }
    Ok((done, skipped))
}

/// List entries human-readable.
pub fn list_entries(data: &[u8]) -> ComponentResult<Vec<String>> {
    let entries = parse_central_directory(data)?;
    Ok(entries
        .iter()
        .map(|e| {
            let method = match e.method {
                0 => "Stored",
                8 => "Defl:N",
                m => return format!("{:>10}  {:>12}  {}", format!("m{m}"), e.size, e.name),
            };
            format!("{:>10}  {:>12}  {}", method, e.size, e.name)
        })
        .collect())
}
