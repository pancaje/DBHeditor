//! Core logic for reading, editing, and writing Detroit: Become Human `.qdsav`
//! save files (Quantic Dream engine).
//!
//! Container format: `[u32 LE uncompressed_size][zlib stream]`.
//! Payload: a serialized object graph of named variables.
//!
//! Safety guarantee: Internal pointers in `.qdsav` rely on absolute byte offsets.
//! This module only performs fixed-width in-place scalar writes (1 or 4 bytes),
//! preserving total payload length and preventing file corruption or crashes.

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::Path;

/// Serialization tag that immediately precedes a scalar variable's value.
const SCALAR_TAG: &[u8] = &[0x2b, 0x09, 0x22, 0x90];

/// A typed scalar value stored in a variable node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scalar {
    Bool(bool),
    Int(i32),
    Float(f32),
}

impl Scalar {
    fn type_nibble(self) -> u8 {
        match self {
            Scalar::Bool(_) => 0x2f,
            Scalar::Int(_) => 0x5f,
            Scalar::Float(_) => 0x7f,
        }
    }
}

/// A discovered scalar variable inside a `.qdsav` payload.
#[derive(Clone, Debug, PartialEq)]
pub struct DiscoveredScalar {
    pub name: String,
    pub value: Scalar,
    pub offset: usize,
}

/// Curated quick-access variables for Connor's deviancy path.
pub struct QuickVar {
    pub var: &'static str,
    pub label: &'static str,
    pub help: &'static str,
}

pub const QUICK_VARS: &[QuickVar] = &[
    QuickVar {
        var: "GM 0000XJaugeConnorDeviance",
        label: "Connor Software Instability (Flowchart Gauge)",
        help: "Controls dialogue branching for Connor. Negative = machine, positive = deviant (100 unlocks deviant choices).",
    },
    QuickVar {
        var: "GM bPlayerDeviant",
        label: "Connor Has Become Deviant (Flowchart Flag)",
        help: "Global flowchart boolean indicating Connor has deviated.",
    },
    QuickVar {
        var: "TEMPbConnorDeviantUnlocked",
        label: "Unlock Deviant Option (Scene Flag)",
        help: "Scene-local flag present in specific chapters.",
    },
    QuickVar {
        var: "bIsDeviant",
        label: "Connor Is Deviant (State Flag)",
        help: "Internal character state flag.",
    },
];

/// Read and decompress a `.qdsav` file into its raw payload bytes.
pub fn read_qdsav(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let raw = std::fs::read(path)?;
    if raw.len() < 6 {
        return Err(err("File is too small to be a valid .qdsav"));
    }
    let declared = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    if raw[4] != 0x78 {
        return Err(err("Missing zlib header (byte 4 != 0x78) — not a recognized .qdsav"));
    }
    let mut dec = ZlibDecoder::new(&raw[4..]);
    let mut payload = Vec::with_capacity(declared);
    dec.read_to_end(&mut payload)?;
    Ok(payload)
}

/// Compress `payload` and write it back in `.qdsav` container form.
pub fn write_qdsav(path: impl AsRef<Path>, payload: &[u8]) -> std::io::Result<()> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::new(9));
    enc.write_all(payload)?;
    let compressed = enc.finish()?;
    let mut out = Vec::with_capacity(compressed.len() + 4);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&compressed);
    std::fs::write(path, &out)
}

/// Scan the payload for all named scalar variables (`[u32 len][ASCII name]...<TYPE>[2b 09 22 90][value]`).
pub fn scan_all_scalars(payload: &[u8]) -> Vec<DiscoveredScalar> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    let mut pos = 0;

    while let Some(rel) = find_sub(&payload[pos..], SCALAR_TAG) {
        let tag_pos = pos + rel;
        pos = tag_pos + SCALAR_TAG.len();

        if tag_pos < 10 {
            continue;
        }
        let nibble = payload[tag_pos - 1];
        if !matches!(nibble, 0x2f | 0x5f | 0x7f) {
            continue;
        }
        let vpos = tag_pos + SCALAR_TAG.len();
        let width = if nibble == 0x2f { 1 } else { 4 };
        if vpos + width > payload.len() {
            continue;
        }

        // Search backwards up to 80 bytes for a length-prefixed ASCII variable name.
        let search_start = tag_pos.saturating_sub(80);
        let mut found_name: Option<String> = None;

        for candidate in search_start..tag_pos.saturating_sub(6) {
            let nlen = u32::from_le_bytes([
                payload[candidate],
                payload[candidate + 1],
                payload[candidate + 2],
                payload[candidate + 3],
            ]) as usize;

            if !(3..=64).contains(&nlen) {
                continue;
            }
            let name_start = candidate + 4;
            let name_end = name_start + nlen;
            if name_end + 4 > tag_pos || tag_pos - name_end > 40 {
                continue;
            }
            let slice = &payload[name_start..name_end];
            if slice.iter().all(|&b| b.is_ascii_graphic() || b == b' ') {
                if let Ok(s) = std::str::from_utf8(slice) {
                    if s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '$') {
                        found_name = Some(s.to_string());
                        break;
                    }
                }
            }
        }

        if let Some(name) = found_name {
            let value = match nibble {
                0x2f => Scalar::Bool(payload[vpos] != 0),
                0x5f => Scalar::Int(i32::from_le_bytes(payload[vpos..vpos + 4].try_into().unwrap())),
                0x7f => Scalar::Float(f32::from_le_bytes(payload[vpos..vpos + 4].try_into().unwrap())),
                _ => continue,
            };
            if seen.insert(name.clone()) {
                results.push(DiscoveredScalar {
                    name,
                    value,
                    offset: vpos,
                });
            }
        }
    }

    results.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    results
}

/// Locate a scalar variable's value offset and type tag.
fn find_scalar(payload: &[u8], var_name: &str) -> Option<(usize, u8)> {
    let name = var_name.as_bytes();
    let mut from = 0;
    while let Some(rel) = find_sub(&payload[from..], name) {
        let name_end = from + rel + name.len();
        if let Some(tag) = find_sub(&payload[name_end..(name_end + 40).min(payload.len())], SCALAR_TAG) {
            let tag_pos = name_end + tag;
            let nibble = payload[tag_pos - 1];
            if matches!(nibble, 0x2f | 0x5f | 0x7f) {
                let vpos = tag_pos + SCALAR_TAG.len();
                let width = if nibble == 0x2f { 1 } else { 4 };
                if vpos + width <= payload.len() {
                    return Some((vpos, nibble));
                }
            }
        }
        from = name_end;
    }
    None
}

/// Read a scalar variable by name if present.
pub fn read_scalar(payload: &[u8], var_name: &str) -> Option<Scalar> {
    let (vpos, nibble) = find_scalar(payload, var_name)?;
    Some(match nibble {
        0x2f => Scalar::Bool(payload[vpos] != 0),
        0x5f => Scalar::Int(i32::from_le_bytes(payload[vpos..vpos + 4].try_into().ok()?)),
        0x7f => Scalar::Float(f32::from_le_bytes(payload[vpos..vpos + 4].try_into().ok()?)),
        _ => return None,
    })
}

/// Overwrite a scalar variable by name (fixed width — always offset-safe).
pub fn set_scalar(payload: &mut [u8], var_name: &str, value: Scalar) -> std::io::Result<()> {
    let (vpos, nibble) = find_scalar(payload, var_name).ok_or_else(|| err("Variable not present in this save"))?;
    if nibble != value.type_nibble() {
        return Err(err("Stored type does not match the value being written"));
    }
    write_scalar_bytes(payload, vpos, value);
    Ok(())
}

/// Overwrite a scalar variable directly at its known byte offset (fixed width — always offset-safe).
pub fn set_scalar_at(payload: &mut [u8], offset: usize, value: Scalar) -> std::io::Result<()> {
    let width = if matches!(value, Scalar::Bool(_)) { 1 } else { 4 };
    if offset + width > payload.len() {
        return Err(err("Scalar offset out of bounds"));
    }
    write_scalar_bytes(payload, offset, value);
    Ok(())
}

fn write_scalar_bytes(payload: &mut [u8], offset: usize, value: Scalar) {
    match value {
        Scalar::Bool(b) => payload[offset] = b as u8,
        Scalar::Int(i) => payload[offset..offset + 4].copy_from_slice(&i.to_le_bytes()),
        Scalar::Float(f) => payload[offset..offset + 4].copy_from_slice(&f.to_le_bytes()),
    }
}

fn err(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg)
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scalar_prop(name: &str, nibble: u8, value: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&(name.len() as u32).to_le_bytes());
        v.extend_from_slice(name.as_bytes());
        v.extend_from_slice(&[0xff, 0xff, 0xff, nibble]);
        v.extend_from_slice(SCALAR_TAG);
        v.extend_from_slice(value);
        v
    }

    #[test]
    fn scan_and_edit_preserves_length() {
        let mut payload = vec![0x00u8; 8];
        payload.extend(scalar_prop("GM 0000XJaugeHank", 0x7f, &(-25.0f32).to_le_bytes()));
        payload.extend(scalar_prop("GM bPlayerDeviant", 0x2f, &[0]));
        let tail = vec![0x99u8; 8];
        payload.extend(&tail);
        let original_len = payload.len();

        let vars = scan_all_scalars(&payload);
        assert_eq!(vars.len(), 2);

        let hank = vars.iter().find(|v| v.name == "GM 0000XJaugeHank").unwrap();
        set_scalar_at(&mut payload, hank.offset, Scalar::Float(100.0)).unwrap();

        assert_eq!(read_scalar(&payload, "GM 0000XJaugeHank"), Some(Scalar::Float(100.0)));
        assert_eq!(payload.len(), original_len);
        assert_eq!(&payload[payload.len() - 8..], &tail[..]);
    }
}