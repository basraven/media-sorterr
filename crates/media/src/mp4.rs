//! Minimal, dependency-free ISO-BMFF/MP4/QuickTime box reader.
//!
//! We only need the movie header (`mvhd`), track header (`tkhd`), handler
//! (`hdlr`), and first sample description (`stsd`) to report creation time,
//! duration, dimensions, and a codec fourcc. Frame-level analysis is explicitly
//! out of scope for the pure-Rust default path.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, NaiveDateTime, Utc};

const MAX_MOOV_BYTES: u64 = 64 * 1024 * 1024;
const QUICKTIME_EPOCH_OFFSET: i64 = 2_082_844_800; // 1904-01-01 -> 1970-01-01

#[derive(Debug, Clone, Default)]
pub struct MovieInfo {
    pub creation_time: Option<NaiveDateTime>,
    pub duration_ms: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codec: Option<String>,
    pub container: Option<String>,
}

struct Child<'a> {
    kind: [u8; 4],
    body: &'a [u8],
}

fn children(data: &[u8]) -> Vec<Child<'_>> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + 8 <= data.len() {
        let size = u32::from_be_bytes(data[offset..offset + 4].try_into().unwrap()) as u64;
        let kind: [u8; 4] = data[offset + 4..offset + 8].try_into().unwrap();
        let (size, header) = match size {
            0 => ((data.len() - offset) as u64, 8usize),
            1 => {
                if offset + 16 > data.len() {
                    break;
                }
                let large = u64::from_be_bytes(data[offset + 8..offset + 16].try_into().unwrap());
                (large, 16usize)
            }
            n => (n, 8usize),
        };
        if size < header as u64 || offset + size as usize > data.len() {
            break;
        }
        let body = &data[offset + header..offset + size as usize];
        out.push(Child { kind, body });
        offset += size as usize;
    }
    out
}

pub fn read_movie(path: &Path) -> Result<MovieInfo> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let len = file.metadata()?.len();
    let mut reader = BufReader::new(file);
    let mut pos = 0u64;
    let mut moov: Option<Vec<u8>> = None;
    while pos + 8 <= len {
        reader.seek(SeekFrom::Start(pos))?;
        let mut header = [0u8; 8];
        if reader.read_exact(&mut header).is_err() {
            break;
        }
        let size32 = u32::from_be_bytes(header[0..4].try_into().unwrap());
        let kind: [u8; 4] = header[4..8].try_into().unwrap();
        let (size, header_len) = match size32 {
            0 => (len - pos, 8u64),
            1 => {
                let mut large = [0u8; 8];
                reader.read_exact(&mut large)?;
                (u64::from_be_bytes(large), 16u64)
            }
            n => (n as u64, 8u64),
        };
        if size < header_len || pos.saturating_add(size) > len {
            break;
        }
        let body_len = size - header_len;
        if &kind == b"moov" {
            if body_len > MAX_MOOV_BYTES {
                bail!("moov box is implausibly large: {body_len} bytes");
            }
            let mut body = vec![0u8; body_len as usize];
            reader.read_exact(&mut body)?;
            moov = Some(body);
            break;
        }
        pos = pos.saturating_add(size);
    }
    let Some(moov) = moov else {
        bail!("no moov box found (unsupported or fragmented container)");
    };
    let container = Some(match path.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("mov") => "quicktime".to_string(),
        _ => "mp4".to_string(),
    });
    let mut info = MovieInfo {
        container,
        ..Default::default()
    };
    parse_moov(&moov, &mut info);
    Ok(info)
}

fn parse_moov(moov: &[u8], info: &mut MovieInfo) {
    for child in children(moov) {
        match &child.kind {
            b"mvhd" => parse_mvhd(child.body, info),
            b"trak" => parse_trak(child.body, info),
            _ => {}
        }
    }
}

fn parse_mvhd(body: &[u8], info: &mut MovieInfo) {
    if body.len() < 20 {
        return;
    }
    let version = body[0];
    let (creation, timescale, duration) = if version == 1 {
        if body.len() < 32 {
            return;
        }
        (
            u64::from_be_bytes(body[4..12].try_into().unwrap()),
            u32::from_be_bytes(body[20..24].try_into().unwrap()),
            u64::from_be_bytes(body[24..32].try_into().unwrap()),
        )
    } else {
        (
            u32::from_be_bytes(body[4..8].try_into().unwrap()) as u64,
            u32::from_be_bytes(body[12..16].try_into().unwrap()),
            u32::from_be_bytes(body[16..20].try_into().unwrap()) as u64,
        )
    };
    if creation > 0 {
        let unix = creation as i64 - QUICKTIME_EPOCH_OFFSET;
        info.creation_time = DateTime::<Utc>::from_timestamp(unix, 0).map(|d| d.naive_utc());
    }
    if timescale > 0 && duration > 0 {
        info.duration_ms = Some((duration.saturating_mul(1000)) / timescale as u64);
    }
}

fn parse_trak(body: &[u8], info: &mut MovieInfo) {
    let mut width = None;
    let mut height = None;
    let mut handler: Option<[u8; 4]> = None;
    let mut codec = None;
    for child in children(body) {
        match &child.kind {
            b"tkhd" => {
                let (w, h) = parse_tkhd(child.body);
                if w > 0 && h > 0 {
                    width = Some(w);
                    height = Some(h);
                }
            }
            b"mdia" => {
                for mdia in children(child.body) {
                    match &mdia.kind {
                        b"hdlr" => {
                            if mdia.body.len() >= 12 {
                                handler = Some(mdia.body[8..12].try_into().unwrap());
                            }
                        }
                        b"minf" => {
                            for minf in children(mdia.body) {
                                if &minf.kind == b"stbl" {
                                    for stbl in children(minf.body) {
                                        if &stbl.kind == b"stsd" {
                                            codec = parse_stsd(stbl.body);
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if handler == Some(*b"vide") {
        if width.is_some() {
            info.width = width;
            info.height = height;
        }
        if codec.is_some() {
            info.codec = codec;
        }
    } else if info.codec.is_none() {
        info.codec = codec;
    }
}

fn parse_tkhd(body: &[u8]) -> (u32, u32) {
    // width/height are the final two 16.16 fixed-point fields of tkhd.
    if body.len() < 8 {
        return (0, 0);
    }
    let len = body.len();
    let width = u32::from_be_bytes(body[len - 8..len - 4].try_into().unwrap());
    let height = u32::from_be_bytes(body[len - 4..len].try_into().unwrap());
    (width / 65_536, height / 65_536)
}

fn parse_stsd(body: &[u8]) -> Option<String> {
    // version/flags (4) + entry_count (4) + first sample entry (size 4 + fourcc 4)
    if body.len() < 16 {
        return None;
    }
    let fourcc = &body[12..16];
    if fourcc.iter().all(|b| *b == 0) {
        return None;
    }
    Some(String::from_utf8_lossy(fourcc).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn parses_synthetic_mvhd_and_tkhd() {
        let mut mvhd = vec![0u8; 100];
        mvhd[0] = 0; // version 0
        mvhd[4..8].copy_from_slice(&(QUICKTIME_EPOCH_OFFSET as u32 + 1_700_000_000).to_be_bytes());
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&5000u32.to_be_bytes());

        let mut tkhd = vec![0u8; 92];
        tkhd[84..88].copy_from_slice(&(1920u32 * 65536).to_be_bytes());
        tkhd[88..92].copy_from_slice(&(1080u32 * 65536).to_be_bytes());

        let hdlr = {
            let mut body = vec![0u8; 24];
            body[8..12].copy_from_slice(b"vide");
            boxed(b"hdlr", &body)
        };
        let stsd_body = {
            let mut body = vec![0u8; 16];
            body[12..16].copy_from_slice(b"avc1");
            body
        };
        let stsd = boxed(b"stsd", &stsd_body);
        let stbl = boxed(b"stbl", &stsd);
        let minf = boxed(b"minf", &stbl);
        let mut mdia_body = hdlr;
        mdia_body.extend_from_slice(&minf);
        let mdia = boxed(b"mdia", &mdia_body);

        let mut trak_body = boxed(b"tkhd", &tkhd);
        trak_body.extend_from_slice(&mdia);
        let trak = boxed(b"trak", &trak_body);

        let mut moov = boxed(b"mvhd", &mvhd);
        moov.extend_from_slice(&trak);

        let mut info = MovieInfo::default();
        parse_moov(&moov, &mut info);
        assert_eq!(info.duration_ms, Some(5000));
        assert_eq!(info.width, Some(1920));
        assert_eq!(info.height, Some(1080));
        assert_eq!(info.codec.as_deref(), Some("avc1"));
        assert!(info.creation_time.is_some());
    }
}
