//! Bencode primitives the pure parsers share.
//!
//! These read raw bytes and keep nothing but the value they return, so the add
//! dialog can inspect what a `.torrent` carries before anything is uploaded
//! (FR-075).

use bendy::value::Value as Bencode;

fn bencode_bytes(value: &Bencode<'_>) -> Option<Vec<u8>> {
    match value {
        Bencode::Bytes(bytes) => Some(bytes.to_vec()),
        _ => None,
    }
}

pub(crate) fn bencode_text(value: &Bencode<'_>) -> Option<String> {
    bencode_bytes(value).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn bencode_dict_get<'a>(dict: &'a Bencode<'a>, key: &[u8]) -> Option<&'a Bencode<'a>> {
    match dict {
        Bencode::Dict(map) => map.get(key),
        _ => None,
    }
}

/// Skip one bencoded value and return the offset just past it.
fn skip_bencode(bytes: &[u8], mut index: usize) -> Option<usize> {
    match *bytes.get(index)? {
        b'i' => {
            let end = bytes[index..].iter().position(|byte| *byte == b'e')? + index;
            Some(end + 1)
        }
        b'l' | b'd' => {
            index += 1;
            loop {
                if *bytes.get(index)? == b'e' {
                    return Some(index + 1);
                }
                index = skip_bencode(bytes, index)?;
            }
        }
        b'0'..=b'9' => {
            let colon = bytes[index..].iter().position(|byte| *byte == b':')? + index;
            let length: usize = std::str::from_utf8(&bytes[index..colon])
                .ok()?
                .parse()
                .ok()?;
            Some(colon + 1 + length)
        }
        _ => None,
    }
}

/// The byte range of the top-level info dictionary, whose SHA-1 is the hash.
pub(crate) fn info_span(bytes: &[u8]) -> Option<(usize, usize)> {
    if *bytes.first()? != b'd' {
        return None;
    }
    let mut index = 1;
    loop {
        if *bytes.get(index)? == b'e' {
            return None;
        }
        let colon = bytes[index..].iter().position(|byte| *byte == b':')? + index;
        let length: usize = std::str::from_utf8(&bytes[index..colon])
            .ok()?
            .parse()
            .ok()?;
        let key = bytes.get(colon + 1..colon + 1 + length)?;
        let value_start = colon + 1 + length;
        let value_end = skip_bencode(bytes, value_start)?;
        if key == b"info" {
            return Some((value_start, value_end));
        }
        index = value_end;
    }
}

/// Lower-case hex of a byte slice.
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub(crate) fn base32_decode(input: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut buffer: u64 = 0;
    let mut bits = 0;
    let mut out = Vec::new();
    for character in input.bytes() {
        let upper = character.to_ascii_uppercase();
        if upper == b'=' {
            break;
        }
        let value = ALPHABET.iter().position(|item| *item == upper)? as u64;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}
