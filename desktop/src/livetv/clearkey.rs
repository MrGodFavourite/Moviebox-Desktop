//! W3C ClearKey DRM helpers & on-the-fly ISO BMFF (fMP4) CENC/CBCS decryptor.
//!
//! Pure Rust implementation using AES-128-CTR (CENC) and AES-128-CBC (CBCS).
//! Never panics on malformed or truncated MP4 boxes.

use std::collections::HashMap;

use aes::Aes128;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use cbc::cipher::BlockDecryptMut;
use ctr::cipher::{KeyIvInit, StreamCipher};

type Aes128Ctr = ctr::Ctr128BE<Aes128>;
type Aes128CbcDec = cbc::Decryptor<Aes128>;

/// Strips dashes/spaces and validates a 32-hex-char (128-bit) key or KID.
pub fn normalize_hex_key(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\t' | '\r' | '\n'))
        .collect();
    if cleaned.len() == 32 && cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(cleaned.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn decode_hex_16(raw: &str) -> Option<[u8; 16]> {
    let norm = normalize_hex_key(raw)?;
    let bytes = norm.as_bytes();
    let mut out = [0u8; 16];
    for i in 0..16 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
fn hex_to_base64url(hex_str: &str) -> Option<String> {
    let bytes = decode_hex_16(hex_str)?;
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

/// Parses `kid:key` pairs (comma/semicolon separated) or a W3C ClearKey JSON object.
pub fn parse_clearkey_map(raw: &str) -> HashMap<[u8; 16], [u8; 16]> {
    let mut map = HashMap::new();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return map;
    }

    if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(keys) = val.get("keys").and_then(|v| v.as_array()) {
                for entry in keys {
                    if let (Some(kid_b64), Some(k_b64)) = (
                        entry.get("kid").and_then(|v| v.as_str()),
                        entry.get("k").and_then(|v| v.as_str()),
                    ) {
                        if let (Ok(kid), Ok(k)) = (
                            URL_SAFE_NO_PAD.decode(kid_b64.trim_end_matches('=')),
                            URL_SAFE_NO_PAD.decode(k_b64.trim_end_matches('=')),
                        ) {
                            if kid.len() == 16 && k.len() == 16 {
                                let mut kid_arr = [0u8; 16];
                                let mut k_arr = [0u8; 16];
                                kid_arr.copy_from_slice(&kid);
                                k_arr.copy_from_slice(&k);
                                map.insert(kid_arr, k_arr);
                            }
                        }
                    }
                }
            }
        }
        return map;
    }

    for part in trimmed.split([',', ';']) {
        if let Some((kid_s, key_s)) = part.split_once(':') {
            if let (Some(kid), Some(key)) = (decode_hex_16(kid_s), decode_hex_16(key_s)) {
                map.insert(kid, key);
            }
        }
    }
    map
}

#[derive(Debug, Clone)]
struct TrackCryptoInfo {
    scheme: [u8; 4], // b"cenc" or b"cbcs"
    default_iv_size: u8,
    default_kid: [u8; 16],
    default_constant_iv: Option<[u8; 16]>,
    crypt_byte_block: u8,
    skip_byte_block: u8,
}

#[derive(Debug, Clone)]
pub struct Fmp4CencDecryptor {
    keys: HashMap<[u8; 16], [u8; 16]>,
    fallback_key: Option<[u8; 16]>,
    tracks: HashMap<u32, TrackCryptoInfo>,
}

impl Fmp4CencDecryptor {
    pub fn new(keys: HashMap<[u8; 16], [u8; 16]>) -> Self {
        let fallback_key = keys.values().next().copied();
        Self {
            keys,
            fallback_key,
            tracks: HashMap::new(),
        }
    }

    /// Processes an fMP4 init segment (`moov`), recording track crypto metadata
    /// and stripping `pssh` / `sinf` encryption boxes so standard players accept it.
    pub fn process_init_segment(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        for (box_type, payload) in iter_boxes(data) {
            if &box_type == b"moov" {
                let cleaned = self.rewrite_moov(payload);
                pack_box(&mut out, b"moov", &cleaned);
            } else if &box_type != b"pssh" {
                pack_box(&mut out, &box_type, payload);
            }
        }
        if out.is_empty() {
            data.to_vec()
        } else {
            out
        }
    }

    /// Decrypts an fMP4 media segment (`moof` + `mdat`) in-place using parsed `senc` IVs.
    pub fn decrypt_media_segment(&self, data: &[u8]) -> Vec<u8> {
        let boxes: Vec<([u8; 4], &[u8])> = iter_boxes(data).collect();
        let mut out = Vec::with_capacity(data.len());
        let mut pending_senc: Option<(u32, Vec<SampleAux>)> = None;

        for (box_type, payload) in boxes {
            if &box_type == b"moof" {
                let (track_id, aux) = parse_moof_senc(payload, &self.tracks);
                if let Some(tid) = track_id {
                    pending_senc = Some((tid, aux));
                }
                pack_box(&mut out, &box_type, payload);
            } else if &box_type == b"mdat" {
                let mut mdat = payload.to_vec();
                if let Some((tid, aux)) = pending_senc.take() {
                    if let Some(info) = self.tracks.get(&tid) {
                        if let Some(key) = self
                            .keys
                            .get(&info.default_kid)
                            .or(self.fallback_key.as_ref())
                        {
                            decrypt_mdat_samples(&mut mdat, info, key, &aux);
                        }
                    }
                }
                pack_box(&mut out, b"mdat", &mdat);
            } else if &box_type != b"pssh" {
                pack_box(&mut out, &box_type, payload);
            }
        }

        if out.is_empty() {
            data.to_vec()
        } else {
            out
        }
    }

    fn rewrite_moov(&mut self, moov: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(moov.len());
        for (bt, payload) in iter_boxes(moov) {
            if &bt == b"pssh" {
                continue;
            }
            if &bt == b"trak" {
                let rewritten = self.rewrite_trak(payload);
                pack_box(&mut out, b"trak", &rewritten);
            } else {
                pack_box(&mut out, &bt, payload);
            }
        }
        out
    }

    fn rewrite_trak(&mut self, trak: &[u8]) -> Vec<u8> {
        let mut track_id = 0u32;
        for (bt, payload) in iter_boxes(trak) {
            if &bt == b"tkhd" {
                track_id = parse_tkhd_track_id(payload).unwrap_or(0);
            }
        }
        let mut info: Option<TrackCryptoInfo> = None;
        let rewritten = strip_sinf_recursive(trak, &mut info);
        if let Some(crypto) = info {
            if track_id > 0 {
                self.tracks.insert(track_id, crypto);
            }
        }
        rewritten
    }
}

#[derive(Debug, Clone)]
struct SampleAux {
    iv: [u8; 16],
    subsamples: Vec<(u16, u32)>,
    sample_size: Option<u32>,
}

fn iter_boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        if pos + 8 > data.len() {
            return None;
        }
        let size32 = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
        let bt = [data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]];
        let (header_len, total_len) = if size32 == 0 {
            (8usize, data.len() - pos)
        } else if size32 == 1 {
            if pos + 16 > data.len() {
                return None;
            }
            let size64 = u64::from_be_bytes([
                data[pos + 8],
                data[pos + 9],
                data[pos + 10],
                data[pos + 11],
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);
            (16usize, usize::try_from(size64).ok()?)
        } else {
            (8usize, size32 as usize)
        };
        if total_len < header_len || pos.checked_add(total_len)? > data.len() {
            return None;
        }
        let payload = &data[pos + header_len..pos + total_len];
        pos += total_len;
        Some((bt, payload))
    })
}

/// True when `data` has a top-level MP4 box of the given type.
pub fn has_top_level_box(data: &[u8], wanted: &[u8; 4]) -> bool {
    iter_boxes(data).any(|(kind, _)| &kind == wanted)
}

fn pack_box(out: &mut Vec<u8>, bt: &[u8; 4], payload: &[u8]) {
    let total = 8u32.saturating_add(payload.len().min(u32::MAX as usize - 8) as u32);
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(bt);
    out.extend_from_slice(payload);
}

fn parse_tkhd_track_id(payload: &[u8]) -> Option<u32> {
    let version = *payload.first()?;
    let off = if version == 1 { 20 } else { 12 };
    if payload.len() < off + 4 {
        return None;
    }
    Some(u32::from_be_bytes([
        payload[off],
        payload[off + 1],
        payload[off + 2],
        payload[off + 3],
    ]))
}

fn strip_sinf_recursive(data: &[u8], out_info: &mut Option<TrackCryptoInfo>) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (bt, payload) in iter_boxes(data) {
        if matches!(&bt, b"mdia" | b"minf" | b"stbl") {
            let inner = strip_sinf_recursive(payload, out_info);
            pack_box(&mut out, &bt, &inner);
        } else if &bt == b"stsd" && payload.len() >= 8 {
            let mut stsd = payload[..8].to_vec();
            for (entry_bt, entry_payload) in iter_boxes(&payload[8..]) {
                if matches!(&entry_bt, b"encv" | b"enca") {
                    let hdr_len = if &entry_bt == b"encv" {
                        78usize
                    } else {
                        28usize
                    };
                    if entry_payload.len() >= hdr_len {
                        let mut orig_fmt = entry_bt;
                        let mut entry_out = entry_payload[..hdr_len].to_vec();
                        for (sub_bt, sub_p) in iter_boxes(&entry_payload[hdr_len..]) {
                            if &sub_bt == b"sinf" {
                                if let Some((fmt, crypto)) = parse_sinf(sub_p) {
                                    orig_fmt = fmt;
                                    *out_info = Some(crypto);
                                }
                            } else {
                                pack_box(&mut entry_out, &sub_bt, sub_p);
                            }
                        }
                        pack_box(&mut stsd, &orig_fmt, &entry_out);
                        continue;
                    }
                }
                pack_box(&mut stsd, &entry_bt, entry_payload);
            }
            pack_box(&mut out, b"stsd", &stsd);
        } else {
            pack_box(&mut out, &bt, payload);
        }
    }
    out
}

fn parse_sinf(sinf: &[u8]) -> Option<([u8; 4], TrackCryptoInfo)> {
    let mut orig_fmt = *b"avc1";
    let mut scheme = *b"cenc";
    let mut tenc: Option<(u8, [u8; 16], Option<[u8; 16]>, u8, u8)> = None;

    for (bt, p) in iter_boxes(sinf) {
        if &bt == b"frma" && p.len() >= 4 {
            orig_fmt = [p[0], p[1], p[2], p[3]];
        } else if &bt == b"schm" && p.len() >= 8 {
            scheme = [p[4], p[5], p[6], p[7]];
        } else if &bt == b"schi" {
            for (sbt, sp) in iter_boxes(p) {
                if &sbt == b"tenc" && sp.len() >= 24 {
                    let version = sp[0];
                    let crypt_skip = sp[5];
                    let crypt_block = if version >= 1 {
                        (crypt_skip >> 4) & 0x0F
                    } else {
                        0
                    };
                    let skip_block = if version >= 1 { crypt_skip & 0x0F } else { 0 };
                    let iv_size = sp[7];
                    let mut kid = [0u8; 16];
                    kid.copy_from_slice(&sp[8..24]);
                    let const_iv = if iv_size == 0 && sp.len() >= 41 && sp[24] == 16 {
                        let mut iv = [0u8; 16];
                        iv.copy_from_slice(&sp[25..41]);
                        Some(iv)
                    } else {
                        None
                    };
                    tenc = Some((iv_size, kid, const_iv, crypt_block, skip_block));
                }
            }
        }
    }

    let (default_iv_size, default_kid, default_constant_iv, crypt_byte_block, skip_byte_block) =
        tenc?;
    Some((
        orig_fmt,
        TrackCryptoInfo {
            scheme,
            default_iv_size,
            default_kid,
            default_constant_iv,
            crypt_byte_block,
            skip_byte_block,
        },
    ))
}

fn parse_moof_senc(
    moof: &[u8],
    tracks: &HashMap<u32, TrackCryptoInfo>,
) -> (Option<u32>, Vec<SampleAux>) {
    for (bt, payload) in iter_boxes(moof) {
        if &bt != b"traf" {
            continue;
        }
        let mut track_id = None;
        let mut default_sample_size = None;
        let mut trun_sizes: Vec<u32> = Vec::new();
        let mut senc_bytes: Option<&[u8]> = None;

        for (tbt, tp) in iter_boxes(payload) {
            if &tbt == b"tfhd" && tp.len() >= 8 {
                let flags = u32::from_be_bytes([0, tp[1], tp[2], tp[3]]);
                track_id = Some(u32::from_be_bytes([tp[4], tp[5], tp[6], tp[7]]));
                let mut off = 8usize;
                if (flags & 0x01) != 0 {
                    off += 8;
                }
                if (flags & 0x02) != 0 {
                    off += 4;
                }
                if (flags & 0x08) != 0 {
                    off += 4;
                }
                if (flags & 0x10) != 0 && tp.len() >= off + 4 {
                    default_sample_size = Some(u32::from_be_bytes([
                        tp[off],
                        tp[off + 1],
                        tp[off + 2],
                        tp[off + 3],
                    ]));
                }
            } else if &tbt == b"trun" && tp.len() >= 8 {
                trun_sizes = parse_trun_sample_sizes(tp, default_sample_size);
            } else if &tbt == b"senc" {
                senc_bytes = Some(tp);
            }
        }

        if let (Some(tid), Some(senc)) = (track_id, senc_bytes) {
            let iv_size = tracks
                .get(&tid)
                .map(|c| c.default_iv_size as usize)
                .unwrap_or(8);
            let const_iv = tracks
                .get(&tid)
                .and_then(|c| c.default_constant_iv)
                .unwrap_or([0u8; 16]);
            let mut aux = parse_senc(senc, iv_size, const_iv);
            for (i, entry) in aux.iter_mut().enumerate() {
                entry.sample_size = trun_sizes.get(i).copied().or(default_sample_size);
            }
            return (Some(tid), aux);
        }
    }
    (None, Vec::new())
}

fn parse_trun_sample_sizes(trun: &[u8], default_size: Option<u32>) -> Vec<u32> {
    if trun.len() < 8 {
        return Vec::new();
    }
    let flags = u32::from_be_bytes([0, trun[1], trun[2], trun[3]]);
    let count = u32::from_be_bytes([trun[4], trun[5], trun[6], trun[7]]) as usize;
    let mut off = 8usize;
    if (flags & 0x0001) != 0 {
        off += 4; // data_offset
    }
    if (flags & 0x0004) != 0 {
        off += 4; // first_sample_flags
    }
    let has_dur = (flags & 0x0100) != 0;
    let has_size = (flags & 0x0200) != 0;
    let has_flags = (flags & 0x0400) != 0;
    let has_cto = (flags & 0x0800) != 0;

    let mut out = Vec::with_capacity(count.min(4096));
    for _ in 0..count.min(4096) {
        if has_dur {
            off += 4;
        }
        let sz = if has_size {
            if off + 4 > trun.len() {
                break;
            }
            let v = u32::from_be_bytes([trun[off], trun[off + 1], trun[off + 2], trun[off + 3]]);
            off += 4;
            v
        } else {
            default_size.unwrap_or(0)
        };
        if has_flags {
            off += 4;
        }
        if has_cto {
            off += 4;
        }
        out.push(sz);
    }
    out
}

fn parse_senc(senc: &[u8], iv_size: usize, constant_iv: [u8; 16]) -> Vec<SampleAux> {
    if senc.len() < 8 {
        return Vec::new();
    }
    let flags = u32::from_be_bytes([0, senc[1], senc[2], senc[3]]);
    let use_subsamples = (flags & 0x02) != 0;
    let count = u32::from_be_bytes([senc[4], senc[5], senc[6], senc[7]]) as usize;
    let mut off = 8usize;
    let mut out = Vec::with_capacity(count.min(4096));

    for _ in 0..count.min(4096) {
        let mut iv = constant_iv;
        if iv_size > 0 {
            if off + iv_size > senc.len() {
                break;
            }
            iv = [0u8; 16];
            let copy_len = iv_size.min(16);
            iv[..copy_len].copy_from_slice(&senc[off..off + copy_len]);
            off += iv_size;
        }
        let mut subsamples = Vec::new();
        if use_subsamples {
            if off + 2 > senc.len() {
                break;
            }
            let sub_count = u16::from_be_bytes([senc[off], senc[off + 1]]) as usize;
            off += 2;
            for _ in 0..sub_count {
                if off + 6 > senc.len() {
                    break;
                }
                let clear = u16::from_be_bytes([senc[off], senc[off + 1]]);
                let enc = u32::from_be_bytes([
                    senc[off + 2],
                    senc[off + 3],
                    senc[off + 4],
                    senc[off + 5],
                ]);
                off += 6;
                subsamples.push((clear, enc));
            }
        }
        out.push(SampleAux {
            iv,
            subsamples,
            sample_size: None,
        });
    }
    out
}

fn decrypt_mdat_samples(
    mdat: &mut [u8],
    info: &TrackCryptoInfo,
    key: &[u8; 16],
    samples: &[SampleAux],
) {
    let mut offset = 0usize;
    for sample in samples {
        let sample_len = match sample.sample_size {
            Some(sz) if sz > 0 => sz as usize,
            _ => mdat.len().saturating_sub(offset),
        };
        let end = offset.saturating_add(sample_len).min(mdat.len());
        if offset >= end {
            break;
        }
        let slice = &mut mdat[offset..end];
        if &info.scheme == b"cbcs" {
            decrypt_sample_cbcs(
                slice,
                key,
                &sample.iv,
                &sample.subsamples,
                info.crypt_byte_block,
                info.skip_byte_block,
            );
        } else {
            decrypt_sample_cenc(slice, key, &sample.iv, &sample.subsamples);
        }
        offset = end;
    }
}

pub fn decrypt_sample_cenc(
    sample: &mut [u8],
    key: &[u8; 16],
    iv: &[u8; 16],
    subsamples: &[(u16, u32)],
) {
    let mut cipher = Aes128Ctr::new(key.into(), iv.into());
    if subsamples.is_empty() {
        cipher.apply_keystream(sample);
        return;
    }
    let mut pos = 0usize;
    for &(clear, enc) in subsamples {
        pos = pos.saturating_add(clear as usize).min(sample.len());
        let end = pos.saturating_add(enc as usize).min(sample.len());
        if pos < end {
            cipher.apply_keystream(&mut sample[pos..end]);
        }
        pos = end;
    }
}

pub fn decrypt_sample_cbcs(
    sample: &mut [u8],
    key: &[u8; 16],
    iv: &[u8; 16],
    subsamples: &[(u16, u32)],
    crypt_blocks: u8,
    skip_blocks: u8,
) {
    if subsamples.is_empty() {
        decrypt_cbc_pattern(sample, key, iv, crypt_blocks, skip_blocks);
        return;
    }
    let mut pos = 0usize;
    for &(clear, enc) in subsamples {
        pos = pos.saturating_add(clear as usize).min(sample.len());
        let end = pos.saturating_add(enc as usize).min(sample.len());
        if pos < end {
            decrypt_cbc_pattern(&mut sample[pos..end], key, iv, crypt_blocks, skip_blocks);
        }
        pos = end;
    }
}

fn decrypt_cbc_pattern(
    buf: &mut [u8],
    key: &[u8; 16],
    iv: &[u8; 16],
    crypt_blocks: u8,
    skip_blocks: u8,
) {
    let mut dec = Aes128CbcDec::new(key.into(), iv.into());
    let full_blocks = buf.len() / 16;
    if crypt_blocks == 0 || skip_blocks == 0 {
        for block in buf[..full_blocks * 16].chunks_exact_mut(16) {
            dec.decrypt_block_mut(block.into());
        }
        return;
    }
    let pattern_len = (crypt_blocks as usize) + (skip_blocks as usize);
    for (idx, block) in buf[..full_blocks * 16].chunks_exact_mut(16).enumerate() {
        if (idx % pattern_len) < (crypt_blocks as usize) {
            dec.decrypt_block_mut(block.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_and_w3c_clearkey_maps() {
        let map = parse_clearkey_map(
            "00112233-4455-6677-8899-aabbccddeeff:ffeeddccbbaa99887766554433221100",
        );
        assert_eq!(map.len(), 1);

        let kid_b64 = hex_to_base64url("00112233445566778899aabbccddeeff").expect("kid");
        let k_b64 = hex_to_base64url("ffeeddccbbaa99887766554433221100").expect("key");
        let w3c = format!(r#"{{"keys":[{{"kty":"oct","kid":"{kid_b64}","k":"{k_b64}"}}]}}"#);
        let parsed = parse_clearkey_map(&w3c);
        assert_eq!(parsed, map);
    }

    #[test]
    fn cenc_ctr_roundtrip_with_subsamples() {
        let key = [0x11u8; 16];
        let iv = [0x22u8; 16];
        let original = b"CLEAR_HEAD_SECRET_PAYLOAD_DATA_123456".to_vec();
        let mut buf = original.clone();
        let subs = [(11u16, (original.len() - 11) as u32)];

        // CTR encryption == decryption
        decrypt_sample_cenc(&mut buf, &key, &iv, &subs);
        assert_eq!(&buf[..11], b"CLEAR_HEAD_");
        assert_ne!(&buf[11..], &original[11..]);

        decrypt_sample_cenc(&mut buf, &key, &iv, &subs);
        assert_eq!(buf, original);
    }

    #[test]
    fn truncated_mp4_boxes_do_not_panic() {
        let mut dec = Fmp4CencDecryptor::new(HashMap::new());
        let junk = [0x00, 0x00, 0x00, 0xFF, b'm', b'o', b'o', b'v', 1, 2];
        assert_eq!(dec.process_init_segment(&junk), junk);
        assert_eq!(dec.decrypt_media_segment(&junk), junk);
    }
}
