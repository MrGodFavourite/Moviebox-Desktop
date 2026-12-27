//! W3C ClearKey DRM helpers & on-the-fly ISO BMFF (fMP4) CENC/CBCS decryptor.
//!
//! Pure Rust implementation using AES-128-CTR (CENC) and AES-128-CBC (CBCS).
//! Supports URL-scoped track metadata (so DASH video & audio tracks sharing
//! `track_id = 1` never collide), multi-`traf` fragments, PIFF UUID `senc`,
//! `seig` key rotation, CBCS constant IV without `senc`, `senc`/`saio`/`saiz`
//! stripping with `trun.data_offset` patching, and combined `moov`+`moof` segments.
//! Never panics on malformed or truncated MP4 boxes.

use std::collections::HashMap;

use aes::Aes128;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use cbc::cipher::BlockDecryptMut;
use ctr::cipher::{KeyIvInit, StreamCipher};

type Aes128Ctr = ctr::Ctr128BE<Aes128>;
type Aes128CbcDec = cbc::Decryptor<Aes128>;

const PIFF_SENC_UUID: [u8; 16] = [
    0xa2, 0x39, 0x4f, 0x52, 0x5a, 0x9b, 0x4f, 0x14, 0xa2, 0x44, 0x6c, 0x42, 0x7c, 0x64, 0x8d, 0xf4,
];

/// Normalizes a 32-hex-char, UUID, or 16-byte base64/base64url value to lowercase 32-char hex.
pub fn normalize_hex_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned: String = trimmed
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\t' | '\r' | '\n'))
        .collect();
    if cleaned.len() == 32 && cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(cleaned.to_ascii_lowercase());
    }
    let no_pad = trimmed.trim_end_matches('=');
    if let Ok(decoded) = URL_SAFE_NO_PAD.decode(no_pad) {
        if decoded.len() == 16 {
            return Some(encode_hex_16(&decoded));
        }
    }
    let std_b64 = trimmed.replace('-', "+").replace('_', "/");
    let pad = (4 - (std_b64.len() % 4)) % 4;
    let padded = format!("{std_b64}{}", "=".repeat(pad));
    if let Ok(decoded) = STANDARD.decode(padded) {
        if decoded.len() == 16 {
            return Some(encode_hex_16(&decoded));
        }
    }
    None
}

fn encode_hex_16(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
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
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
    {
        return map;
    }

    if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(keys) = val.get("keys").and_then(|v| v.as_array()) {
                for entry in keys {
                    if let (Some(kid_s), Some(k_s)) = (
                        entry.get("kid").and_then(|v| v.as_str()),
                        entry.get("k").and_then(|v| v.as_str()),
                    ) {
                        if let (Some(kid), Some(k)) = (decode_hex_16(kid_s), decode_hex_16(k_s)) {
                            map.insert(kid, k);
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

/// Derives `(dir_path, filename_prefix)` from a DASH segment URL so video and audio
/// streams that both declare `track_id = 1` never overwrite each other's crypto info.
pub fn segment_scope(segment_url: &str) -> (String, String) {
    if segment_url.trim().is_empty() {
        return (String::new(), String::new());
    }
    let path = url::Url::parse(segment_url)
        .ok()
        .map(|u| u.path().to_string())
        .unwrap_or_else(|| {
            segment_url
                .split(['?', '#'])
                .next()
                .unwrap_or("")
                .to_string()
        });
    let (dir_path, fname) = match path.rsplit_once('/') {
        Some((d, f)) => (d, f),
        None => ("", path.as_str()),
    };
    let stem_raw = fname
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(fname)
        .to_ascii_lowercase();
    let stem = normalize_segment_stem(&stem_raw);
    (dir_path.to_ascii_lowercase(), stem)
}

fn normalize_segment_stem(stem: &str) -> String {
    const TOKENS: &[&str] = &["init", "header", "segment", "seg", "chunk", "frag"];

    // Strip leading token + separator (e.g. init-stream0 / chunk-stream0-00001 -> stream0-00001)
    let mut s = stem;
    for tok in TOKENS {
        if let Some(rest) = s.strip_prefix(tok) {
            if let Some(after) = rest.strip_prefix(['_', '-']) {
                s = after.trim_start_matches(['_', '-']);
                break;
            }
        }
    }

    // Strip trailing sequence digits only when preceded by a separator, a known
    // segment token (e.g. seg00042), or when purely numeric — never strip a
    // stream identifier suffix like "stream0".
    let trimmed_digits = s.trim_end_matches(|c: char| c.is_ascii_digit());
    if trimmed_digits.len() < s.len() {
        let has_sep = trimmed_digits.is_empty() || trimmed_digits.ends_with(['_', '-']);
        let ends_with_tok = TOKENS.iter().any(|tok| {
            trimmed_digits
                .strip_suffix(tok)
                .is_some_and(|before| before.is_empty() || before.ends_with(['_', '-']))
        });
        if has_sep || ends_with_tok {
            let mut candidate = trimmed_digits.trim_end_matches(['_', '-']);
            for tok in TOKENS {
                if let Some(before) = candidate.strip_suffix(tok) {
                    if before.is_empty() || before.ends_with(['_', '-']) {
                        candidate = before.trim_end_matches(['_', '-']);
                        break;
                    }
                }
            }
            s = candidate;
        }
    }

    // Strip trailing token (e.g. video_1080_init -> video_1080)
    for tok in TOKENS {
        if let Some(before) = s.strip_suffix(tok) {
            if before.is_empty() || before.ends_with(['_', '-']) {
                s = before.trim_end_matches(['_', '-']);
                break;
            }
        }
    }

    s.to_string()
}

#[derive(Debug, Clone)]
struct TrackCryptoInfo {
    scheme: [u8; 4], // b"cenc", b"cbcs", b"cens", b"cbc1"
    is_protected: u8,
    default_iv_size: u8,
    default_kid: [u8; 16],
    default_constant_iv: Option<[u8; 16]>,
    crypt_byte_block: u8,
    skip_byte_block: u8,
}

#[derive(Debug, Clone)]
struct SeigEntry {
    is_protected: u8,
    kid: [u8; 16],
    crypt_byte_block: u8,
    skip_byte_block: u8,
    constant_iv: Option<[u8; 16]>,
}

/// Result of processing an fMP4 init or media segment.
#[derive(Debug, Clone)]
pub struct SegmentOutcome {
    pub data: Vec<u8>,
    /// Protected KIDs referenced by `tenc` or `seig` that were not present in the key map.
    pub missing_kids: Vec<[u8; 16]>,
    /// True when at least one protected track fragment could not be decrypted (for any
    /// scheme, including constant-IV `cbcs` without a `senc` box or PIFF UUID `senc`).
    pub failed_decrypt: bool,
}

/// Converts between RFC 4122 big-endian UUID bytes and Microsoft/PlayReady mixed-endian GUID bytes.
pub fn swap_guid_endianness(kid: &[u8; 16]) -> [u8; 16] {
    [
        kid[3], kid[2], kid[1], kid[0],
        kid[5], kid[4],
        kid[7], kid[6],
        kid[8], kid[9], kid[10], kid[11], kid[12], kid[13], kid[14], kid[15],
    ]
}

#[derive(Debug, Clone)]
pub struct Fmp4CencDecryptor {
    keys: HashMap<[u8; 16], [u8; 16]>,
    tracks: HashMap<u32, TrackCryptoInfo>,
    scoped_tracks: HashMap<(String, String, u32), TrackCryptoInfo>,
    dir_tracks: HashMap<(String, u32), TrackCryptoInfo>,
}

impl Fmp4CencDecryptor {
    pub fn new(keys: HashMap<[u8; 16], [u8; 16]>) -> Self {
        Self {
            keys,
            tracks: HashMap::new(),
            scoped_tracks: HashMap::new(),
            dir_tracks: HashMap::new(),
        }
    }

    pub fn has_keys(&self) -> bool {
        !self.keys.is_empty()
    }

    pub fn has_key_for(&self, kid: &[u8; 16]) -> bool {
        self.keys.contains_key(kid) || self.keys.contains_key(&swap_guid_endianness(kid))
    }

    pub fn add_keys(&mut self, keys: HashMap<[u8; 16], [u8; 16]>) {
        self.keys.extend(keys);
    }

    fn resolve_key(&self, kid: &[u8; 16], allow_single_key_fallback: bool) -> Option<[u8; 16]> {
        if let Some(k) = self.keys.get(kid) {
            return Some(*k);
        }
        let swapped = swap_guid_endianness(kid);
        if let Some(k) = self.keys.get(&swapped) {
            return Some(*k);
        }
        // Single-key fallback: always allowed when the segment has an all-zero KID, and
        // allowed on the second pass (after online KID lookup) for single-key playlists
        // that carry a placeholder KID alongside the real channel key (matches v24).
        if self.keys.len() == 1 && (*kid == [0u8; 16] || allow_single_key_fallback) {
            return self.keys.values().next().copied();
        }
        None
    }

    fn record_track(&mut self, track_id: u32, info: TrackCryptoInfo, scope: &(String, String)) {
        self.tracks.insert(track_id, info.clone());
        if !scope.0.is_empty() || !scope.1.is_empty() {
            self.scoped_tracks
                .insert((scope.0.clone(), scope.1.clone(), track_id), info.clone());
        }
        if !scope.0.is_empty() {
            self.dir_tracks.insert((scope.0.clone(), track_id), info);
        }
    }

    fn get_track_info(&self, track_id: u32, scope: &(String, String)) -> Option<&TrackCryptoInfo> {
        if !scope.0.is_empty() || !scope.1.is_empty() {
            if let Some(info) =
                self.scoped_tracks
                    .get(&(scope.0.clone(), scope.1.clone(), track_id))
            {
                return Some(info);
            }
        }
        if !scope.0.is_empty() {
            if let Some(info) = self.dir_tracks.get(&(scope.0.clone(), track_id)) {
                return Some(info);
            }
        }
        if let Some(info) = self.tracks.get(&track_id) {
            return Some(info);
        }
        if self.tracks.len() == 1 {
            return self.tracks.values().next();
        }
        None
    }

    /// Processes an fMP4 init segment (`moov`), media segment (`moof`+`mdat`),
    /// or combined `moov`+`moof`+`mdat` segment. Non-fMP4 payloads pass through unchanged.
    pub fn process_segment(&mut self, data: &[u8], segment_url: &str) -> Vec<u8> {
        self.process_segment_detailed(data, segment_url, true).data
    }

    /// Detailed variant that reports missing `tenc`/`seig` KIDs and whether any protected
    /// fragment failed decryption, enabling dynamic online key lookup before falling back.
    pub fn process_segment_detailed(
        &mut self,
        data: &[u8],
        segment_url: &str,
        allow_single_key_fallback: bool,
    ) -> SegmentOutcome {
        let passthrough = || SegmentOutcome {
            data: data.to_vec(),
            missing_kids: Vec::new(),
            failed_decrypt: false,
        };
        if data.len() < 16 {
            return passthrough();
        }
        let first_type = &data[4..8];
        if !matches!(
            first_type,
            b"ftyp" | b"styp" | b"moov" | b"moof" | b"sidx" | b"emsg" | b"free" | b"skip" | b"prft"
        ) {
            return passthrough();
        }
        let boxes: Vec<BoxSpan> = iter_box_spans(data).collect();
        if boxes.is_empty() {
            return passthrough();
        }
        let has_moov = boxes.iter().any(|b| &b.kind == b"moov");
        let has_moof = boxes.iter().any(|b| &b.kind == b"moof");
        if !has_moov && !has_moof {
            return passthrough();
        }

        let scope = segment_scope(segment_url);
        let after_init = if has_moov {
            self.process_init_boxes(data, &boxes, &scope)
        } else {
            None
        };

        let media_src = after_init.as_deref().unwrap_or(data);
        if has_moof {
            let media_boxes: Vec<BoxSpan> = iter_box_spans(media_src).collect();
            let mut missing_kids = Vec::new();
            let mut failed_decrypt = false;
            let decrypted = self.process_media_boxes(
                media_src,
                &media_boxes,
                &scope,
                allow_single_key_fallback,
                &mut missing_kids,
                &mut failed_decrypt,
            );
            return SegmentOutcome {
                data: decrypted.unwrap_or_else(|| media_src.to_vec()),
                missing_kids,
                failed_decrypt,
            };
        }

        SegmentOutcome {
            data: after_init.unwrap_or_else(|| data.to_vec()),
            missing_kids: Vec::new(),
            failed_decrypt: false,
        }
    }

    /// Processes an fMP4 init segment (`moov`), recording track crypto metadata
    /// and stripping `pssh` / `sinf` encryption boxes so standard players accept it.
    pub fn process_init_segment(&mut self, data: &[u8]) -> Vec<u8> {
        let boxes: Vec<BoxSpan> = iter_box_spans(data).collect();
        if boxes.is_empty() {
            return data.to_vec();
        }
        let scope = (String::new(), String::new());
        self.process_init_boxes(data, &boxes, &scope)
            .unwrap_or_else(|| data.to_vec())
    }

    /// Decrypts an fMP4 media segment (`moof` + `mdat`) using parsed `senc` IVs or CBCS constant IVs.
    pub fn decrypt_media_segment(&self, data: &[u8]) -> Vec<u8> {
        let boxes: Vec<BoxSpan> = iter_box_spans(data).collect();
        if boxes.is_empty() {
            return data.to_vec();
        }
        let scope = (String::new(), String::new());
        let mut missing_kids = Vec::new();
        let mut failed_decrypt = false;
        self.process_media_boxes(
            data,
            &boxes,
            &scope,
            true,
            &mut missing_kids,
            &mut failed_decrypt,
        )
        .unwrap_or_else(|| data.to_vec())
    }

    fn process_init_boxes(
        &mut self,
        data: &[u8],
        boxes: &[BoxSpan],
        scope: &(String, String),
    ) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(data.len());
        let mut changed = false;
        for b in boxes {
            if &b.kind == b"pssh" {
                changed = true;
                continue;
            }
            if &b.kind == b"moov" {
                let (cleaned, moov_changed) = self.rewrite_moov(b.payload(data), scope);
                pack_box(&mut out, b"moov", &cleaned);
                changed |= moov_changed;
            } else {
                out.extend_from_slice(&data[b.start..b.end]);
            }
        }
        changed.then_some(out)
    }

    fn process_media_boxes(
        &self,
        data: &[u8],
        boxes: &[BoxSpan],
        scope: &(String, String),
        allow_single_key_fallback: bool,
        missing_kids: &mut Vec<[u8; 16]>,
        failed_decrypt: &mut bool,
    ) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(data.len());
        let mut i = 0usize;
        let mut any_changed = false;

        while i < boxes.len() {
            let b = boxes[i];
            if &b.kind == b"pssh" {
                any_changed = true;
                i += 1;
                continue;
            }
            if &b.kind == b"moof" && i + 1 < boxes.len() && &boxes[i + 1].kind == b"mdat" {
                let m = boxes[i + 1];
                if let Some((new_moof, new_mdat)) = self.decrypt_moof_mdat(
                    data,
                    b,
                    m,
                    scope,
                    allow_single_key_fallback,
                    missing_kids,
                    failed_decrypt,
                ) {
                    out.extend_from_slice(&new_moof);
                    out.extend_from_slice(&new_mdat);
                    any_changed = true;
                } else {
                    out.extend_from_slice(&data[b.start..b.end]);
                    out.extend_from_slice(&data[m.start..m.end]);
                }
                i += 2;
                continue;
            }
            out.extend_from_slice(&data[b.start..b.end]);
            i += 1;
        }
        any_changed.then_some(out)
    }

    fn rewrite_moov(&mut self, moov: &[u8], scope: &(String, String)) -> (Vec<u8>, bool) {
        let mut out = Vec::with_capacity(moov.len());
        let mut changed = false;
        for (bt, payload) in iter_boxes(moov) {
            if &bt == b"pssh" {
                changed = true;
                continue;
            }
            if &bt == b"trak" {
                let (rewritten, trak_changed) = self.rewrite_trak(payload, scope);
                pack_box(&mut out, b"trak", &rewritten);
                changed |= trak_changed;
            } else {
                pack_box(&mut out, &bt, payload);
            }
        }
        (out, changed)
    }

    fn rewrite_trak(&mut self, trak: &[u8], scope: &(String, String)) -> (Vec<u8>, bool) {
        let mut track_id = 0u32;
        for (bt, payload) in iter_boxes(trak) {
            if &bt == b"tkhd" {
                track_id = parse_tkhd_track_id(payload).unwrap_or(0);
                break;
            }
        }
        let mut info: Option<TrackCryptoInfo> = None;
        let (rewritten, changed) = strip_sinf_recursive(trak, &mut info);
        if let Some(crypto) = info {
            self.record_track(track_id, crypto, scope);
        }
        (rewritten, changed)
    }

    #[allow(clippy::too_many_arguments)]
    fn decrypt_moof_mdat(
        &self,
        raw: &[u8],
        moof: BoxSpan,
        mdat: BoxSpan,
        scope: &(String, String),
        allow_single_key_fallback: bool,
        missing_kids: &mut Vec<[u8; 16]>,
        failed_decrypt: &mut bool,
    ) -> Option<(Vec<u8>, Vec<u8>)> {
        let moof_payload = moof.payload(raw);
        let old_moof_size = moof.end - moof.start;
        let mut mdat_buf = raw[mdat.start..mdat.end].to_vec();

        enum MoofChild<'a> {
            Raw([u8; 4], &'a [u8]),
            Traf {
                children: Vec<([u8; 4], &'a [u8])>,
                adjust_trun: bool,
            },
        }

        let mut moof_children: Vec<MoofChild<'_>> = Vec::new();
        let mut decrypted_any = false;

        for (btype, payload) in iter_boxes(moof_payload) {
            if &btype == b"pssh" {
                decrypted_any = true;
                continue;
            }
            if &btype != b"traf" {
                moof_children.push(MoofChild::Raw(btype, payload));
                continue;
            }

            let mut track_id = 0u32;
            let mut base_data_offset: Option<u64> = None;
            let mut default_sample_size = 0u32;
            let mut default_base_is_moof = false;
            let mut truns: Vec<(Option<i32>, Vec<u32>)> = Vec::new();
            let mut senc_payload: Option<&[u8]> = None;
            let mut seig_entries: Vec<SeigEntry> = Vec::new();
            let mut seig_map: Vec<u32> = Vec::new();

            let mut kept_children: Vec<([u8; 4], &[u8])> = Vec::new();
            let mut stripped_in_traf = false;

            for (ctype, cbody) in iter_boxes(payload) {
                if &ctype == b"tfhd" {
                    if let Some((tid, bdo, def_sz, dbim)) = parse_tfhd(cbody) {
                        track_id = tid;
                        base_data_offset = bdo;
                        if let Some(sz) = def_sz {
                            default_sample_size = sz;
                        }
                        default_base_is_moof = dbim;
                    }
                    kept_children.push((ctype, cbody));
                } else if &ctype == b"trun" {
                    truns.push(parse_trun(cbody, default_sample_size));
                    kept_children.push((ctype, cbody));
                } else if &ctype == b"senc" {
                    senc_payload = Some(cbody);
                    stripped_in_traf = true;
                } else if &ctype == b"uuid" && cbody.len() >= 16 && cbody[..16] == PIFF_SENC_UUID {
                    senc_payload = Some(&cbody[16..]);
                    stripped_in_traf = true;
                } else if matches!(&ctype, b"saio" | b"saiz" | b"pssh") {
                    stripped_in_traf = true;
                } else if &ctype == b"sgpd" && cbody.len() >= 8 && &cbody[4..8] == b"seig" {
                    seig_entries = parse_seig_sgpd(cbody);
                    stripped_in_traf = true;
                } else if &ctype == b"sbgp" && cbody.len() >= 8 && &cbody[4..8] == b"seig" {
                    seig_map = parse_seig_sbgp(cbody);
                    stripped_in_traf = true;
                } else {
                    kept_children.push((ctype, cbody));
                }
            }

            let tinfo = self.get_track_info(track_id, scope);
            if tinfo.is_none() && senc_payload.is_none() {
                moof_children.push(MoofChild::Traf {
                    children: kept_children,
                    adjust_trun: false,
                });
                continue;
            }

            let iv_size = if let Some(info) = tinfo {
                info.default_iv_size as usize
            } else if let Some(sp) = senc_payload {
                infer_senc_iv_size(sp)
            } else {
                8
            };

            let scheme = tinfo.map(|t| t.scheme).unwrap_or(*b"cenc");
            let default_kid = tinfo.map(|t| t.default_kid).unwrap_or([0u8; 16]);
            let default_cblk = tinfo.map(|t| t.crypt_byte_block).unwrap_or(0);
            let default_sblk = tinfo.map(|t| t.skip_byte_block).unwrap_or(0);
            let default_civ = tinfo.and_then(|t| t.default_constant_iv);

            let senc_samples = senc_payload
                .map(|sp| parse_senc(sp, iv_size, default_civ.unwrap_or([0u8; 16])))
                .unwrap_or_default();

            let can_decrypt = !senc_samples.is_empty()
                || (tinfo.is_some_and(|t| t.is_protected != 0)
                    && iv_size == 0
                    && default_civ.is_some());

            let mut saw_protected = false;
            let mut missing_key = false;
            let mut decrypted_in_traf = false;

            if can_decrypt && !truns.is_empty() {
                let mut sample_idx = 0usize;
                let mut cur_mdat_off: isize = mdat.header_len as isize;
                for (data_offset, sizes) in &truns {
                    if let Some(doff) = *data_offset {
                        let abs_pos: i64 = if let Some(bdo) = base_data_offset {
                            (bdo as i64).saturating_add(doff as i64)
                        } else {
                            (moof.start as i64).saturating_add(doff as i64)
                        };
                        cur_mdat_off = (abs_pos - (mdat.start as i64)) as isize;
                    }

                    for &sz_u32 in sizes {
                        let sz = sz_u32 as usize;
                        if cur_mdat_off < 0
                            || (cur_mdat_off as usize).saturating_add(sz) > mdat_buf.len()
                        {
                            cur_mdat_off = cur_mdat_off.saturating_add(sz as isize);
                            sample_idx += 1;
                            continue;
                        }

                        let mut is_prot = tinfo.map(|t| t.is_protected).unwrap_or(1);
                        let mut kid = default_kid;
                        let mut cblk = default_cblk;
                        let mut sblk = default_sblk;
                        let mut civ = default_civ;

                        if let Some(&gidx) = seig_map.get(sample_idx) {
                            let idx0 = if gidx >= 0x10001 {
                                Some((gidx - 0x10001) as usize)
                            } else if gidx >= 1 {
                                Some((gidx - 1) as usize)
                            } else {
                                None
                            };
                            if let Some(se) = idx0.and_then(|i| seig_entries.get(i)) {
                                is_prot = se.is_protected;
                                kid = se.kid;
                                cblk = se.crypt_byte_block;
                                sblk = se.skip_byte_block;
                                if se.constant_iv.is_some() {
                                    civ = se.constant_iv;
                                }
                            }
                        }

                        if is_prot != 0 {
                            saw_protected = true;
                            if let Some(key) = self.resolve_key(&kid, allow_single_key_fallback) {
                                let (iv, subs): ([u8; 16], &[(u16, u32)]) =
                                    if let Some(s) = senc_samples.get(sample_idx) {
                                        let iv_use = if iv_size == 0 || s.iv == [0u8; 16] {
                                            civ.unwrap_or(s.iv)
                                        } else {
                                            s.iv
                                        };
                                        (iv_use, s.subsamples.as_slice())
                                    } else {
                                        (civ.unwrap_or([0u8; 16]), &[])
                                    };
                                let start_off = cur_mdat_off as usize;
                                let slice = &mut mdat_buf[start_off..start_off + sz];
                                if &scheme == b"cbcs" || &scheme == b"cbc1" {
                                    decrypt_sample_cbcs(
                                        slice,
                                        &key,
                                        &iv,
                                        subs,
                                        if &scheme == b"cbcs" { cblk } else { 0 },
                                        if &scheme == b"cbcs" { sblk } else { 0 },
                                    );
                                } else if &scheme == b"cens" {
                                    decrypt_sample_cens(slice, &key, &iv, subs, cblk, sblk);
                                } else {
                                    decrypt_sample_cenc(slice, &key, &iv, subs);
                                }
                                decrypted_any = true;
                                decrypted_in_traf = true;
                            } else {
                                missing_key = true;
                                if kid != [0u8; 16] && !missing_kids.contains(&kid) {
                                    missing_kids.push(kid);
                                }
                            }
                        }

                        cur_mdat_off = cur_mdat_off.saturating_add(sz as isize);
                        sample_idx += 1;
                    }
                }
            }

            // Never strip senc/saio/saiz if protected samples could not be decrypted.
            if missing_key
                || (saw_protected && !decrypted_in_traf)
                || (tinfo.is_none() && senc_payload.is_some() && !decrypted_in_traf)
            {
                *failed_decrypt = true;
                return None;
            }

            let adjust_trun =
                stripped_in_traf && (base_data_offset.is_none() || default_base_is_moof);
            if stripped_in_traf && !saw_protected {
                decrypted_any = true;
            }
            moof_children.push(MoofChild::Traf {
                children: kept_children,
                adjust_trun,
            });
        }

        if !decrypted_any {
            return None;
        }

        let build_moof = |delta: i32| -> Vec<u8> {
            let mut inner = Vec::with_capacity(old_moof_size);
            for child in &moof_children {
                match child {
                    MoofChild::Raw(bt, body) => pack_box(&mut inner, bt, body),
                    MoofChild::Traf {
                        children,
                        adjust_trun,
                    } => {
                        let mut traf_buf = Vec::new();
                        for (ct, cb) in children {
                            if ct == b"trun" && *adjust_trun && delta != 0 {
                                let patched = patch_trun_data_offset(cb, delta);
                                pack_box(&mut traf_buf, ct, &patched);
                            } else {
                                pack_box(&mut traf_buf, ct, cb);
                            }
                        }
                        pack_box(&mut inner, b"traf", &traf_buf);
                    }
                }
            }
            let mut out = Vec::with_capacity(inner.len() + 8);
            pack_box(&mut out, b"moof", &inner);
            out
        };

        let probe = build_moof(0);
        let size_delta = (probe.len() as i64 - old_moof_size as i64) as i32;
        let final_moof = if size_delta != 0 {
            build_moof(size_delta)
        } else {
            probe
        };
        Some((final_moof, mdat_buf))
    }
}

#[derive(Debug, Clone, Copy)]
struct BoxSpan {
    start: usize,
    header_len: usize,
    end: usize,
    kind: [u8; 4],
}

impl BoxSpan {
    fn payload<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.start + self.header_len..self.end]
    }
}

fn iter_box_spans(data: &[u8]) -> impl Iterator<Item = BoxSpan> + '_ {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        if pos + 8 > data.len() {
            return None;
        }
        let size32 = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
        let kind = [data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]];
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
        let span = BoxSpan {
            start: pos,
            header_len,
            end: pos + total_len,
            kind,
        };
        pos += total_len;
        Some(span)
    })
}

fn iter_boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    iter_box_spans(data).map(move |span| (span.kind, span.payload(data)))
}

/// True when `data` has a top-level MP4 box of the given type.
#[allow(dead_code)]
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

fn strip_sinf_recursive(data: &[u8], out_info: &mut Option<TrackCryptoInfo>) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(data.len());
    let mut changed = false;
    for (bt, payload) in iter_boxes(data) {
        if matches!(&bt, b"mdia" | b"minf" | b"stbl") {
            let (inner, c) = strip_sinf_recursive(payload, out_info);
            pack_box(&mut out, &bt, &inner);
            changed |= c;
        } else if &bt == b"stsd" && payload.len() >= 8 {
            let mut stsd = payload[..8].to_vec();
            for (entry_bt, entry_payload) in iter_boxes(&payload[8..]) {
                if matches!(&entry_bt, b"encv" | b"enca" | b"encs" | b"enct") {
                    let hdr_len = match &entry_bt {
                        b"encv" => 78usize,
                        b"enca" => 28usize,
                        _ => 8usize,
                    };
                    if entry_payload.len() >= hdr_len {
                        let mut orig_fmt: Option<[u8; 4]> = None;
                        let mut entry_out = entry_payload[..hdr_len].to_vec();
                        for (sub_bt, sub_p) in iter_boxes(&entry_payload[hdr_len..]) {
                            if &sub_bt == b"sinf" {
                                if let Some((fmt, crypto)) = parse_sinf(sub_p) {
                                    orig_fmt = Some(fmt);
                                    *out_info = Some(crypto);
                                }
                            } else {
                                pack_box(&mut entry_out, &sub_bt, sub_p);
                            }
                        }
                        if let Some(fmt) = orig_fmt {
                            pack_box(&mut stsd, &fmt, &entry_out);
                            changed = true;
                            continue;
                        }
                    }
                }
                pack_box(&mut stsd, &entry_bt, entry_payload);
            }
            pack_box(&mut out, b"stsd", &stsd);
        } else {
            pack_box(&mut out, &bt, payload);
        }
    }
    (out, changed)
}

fn parse_sinf(sinf: &[u8]) -> Option<([u8; 4], TrackCryptoInfo)> {
    let mut orig_fmt: Option<[u8; 4]> = None;
    let mut scheme = *b"cenc";
    let mut tenc: Option<(u8, u8, [u8; 16], Option<[u8; 16]>, u8, u8)> = None;

    for (bt, p) in iter_boxes(sinf) {
        if &bt == b"frma" && p.len() >= 4 {
            orig_fmt = Some([p[0], p[1], p[2], p[3]]);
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
                    let is_protected = sp[6];
                    let iv_size = sp[7];
                    let mut kid = [0u8; 16];
                    kid.copy_from_slice(&sp[8..24]);
                    let const_iv = if is_protected != 0 && iv_size == 0 && sp.len() >= 25 {
                        let clen = sp[24] as usize;
                        if clen > 0 && sp.len() >= 25 + clen {
                            let mut iv = [0u8; 16];
                            let n = clen.min(16);
                            iv[..n].copy_from_slice(&sp[25..25 + n]);
                            Some(iv)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    tenc = Some((
                        is_protected,
                        iv_size,
                        kid,
                        const_iv,
                        crypt_block,
                        skip_block,
                    ));
                }
            }
        }
    }

    let orig = orig_fmt?;
    let (
        is_protected,
        default_iv_size,
        default_kid,
        default_constant_iv,
        crypt_byte_block,
        skip_byte_block,
    ) = tenc?;
    Some((
        orig,
        TrackCryptoInfo {
            scheme,
            is_protected,
            default_iv_size,
            default_kid,
            default_constant_iv,
            crypt_byte_block,
            skip_byte_block,
        },
    ))
}

fn parse_seig_sgpd(payload: &[u8]) -> Vec<SeigEntry> {
    let mut entries = Vec::new();
    if payload.len() < 12 || &payload[4..8] != b"seig" {
        return entries;
    }
    let version = payload[0];
    let mut pos = 8usize;
    let mut default_length = 0usize;
    if version >= 1 {
        if pos + 4 > payload.len() {
            return entries;
        }
        default_length =
            u32::from_be_bytes([payload[pos], payload[pos + 1], payload[pos + 2], payload[pos + 3]])
                as usize;
        pos += 4;
    }
    if version >= 2 {
        pos += 4;
    }
    if pos + 4 > payload.len() {
        return entries;
    }
    let entry_count =
        u32::from_be_bytes([payload[pos], payload[pos + 1], payload[pos + 2], payload[pos + 3]])
            as usize;
    pos += 4;
    for _ in 0..entry_count.min(4096) {
        let desc_len = if version >= 1 && default_length == 0 {
            if pos + 4 > payload.len() {
                break;
            }
            let l = u32::from_be_bytes([
                payload[pos],
                payload[pos + 1],
                payload[pos + 2],
                payload[pos + 3],
            ]) as usize;
            pos += 4;
            l
        } else if default_length > 0 {
            default_length
        } else {
            20
        };
        if desc_len < 20 || pos + desc_len > payload.len() {
            break;
        }
        let ep = &payload[pos..pos + desc_len];
        pos += desc_len;
        let crypt_byte_block = (ep[1] >> 4) & 0x0F;
        let skip_byte_block = ep[1] & 0x0F;
        let is_protected = ep[2];
        let iv_size = ep[3];
        let mut kid = [0u8; 16];
        kid.copy_from_slice(&ep[4..20]);
        let constant_iv = if is_protected != 0 && iv_size == 0 && ep.len() >= 21 {
            let clen = ep[20] as usize;
            if clen > 0 && ep.len() >= 21 + clen {
                let mut iv = [0u8; 16];
                let n = clen.min(16);
                iv[..n].copy_from_slice(&ep[21..21 + n]);
                Some(iv)
            } else {
                None
            }
        } else {
            None
        };
        entries.push(SeigEntry {
            is_protected,
            kid,
            crypt_byte_block,
            skip_byte_block,
            constant_iv,
        });
    }
    entries
}

fn parse_seig_sbgp(payload: &[u8]) -> Vec<u32> {
    if payload.len() < 12 || &payload[4..8] != b"seig" {
        return Vec::new();
    }
    let version = payload[0];
    let mut pos = if version == 1 { 12usize } else { 8usize };
    if pos + 4 > payload.len() {
        return Vec::new();
    }
    let entry_count =
        u32::from_be_bytes([payload[pos], payload[pos + 1], payload[pos + 2], payload[pos + 3]])
            as usize;
    pos += 4;
    let mut out = Vec::new();
    for _ in 0..entry_count.min(4096) {
        if pos + 8 > payload.len() {
            break;
        }
        let sample_count = u32::from_be_bytes([
            payload[pos],
            payload[pos + 1],
            payload[pos + 2],
            payload[pos + 3],
        ]) as usize;
        let group_idx = u32::from_be_bytes([
            payload[pos + 4],
            payload[pos + 5],
            payload[pos + 6],
            payload[pos + 7],
        ]);
        pos += 8;
        let capped = sample_count.min(65536usize.saturating_sub(out.len()));
        out.extend(std::iter::repeat_n(group_idx, capped));
    }
    out
}

fn parse_tfhd(payload: &[u8]) -> Option<(u32, Option<u64>, Option<u32>, bool)> {
    if payload.len() < 8 {
        return None;
    }
    let flags = u32::from_be_bytes([0, payload[1], payload[2], payload[3]]);
    let track_id = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let mut pos = 8usize;
    let mut base_data_offset = None;
    let mut default_sample_size = None;
    if (flags & 0x000001) != 0 {
        if pos + 8 > payload.len() {
            return None;
        }
        base_data_offset = Some(u64::from_be_bytes([
            payload[pos],
            payload[pos + 1],
            payload[pos + 2],
            payload[pos + 3],
            payload[pos + 4],
            payload[pos + 5],
            payload[pos + 6],
            payload[pos + 7],
        ]));
        pos += 8;
    }
    if (flags & 0x000002) != 0 {
        pos += 4;
    }
    if (flags & 0x000008) != 0 {
        pos += 4;
    }
    if (flags & 0x000010) != 0 && pos + 4 <= payload.len() {
        default_sample_size = Some(u32::from_be_bytes([
            payload[pos],
            payload[pos + 1],
            payload[pos + 2],
            payload[pos + 3],
        ]));
    }
    let default_base_is_moof = (flags & 0x020000) != 0;
    Some((
        track_id,
        base_data_offset,
        default_sample_size,
        default_base_is_moof,
    ))
}

fn parse_trun(trun: &[u8], default_size: u32) -> (Option<i32>, Vec<u32>) {
    if trun.len() < 8 {
        return (None, Vec::new());
    }
    let flags = u32::from_be_bytes([0, trun[1], trun[2], trun[3]]);
    let count = u32::from_be_bytes([trun[4], trun[5], trun[6], trun[7]]) as usize;
    let mut off = 8usize;
    let mut data_offset = None;
    if (flags & 0x0001) != 0 {
        if off + 4 > trun.len() {
            return (None, Vec::new());
        }
        data_offset = Some(i32::from_be_bytes([
            trun[off],
            trun[off + 1],
            trun[off + 2],
            trun[off + 3],
        ]));
        off += 4;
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
            default_size
        };
        if has_flags {
            off += 4;
        }
        if has_cto {
            off += 4;
        }
        out.push(sz);
    }
    (data_offset, out)
}

fn patch_trun_data_offset(trun: &[u8], delta: i32) -> Vec<u8> {
    if delta == 0 || trun.len() < 12 {
        return trun.to_vec();
    }
    let flags = u32::from_be_bytes([0, trun[1], trun[2], trun[3]]);
    if (flags & 0x0001) == 0 {
        return trun.to_vec();
    }
    let old_off = i32::from_be_bytes([trun[8], trun[9], trun[10], trun[11]]);
    let new_off = old_off.saturating_add(delta);
    let mut out = trun.to_vec();
    out[8..12].copy_from_slice(&new_off.to_be_bytes());
    out
}

#[derive(Debug, Clone)]
struct SampleAux {
    iv: [u8; 16],
    subsamples: Vec<(u16, u32)>,
}

fn senc_matches_iv_size(senc: &[u8], iv_size: usize) -> bool {
    if senc.len() < 8 {
        return false;
    }
    let flags = u32::from_be_bytes([0, senc[1], senc[2], senc[3]]);
    let use_subsamples = (flags & 0x02) != 0;
    let count = u32::from_be_bytes([senc[4], senc[5], senc[6], senc[7]]) as usize;
    if count == 0 {
        return senc.len() == 8;
    }
    let mut off = 8usize;
    for _ in 0..count {
        if off + iv_size > senc.len() {
            return false;
        }
        off += iv_size;
        if use_subsamples {
            if off + 2 > senc.len() {
                return false;
            }
            let sub_count = u16::from_be_bytes([senc[off], senc[off + 1]]) as usize;
            off += 2;
            let bytes_needed = sub_count.saturating_mul(6);
            if off + bytes_needed > senc.len() {
                return false;
            }
            off += bytes_needed;
        }
    }
    off == senc.len()
}

fn infer_senc_iv_size(senc: &[u8]) -> usize {
    if senc_matches_iv_size(senc, 16) && !senc_matches_iv_size(senc, 8) {
        16
    } else {
        8
    }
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
        out.push(SampleAux { iv, subsamples });
    }
    out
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

fn decrypt_ctr_pattern(
    buf: &mut [u8],
    cipher: &mut Aes128Ctr,
    crypt_blocks: u8,
    skip_blocks: u8,
) {
    if crypt_blocks == 0 || skip_blocks == 0 {
        cipher.apply_keystream(buf);
        return;
    }
    let crypt_len = (crypt_blocks as usize) * 16;
    let skip_len = (skip_blocks as usize) * 16;
    let mut off = 0usize;
    // Per ISO/IEC 23001-7 §10.3 (cens), pattern applies to complete 16-byte blocks;
    // trailing partial blocks (< 16 bytes) remain clear.
    let full_end = buf.len() - (buf.len() % 16);
    while off < full_end {
        let c_end = (off + crypt_len).min(full_end);
        if off < c_end {
            cipher.apply_keystream(&mut buf[off..c_end]);
        }
        off = c_end.saturating_add(skip_len);
    }
}

pub fn decrypt_sample_cens(
    sample: &mut [u8],
    key: &[u8; 16],
    iv: &[u8; 16],
    subsamples: &[(u16, u32)],
    crypt_blocks: u8,
    skip_blocks: u8,
) {
    let mut cipher = Aes128Ctr::new(key.into(), iv.into());
    if subsamples.is_empty() {
        decrypt_ctr_pattern(sample, &mut cipher, crypt_blocks, skip_blocks);
        return;
    }
    let mut pos = 0usize;
    for &(clear, enc) in subsamples {
        pos = pos.saturating_add(clear as usize).min(sample.len());
        let end = pos.saturating_add(enc as usize).min(sample.len());
        if pos < end {
            decrypt_ctr_pattern(&mut sample[pos..end], &mut cipher, crypt_blocks, skip_blocks);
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
    fn segment_scope_separates_audio_and_video_init_segments() {
        let v_init = segment_scope("https://cdn.jio.com/live/video/init-stream0.m4s");
        let v_seg = segment_scope("https://cdn.jio.com/live/video/chunk-stream0-00042.m4s");
        let a_init = segment_scope("https://cdn.jio.com/live/audio/init-stream1.m4s");
        assert_eq!(v_init, v_seg);
        assert_ne!(v_init, a_init);
    }

    #[test]
    fn cenc_ctr_roundtrip_with_subsamples() {
        let key = [0x11u8; 16];
        let iv = [0x22u8; 16];
        let original = b"CLEAR_HEAD_SECRET_PAYLOAD_DATA_123456".to_vec();
        let mut buf = original.clone();
        let subs = [(11u16, (original.len() - 11) as u32)];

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
