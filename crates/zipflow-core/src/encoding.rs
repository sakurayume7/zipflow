//! Chinese-friendly ZIP filename decoding.
//!
//! The ZIP format stores a UTF-8 flag; when it is absent (common for archives
//! created by WinRAR / 7-Zip on Chinese Windows), entry names are raw GBK bytes.
//! Many ZIP readers decode those bytes with CP437, producing mojibake like
//! `ÖÐÎÄ.txt`. We recover the original bytes by round-tripping through CP437
//! and then pick the encoding that best fits the whole archive (not per entry).

use encoding_rs::{BIG5, Encoding, EUC_KR, GBK, SHIFT_JIS, UTF_8, WINDOWS_1252};

/// CP437 upper half (0x80..=0xFF). `encoding_rs` has no CP437 encoding.
const CP437_HIGH: [char; 128] = [
    '\u{00C7}', '\u{00FC}', '\u{00E9}', '\u{00E2}', '\u{00E4}', '\u{00E0}', '\u{00E5}', '\u{00E7}',
    '\u{00EA}', '\u{00EB}', '\u{00E8}', '\u{00EF}', '\u{00EE}', '\u{00EC}', '\u{00C4}', '\u{00C5}',
    '\u{00C9}', '\u{00E6}', '\u{00C6}', '\u{00F4}', '\u{00F6}', '\u{00F2}', '\u{00FB}', '\u{00F9}',
    '\u{00FF}', '\u{00D6}', '\u{00DC}', '\u{00A2}', '\u{00A3}', '\u{00A5}', '\u{20A7}', '\u{0192}',
    '\u{00E1}', '\u{00ED}', '\u{00F3}', '\u{00FA}', '\u{00F1}', '\u{00D1}', '\u{00AA}', '\u{00BA}',
    '\u{00BF}', '\u{2310}', '\u{00AC}', '\u{00BD}', '\u{00BC}', '\u{00A1}', '\u{00AB}', '\u{00BB}',
    '\u{2591}', '\u{2592}', '\u{2593}', '\u{2502}', '\u{2524}', '\u{2561}', '\u{2562}', '\u{2556}',
    '\u{2555}', '\u{2563}', '\u{2551}', '\u{2557}', '\u{255D}', '\u{255C}', '\u{255B}', '\u{2510}',
    '\u{2514}', '\u{2534}', '\u{252C}', '\u{251C}', '\u{2500}', '\u{253C}', '\u{255E}', '\u{255F}',
    '\u{255A}', '\u{2554}', '\u{2569}', '\u{2566}', '\u{2560}', '\u{2550}', '\u{256C}', '\u{2567}',
    '\u{2568}', '\u{2564}', '\u{2565}', '\u{2559}', '\u{2558}', '\u{2552}', '\u{2553}', '\u{256B}',
    '\u{256A}', '\u{2518}', '\u{250C}', '\u{2588}', '\u{2584}', '\u{258C}', '\u{2590}', '\u{2580}',
    '\u{03B1}', '\u{00DF}', '\u{0393}', '\u{03C0}', '\u{03A3}', '\u{03C3}', '\u{00B5}', '\u{03C4}',
    '\u{03A6}', '\u{0398}', '\u{03A9}', '\u{03B4}', '\u{221E}', '\u{03C6}', '\u{03B5}', '\u{2229}',
    '\u{2261}', '\u{00B1}', '\u{2265}', '\u{2264}', '\u{2320}', '\u{2321}', '\u{00F7}', '\u{2248}',
    '\u{00B0}', '\u{2219}', '\u{00B7}', '\u{221A}', '\u{207F}', '\u{00B2}', '\u{25A0}', '\u{00A0}',
];

fn cp437_char(byte: u8) -> char {
    if byte < 0x80 {
        byte as char
    } else {
        CP437_HIGH[(byte - 0x80) as usize]
    }
}

pub fn decode_cp437(raw: &[u8]) -> String {
    raw.iter().copied().map(cp437_char).collect()
}

/// Encode back to CP437 bytes; returns `None` if any character is unmappable.
pub fn encode_cp437(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if (ch as u32) < 0x80 {
            out.push(ch as u8);
        } else {
            let pos = CP437_HIGH.iter().position(|&c| c == ch)?;
            out.push((pos + 0x80) as u8);
        }
    }
    Some(out)
}

/// Decode a raw entry-name byte slice with the chosen encoding (`None` = CP437).
pub fn decode_zip_name(raw: &[u8], encoding: Option<&'static Encoding>) -> String {
    match encoding {
        None => decode_cp437(raw),
        Some(enc) => {
            let (cow, had_errors) = enc.decode_without_bom_handling(raw);
            if had_errors && enc == UTF_8 {
                let (cow, _) = GBK.decode_without_bom_handling(raw);
                return cow.into_owned();
            }
            cow.into_owned()
        }
    }
}

/// Choose the most plausible encoding for the whole set of raw entry names.
/// `None` means CP437 (the ZIP spec default).
pub fn detect_zip_encoding(raw_names: &[Vec<u8>]) -> Option<&'static Encoding> {
    let non_ascii: Vec<&Vec<u8>> = raw_names
        .iter()
        .filter(|n| n.iter().any(|&b| b >= 0x80))
        .collect();
    if non_ascii.is_empty() {
        return None;
    }

    if non_ascii.iter().all(|n| std::str::from_utf8(n).is_ok()) {
        return Some(UTF_8);
    }

    let candidates: [&'static Encoding; 5] = [GBK, BIG5, SHIFT_JIS, EUC_KR, WINDOWS_1252];
    let mut best: Option<(&'static Encoding, i32)> = None;
    for enc in candidates {
        let total: i32 = non_ascii
            .iter()
            .map(|n| {
                let (text, _) = enc.decode_without_bom_handling(n);
                score_decoded(&text)
            })
            .sum();
        if best.map_or(true, |(_, s)| total > s) {
            best = Some((enc, total));
        }
    }

    best.filter(|(_, score)| *score > 0).map(|(enc, _)| enc)
}

fn score_decoded(text: &str) -> i32 {
    let mut score = 0;
    for ch in text.chars() {
        if ch == '\u{FFFD}' {
            score -= 100;
        } else if ch.is_ascii_graphic() || ch == ' ' {
            score += 1;
        } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
            score += 6;
        } else if ('\u{3040}'..='\u{30FF}').contains(&ch)
            || ('\u{AC00}'..='\u{D7A3}').contains(&ch)
        {
            score += 4;
        } else if ch.is_control() {
            score -= 30;
        } else {
            score -= 3;
        }
    }
    score
}

/// Recover display names from `zip` crate's `ZipFile::name()` output.
///
/// When the UTF-8 flag is unset the `zip` crate decodes the raw bytes as CP437.
/// If all non-ASCII names can be losslessly encoded back to CP437, we treat them
/// as raw bytes and re-decode with the archive-wide best encoding.
pub fn recover_zip_names(names: &[String]) -> Vec<String> {
    let mut raws: Vec<Vec<u8>> = Vec::with_capacity(names.len());
    for name in names {
        let Some(bytes) = encode_cp437(name) else {
            return names.to_vec();
        };
        raws.push(bytes);
    }
    let Some(enc) = detect_zip_encoding(&raws) else {
        return names.to_vec();
    };
    raws.iter().map(|r| decode_zip_name(r, Some(enc))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_gbk_chinese_names() {
        let (gbk_bytes, _, _) = GBK.encode("中文/测试文档.txt");
        let raw: Vec<u8> = gbk_bytes.into_owned();
        let mojibake = decode_cp437(&raw);
        let recovered = recover_zip_names(&[mojibake]);
        assert_eq!(recovered[0], "中文/测试文档.txt");
    }

    #[test]
    fn keeps_utf8_names() {
        let names = vec!["中文/文档.txt".to_string(), "english.txt".to_string()];
        assert_eq!(recover_zip_names(&names), names);
    }
}
