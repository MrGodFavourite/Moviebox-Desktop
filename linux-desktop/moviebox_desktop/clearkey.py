"""W3C ClearKey DRM helper utilities & on-the-fly ISO BMFF (fMP4) CENC/CBCS decryptor."""

from __future__ import annotations

import base64
import json
import re
import struct
import threading
import urllib.parse
from dataclasses import dataclass
from typing import Callable

try:
    from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

    HAS_CRYPTOGRAPHY = True
except Exception:
    Cipher = None  # type: ignore
    algorithms = None  # type: ignore
    modes = None  # type: ignore
    HAS_CRYPTOGRAPHY = False

_HEX32_RE = re.compile(r"^[0-9a-fA-F]{32}$")
_PIFF_SENC_UUID = bytes.fromhex("a2394f525a9b4f14a2446c427c648df4")
_ENC_SAMPLE_ENTRIES = (b"encv", b"enca", b"encs", b"enct")
_STRIP_MOOF_BOXES = {b"senc", b"saio", b"saiz", b"pssh"}


def normalize_hex_key(raw: str | None) -> str | None:
    """Normalize a 32-char hex, UUID, or 16-byte base64/base64url value to lowercase 32-char hex."""
    if not raw:
        return None
    cleaned = raw.strip().replace("-", "")
    if _HEX32_RE.match(cleaned):
        return cleaned.lower()
    b64 = raw.strip().replace("-", "+").replace("_", "/")
    pad = (-len(b64)) % 4
    if pad:
        b64 += "=" * pad
    try:
        decoded = base64.b64decode(b64, validate=False)
        if len(decoded) == 16:
            return decoded.hex()
    except Exception:
        pass
    return None


def hex_to_base64url(hex_str: str) -> str:
    """Convert a hex string to unpadded base64url (matches ClearKeyHelper.hexToBase64Url)."""
    cleaned = hex_str.strip().replace("-", "")
    raw = bytes.fromhex(cleaned)
    return base64.urlsafe_b64encode(raw).decode("ascii").rstrip("=")


def create_clearkey_json(keys_map: dict[str, str]) -> bytes:
    """Convert a {keyIdHex: keyHex} mapping into a W3C ClearKey JSON byte payload."""
    keys_list: list[dict[str, str]] = []
    for raw_kid, raw_key in keys_map.items():
        clean_kid = normalize_hex_key(raw_kid)
        clean_key = normalize_hex_key(raw_key)
        if clean_kid and clean_key:
            keys_list.append(
                {
                    "kty": "oct",
                    "kid": hex_to_base64url(clean_kid),
                    "k": hex_to_base64url(clean_key),
                }
            )
    payload = {"keys": keys_list, "type": "temporary"}
    return json.dumps(payload, separators=(",", ":")).encode("utf-8")


def parse_clearkey_map(spec_or_kid: str | None, key: str | None = None) -> dict[str, str]:
    """Parse ClearKey specs in JSON, comma-separated kid:key, or separate (kid, key) form."""
    out: dict[str, str] = {}
    val = (spec_or_kid or "").strip()
    key_val = (key or "").strip()

    if not val and not key_val:
        return out
    if val.startswith(("http://", "https://")):
        return out

    if val.startswith("{"):
        try:
            obj = json.loads(val)
            keys = obj.get("keys")
            if isinstance(keys, list):
                for item in keys:
                    if isinstance(item, dict):
                        kid = normalize_hex_key(str(item.get("kid") or ""))
                        k = normalize_hex_key(str(item.get("k") or ""))
                        if kid and k:
                            out[kid] = k
        except Exception:
            pass
        return out

    if ":" in val and not key_val:
        for pair in val.split(","):
            if ":" not in pair:
                continue
            raw_kid, raw_k = pair.split(":", 1)
            kid = normalize_hex_key(raw_kid)
            k = normalize_hex_key(raw_k)
            if k:
                out[kid or raw_kid.strip().lower()] = k
        return out

    if key_val:
        kid = normalize_hex_key(val) or val.lower()
        k = normalize_hex_key(key_val)
        if k:
            out[kid] = k
    return out


def primary_clearkey_pair(keys_map: dict[str, str]) -> tuple[str, str] | None:
    """Return the first valid (kid_hex, key_hex) pair suitable for mpv/FFmpeg cenc_decryption_key."""
    for kid, raw_key in keys_map.items():
        norm_key = normalize_hex_key(raw_key)
        if norm_key:
            norm_kid = normalize_hex_key(kid) or kid
            return norm_kid, norm_key
    return None


# =============================================================================
# ISO BMFF (fMP4) CENC / CBCS On-the-Fly Decryptor (Multi-KID, Subsample-Exact)
# =============================================================================


@dataclass
class _TrackCryptoInfo:
    track_id: int
    orig_format: bytes
    scheme: bytes  # b"cenc", b"cbcs", b"cens", b"cbc1"
    is_protected: int
    iv_size: int
    kid_hex: str
    crypt_blocks: int = 0
    skip_blocks: int = 0
    constant_iv: bytes = b""


@dataclass
class _SeigEntry:
    is_protected: int
    iv_size: int
    kid_hex: str
    crypt_blocks: int = 0
    skip_blocks: int = 0
    constant_iv: bytes = b""


def _iter_boxes(buf: bytes | memoryview, start: int = 0, end: int | None = None):
    """Yield (box_start, header_size, box_end, box_type) for ISO BMFF boxes in buf[start:end]."""
    limit = len(buf) if end is None else min(end, len(buf))
    pos = start
    while pos + 8 <= limit:
        size = struct.unpack_from(">I", buf, pos)[0]
        btype = bytes(buf[pos + 4 : pos + 8])
        hdr = 8
        if size == 1:
            if pos + 16 > limit:
                break
            size = struct.unpack_from(">Q", buf, pos + 8)[0]
            hdr = 16
        elif size == 0:
            size = limit - pos
        if size < hdr or pos + size > limit:
            break
        yield pos, hdr, pos + size, btype
        pos += size


def _pack_box(btype: bytes, payload: bytes) -> bytes:
    total = 8 + len(payload)
    if total <= 0xFFFFFFFF:
        return struct.pack(">I", total) + btype + payload
    return struct.pack(">I4sQ", 1, btype, 16 + len(payload)) + payload


def _parse_tkhd_track_id(payload: bytes) -> int | None:
    if len(payload) < 20:
        return None
    version = payload[0]
    if version == 0:
        return struct.unpack_from(">I", payload, 12)[0]
    if version == 1 and len(payload) >= 28:
        return struct.unpack_from(">I", payload, 20)[0]
    return None


def _parse_tenc(payload: bytes) -> tuple[int, int, str, int, int, bytes] | None:
    """Parse tenc box payload -> (is_protected, iv_size, kid_hex, crypt_blocks, skip_blocks, const_iv)."""
    if len(payload) < 24:
        return None
    version = payload[0]
    crypt_blocks = 0
    skip_blocks = 0
    if version >= 1:
        pattern = payload[5]
        crypt_blocks = (pattern >> 4) & 0x0F
        skip_blocks = pattern & 0x0F
    is_protected = payload[6]
    iv_size = payload[7]
    kid_hex = payload[8:24].hex()
    const_iv = b""
    if is_protected and iv_size == 0 and len(payload) >= 25:
        civ_len = payload[24]
        if len(payload) >= 25 + civ_len:
            const_iv = bytes(payload[25 : 25 + civ_len])
    return is_protected, iv_size, kid_hex, crypt_blocks, skip_blocks, const_iv


def _parse_sinf(payload: bytes) -> tuple[bytes, bytes, tuple[int, int, str, int, int, bytes]] | None:
    orig_fmt = b""
    scheme = b"cenc"
    tenc_info = None
    for bstart, bhdr, bend, btype in _iter_boxes(payload):
        body = payload[bstart + bhdr : bend]
        if btype == b"frma" and len(body) >= 4:
            orig_fmt = bytes(body[:4])
        elif btype == b"schm" and len(body) >= 8:
            scheme = bytes(body[4:8])
        elif btype == b"schi":
            for sstart, shdr, send, stype in _iter_boxes(body):
                if stype == b"tenc":
                    tenc_info = _parse_tenc(body[sstart + shdr : send])
    if orig_fmt and tenc_info is not None:
        return orig_fmt, scheme, tenc_info
    return None


def _sample_entry_header_len(btype: bytes) -> int:
    if btype == b"encv":
        return 78  # VisualSampleEntry fixed fields
    if btype == b"enca":
        return 28  # AudioSampleEntry fixed fields
    return 8  # Generic SampleEntry


def _parse_seig_sgpd(payload: bytes) -> list[_SeigEntry]:
    """Parse SampleGroupDescriptionBox ('sgpd') with grouping_type == 'seig'."""
    entries: list[_SeigEntry] = []
    if len(payload) < 12:
        return entries
    version = payload[0]
    grouping_type = payload[4:8]
    if grouping_type != b"seig":
        return entries
    pos = 8
    default_length = 0
    if version >= 1:
        if pos + 4 > len(payload):
            return entries
        default_length = struct.unpack_from(">I", payload, pos)[0]
        pos += 4
    if version >= 2:
        pos += 4  # default_sample_description_index
    if pos + 4 > len(payload):
        return entries
    entry_count = struct.unpack_from(">I", payload, pos)[0]
    pos += 4
    for _ in range(entry_count):
        if version >= 1 and default_length == 0:
            if pos + 4 > len(payload):
                break
            desc_len = struct.unpack_from(">I", payload, pos)[0]
            pos += 4
        else:
            desc_len = default_length or 20
        if pos + desc_len > len(payload) or desc_len < 20:
            break
        ep = payload[pos : pos + desc_len]
        pos += desc_len
        crypt_blocks = (ep[1] >> 4) & 0x0F
        skip_blocks = ep[1] & 0x0F
        is_protected = ep[2]
        iv_size = ep[3]
        kid_hex = ep[4:20].hex()
        const_iv = b""
        if is_protected and iv_size == 0 and len(ep) >= 21:
            clen = ep[20]
            if len(ep) >= 21 + clen:
                const_iv = bytes(ep[21 : 21 + clen])
        entries.append(
            _SeigEntry(
                is_protected=is_protected,
                iv_size=iv_size,
                kid_hex=kid_hex,
                crypt_blocks=crypt_blocks,
                skip_blocks=skip_blocks,
                constant_iv=const_iv,
            )
        )
    return entries


def _parse_seig_sbgp(payload: bytes) -> list[int]:
    """Parse SampleToGroupBox ('sbgp') with grouping_type == 'seig' -> per-sample 1-based group index."""
    if len(payload) < 12:
        return []
    version = payload[0]
    grouping_type = payload[4:8]
    if grouping_type != b"seig":
        return []
    pos = 12 if version == 1 else 8
    if pos + 4 > len(payload):
        return []
    entry_count = struct.unpack_from(">I", payload, pos)[0]
    pos += 4
    out: list[int] = []
    for _ in range(entry_count):
        if pos + 8 > len(payload):
            break
        sample_count, group_idx = struct.unpack_from(">II", payload, pos)
        pos += 8
        out.extend([group_idx] * sample_count)
    return out


def _parse_tfhd(payload: bytes) -> tuple[int, int | None, int | None, bool]:
    """Parse tfhd -> (track_id, base_data_offset, default_sample_size, default_base_is_moof)."""
    flags = (payload[1] << 16) | (payload[2] << 8) | payload[3]
    track_id = struct.unpack_from(">I", payload, 4)[0]
    pos = 8
    base_data_offset = None
    default_sample_size = None
    if flags & 0x000001:
        base_data_offset = struct.unpack_from(">Q", payload, pos)[0]
        pos += 8
    if flags & 0x000002:
        pos += 4  # sample_description_index
    if flags & 0x000008:
        pos += 4  # default_sample_duration
    if flags & 0x000010:
        default_sample_size = struct.unpack_from(">I", payload, pos)[0]
        pos += 4
    default_base_is_moof = bool(flags & 0x020000)
    return track_id, base_data_offset, default_sample_size, default_base_is_moof


def _parse_trun(payload: bytes, default_sample_size: int) -> tuple[int | None, list[int]]:
    """Parse trun -> (data_offset_or_None, list_of_sample_sizes)."""
    flags = (payload[1] << 16) | (payload[2] << 8) | payload[3]
    sample_count = struct.unpack_from(">I", payload, 4)[0]
    pos = 8
    data_offset: int | None = None
    if flags & 0x000001:
        data_offset = struct.unpack_from(">i", payload, pos)[0]
        pos += 4
    if flags & 0x000004:
        pos += 4  # first_sample_flags
    has_dur = bool(flags & 0x000100)
    has_size = bool(flags & 0x000200)
    has_flags = bool(flags & 0x000400)
    has_cto = bool(flags & 0x000800)

    sizes: list[int] = []
    for _ in range(sample_count):
        if has_dur:
            pos += 4
        if has_size:
            if pos + 4 > len(payload):
                break
            sizes.append(struct.unpack_from(">I", payload, pos)[0])
            pos += 4
        else:
            sizes.append(default_sample_size)
        if has_flags:
            pos += 4
        if has_cto:
            pos += 4
    return data_offset, sizes


def _patch_trun_data_offset(payload: bytes, delta: int) -> bytes:
    """Adjust signed trun data_offset by delta if data-offset-present flag is set."""
    if delta == 0 or len(payload) < 12:
        return payload
    flags = (payload[1] << 16) | (payload[2] << 8) | payload[3]
    if not (flags & 0x000001):
        return payload
    old_off = struct.unpack_from(">i", payload, 8)[0]
    out = bytearray(payload)
    struct.pack_into(">i", out, 8, old_off + delta)
    return bytes(out)


def _parse_senc(payload: bytes, default_iv_size: int) -> list[tuple[bytes, list[tuple[int, int]]]]:
    """Parse senc (or PIFF uuid senc) payload -> list of (iv_bytes, [(clear_bytes, enc_bytes), ...])."""
    if len(payload) < 8:
        return []
    flags = (payload[1] << 16) | (payload[2] << 8) | payload[3]
    has_subsamples = bool(flags & 0x000002)
    sample_count = struct.unpack_from(">I", payload, 4)[0]
    pos = 8
    out: list[tuple[bytes, list[tuple[int, int]]]] = []
    for _ in range(sample_count):
        if pos + default_iv_size > len(payload):
            break
        iv = bytes(payload[pos : pos + default_iv_size])
        pos += default_iv_size
        subs: list[tuple[int, int]] = []
        if has_subsamples:
            if pos + 2 > len(payload):
                break
            sub_count = struct.unpack_from(">H", payload, pos)[0]
            pos += 2
            for _ in range(sub_count):
                if pos + 6 > len(payload):
                    break
                clear_n, enc_n = struct.unpack_from(">HI", payload, pos)
                pos += 6
                subs.append((clear_n, enc_n))
        out.append((iv, subs))
    return out


def _decrypt_sample_cenc(
    data: bytearray,
    offset: int,
    length: int,
    key_bytes: bytes,
    iv: bytes,
    subsamples: list[tuple[int, int]],
) -> None:
    """Decrypt a single sample in-place using AES-128-CTR (ISO/IEC 23001-7 cenc)."""
    if not key_bytes or length <= 0:
        return
    if len(iv) == 8:
        iv16 = iv + (b"\x00" * 8)
    elif len(iv) == 16:
        iv16 = iv
    else:
        iv16 = iv.ljust(16, b"\x00")[:16]

    decryptor = Cipher(algorithms.AES(key_bytes), modes.CTR(iv16)).decryptor()
    if not subsamples:
        chunk = bytes(data[offset : offset + length])
        data[offset : offset + length] = decryptor.update(chunk) + decryptor.finalize()
        return

    pos = offset
    end = offset + length
    for clear_n, enc_n in subsamples:
        pos += clear_n
        if pos >= end:
            break
        if enc_n > 0:
            actual = min(enc_n, end - pos)
            # Continuous CTR keystream across all encrypted subsamples of this sample
            data[pos : pos + actual] = decryptor.update(bytes(data[pos : pos + actual]))
            pos += actual
    decryptor.finalize()


def _decrypt_cbc_pattern(
    buf: bytearray,
    pos: int,
    enc_len: int,
    key_bytes: bytes,
    iv16: bytes,
    crypt_blocks: int,
    skip_blocks: int,
) -> None:
    """Decrypt one encrypted range in-place using AES-128-CBC (cbcs pattern or cbc1 full)."""
    if enc_len < 16:
        return
    if crypt_blocks == 0 and skip_blocks == 0:
        full_len = (enc_len // 16) * 16
        dec = Cipher(algorithms.AES(key_bytes), modes.CBC(iv16)).decryptor()
        buf[pos : pos + full_len] = dec.update(bytes(buf[pos : pos + full_len])) + dec.finalize()
        return

    # cbcs pattern encryption: IV resets at start of each subsample, chains across crypt stripes
    dec = Cipher(algorithms.AES(key_bytes), modes.CBC(iv16)).decryptor()
    cur = pos
    end = pos + enc_len
    crypt_bytes = max(1, crypt_blocks) * 16
    skip_bytes = skip_blocks * 16
    while cur + 16 <= end:
        c_len = min(crypt_bytes, ((end - cur) // 16) * 16)
        if c_len <= 0:
            break
        buf[cur : cur + c_len] = dec.update(bytes(buf[cur : cur + c_len]))
        cur += c_len + skip_bytes
    dec.finalize()


def _decrypt_sample_cbcs(
    data: bytearray,
    offset: int,
    length: int,
    key_bytes: bytes,
    iv: bytes,
    subsamples: list[tuple[int, int]],
    crypt_blocks: int,
    skip_blocks: int,
) -> None:
    if not key_bytes or length <= 0:
        return
    iv16 = iv.ljust(16, b"\x00")[:16]
    if not subsamples:
        _decrypt_cbc_pattern(data, offset, length, key_bytes, iv16, crypt_blocks, skip_blocks)
        return
    pos = offset
    end = offset + length
    for clear_n, enc_n in subsamples:
        pos += clear_n
        if pos >= end:
            break
        if enc_n > 0:
            actual = min(enc_n, end - pos)
            _decrypt_cbc_pattern(data, pos, actual, key_bytes, iv16, crypt_blocks, skip_blocks)
            pos += actual


def _segment_scope(segment_url: str) -> tuple[str, str]:
    """Derive (dir_path, filename_prefix) from a DASH segment URL so video & audio sharing track_id=1 never collide."""
    if not segment_url:
        return "", ""
    path = urllib.parse.urlsplit(segment_url).path or ""
    if "/" in path:
        dir_path, fname = path.rsplit("/", 1)
    else:
        dir_path, fname = "", path
    # Strip extension, leading init/chunk/seg prefixes (e.g. init-stream0 / chunk-stream0-00001 -> stream0),
    # and trailing init/seg/numeric suffixes (e.g. video_1080_init.mp4 / video_1080_seg_1.m4s -> video_1080)
    stem = fname.rsplit(".", 1)[0].lower()
    stem = re.sub(r"^(?:init|header|seg|segment|chunk|frag)[_-]+", "", stem)
    stem = re.sub(r"(?:^|[_-])(?:init|header|seg|segment|chunk|frag)?[_-]?\d+$", "", stem)
    stem = re.sub(r"(?:^|[_-])(?:init|header|seg|segment|chunk|frag)$", "", stem)
    return dir_path.lower(), stem


class Fmp4CencDecryptor:
    """Thread-safe, multi-KID ISO BMFF (fMP4) ClearKey decryptor for local proxy DASH streams."""

    def __init__(
        self,
        keys_map: dict[str, str] | None = None,
        lookup_key_fn: Callable[[str], str | None] | None = None,
    ) -> None:
        self._lock = threading.Lock()
        self._keys: dict[str, bytes] = {}
        self._tracks: dict[int, _TrackCryptoInfo] = {}
        self._scoped_tracks: dict[tuple[str, str, int], _TrackCryptoInfo] = {}
        self._dir_tracks: dict[tuple[str, int], _TrackCryptoInfo] = {}
        self._lookup_key_fn = lookup_key_fn
        if keys_map:
            self.add_keys(keys_map)

    @property
    def enabled(self) -> bool:
        return HAS_CRYPTOGRAPHY

    def has_keys(self) -> bool:
        with self._lock:
            return bool(self._keys)

    def add_keys(self, keys_map: dict[str, str]) -> None:
        with self._lock:
            for raw_kid, raw_key in keys_map.items():
                nk = normalize_hex_key(raw_kid)
                nv = normalize_hex_key(raw_key)
                if nk and nv:
                    self._keys[nk] = bytes.fromhex(nv)
                elif nv and not self._keys:
                    self._keys[raw_kid.strip().lower()] = bytes.fromhex(nv)

    def _resolve_key(self, kid_hex: str) -> bytes | None:
        nk = normalize_hex_key(kid_hex) or kid_hex.lower()
        with self._lock:
            k = self._keys.get(nk)
            if k is not None:
                return k

        if self._lookup_key_fn is not None and nk:
            try:
                found = self._lookup_key_fn(nk)
                nv = normalize_hex_key(found)
                if nv:
                    kb = bytes.fromhex(nv)
                    with self._lock:
                        self._keys[nk] = kb
                    return kb
            except Exception:
                pass

        # Safe single-key fallback only when exactly one key was supplied for this channel
        with self._lock:
            if len(self._keys) == 1:
                return next(iter(self._keys.values()))
        return None

    def process_segment(self, raw: bytes, segment_url: str = "") -> bytes:
        """Process an fMP4 init segment (moov) or media segment (moof+mdat). Non-fMP4 passes through."""
        if not HAS_CRYPTOGRAPHY or len(raw) < 16:
            return raw

        # Quick check: must start with a valid ISO BMFF box type
        first_type = raw[4:8]
        if first_type not in (b"ftyp", b"styp", b"moov", b"moof", b"sidx", b"emsg", b"free", b"skip", b"prft"):
            return raw

        boxes = list(_iter_boxes(raw))
        if not boxes:
            return raw

        has_moov = any(bt == b"moov" for _, _, _, bt in boxes)
        has_moof = any(bt == b"moof" for _, _, _, bt in boxes)
        if not has_moov and not has_moof:
            return raw

        scope = _segment_scope(segment_url)
        if has_moov:
            return self._process_init_segment(raw, boxes, scope)
        return self._process_media_segment(raw, boxes, scope)

    def _process_init_segment(self, raw: bytes, boxes: list[tuple[int, int, int, bytes]], scope: tuple[str, str]) -> bytes:
        out_parts: list[bytes] = []
        changed = False
        for bstart, bhdr, bend, btype in boxes:
            if btype == b"pssh":
                changed = True
                continue
            if btype == b"moov":
                new_moov, moov_changed = self._rewrite_moov(raw[bstart + bhdr : bend], scope)
                out_parts.append(new_moov)
                changed = changed or moov_changed
            else:
                out_parts.append(raw[bstart:bend])
        return b"".join(out_parts) if changed else raw

    def _rewrite_moov(self, payload: bytes, scope: tuple[str, str]) -> tuple[bytes, bool]:
        parts: list[bytes] = []
        changed = False
        for bstart, bhdr, bend, btype in _iter_boxes(payload):
            if btype == b"pssh":
                changed = True
                continue
            if btype == b"trak":
                new_trak, trak_changed = self._rewrite_trak(payload[bstart + bhdr : bend], scope)
                parts.append(new_trak)
                changed = changed or trak_changed
            else:
                parts.append(payload[bstart:bend])
        return _pack_box(b"moov", b"".join(parts)), changed

    def _rewrite_trak(self, payload: bytes, scope: tuple[str, str]) -> tuple[bytes, bool]:
        track_id = 0
        for bstart, bhdr, bend, btype in _iter_boxes(payload):
            if btype == b"tkhd":
                tid = _parse_tkhd_track_id(payload[bstart + bhdr : bend])
                if tid is not None:
                    track_id = tid
                break

        parts: list[bytes] = []
        changed = False
        for bstart, bhdr, bend, btype in _iter_boxes(payload):
            if btype == b"mdia":
                new_mdia, mdia_changed = self._rewrite_container_to_stsd(
                    b"mdia", payload[bstart + bhdr : bend], track_id, scope
                )
                parts.append(new_mdia)
                changed = changed or mdia_changed
            else:
                parts.append(payload[bstart:bend])
        return _pack_box(b"trak", b"".join(parts)), changed

    def _rewrite_container_to_stsd(self, ctype: bytes, payload: bytes, track_id: int, scope: tuple[str, str]) -> tuple[bytes, bool]:
        parts: list[bytes] = []
        changed = False
        for bstart, bhdr, bend, btype in _iter_boxes(payload):
            if btype in (b"minf", b"stbl"):
                new_child, child_changed = self._rewrite_container_to_stsd(
                    btype, payload[bstart + bhdr : bend], track_id, scope
                )
                parts.append(new_child)
                changed = changed or child_changed
            elif btype == b"stsd":
                new_stsd, stsd_changed = self._rewrite_stsd(payload[bstart + bhdr : bend], track_id, scope)
                parts.append(new_stsd)
                changed = changed or stsd_changed
            else:
                parts.append(payload[bstart:bend])
        return _pack_box(ctype, b"".join(parts)), changed

    def _rewrite_stsd(self, payload: bytes, track_id: int, scope: tuple[str, str]) -> tuple[bytes, bool]:
        if len(payload) < 8:
            return _pack_box(b"stsd", payload), False
        hdr = payload[:8]
        parts: list[bytes] = [hdr]
        changed = False
        for bstart, bhdr, bend, btype in _iter_boxes(payload, 8, len(payload)):
            if btype in _ENC_SAMPLE_ENTRIES:
                new_entry, entry_changed = self._rewrite_enc_sample_entry(
                    btype, payload[bstart + bhdr : bend], track_id, scope
                )
                parts.append(new_entry)
                changed = changed or entry_changed
            else:
                parts.append(payload[bstart:bend])
        return _pack_box(b"stsd", b"".join(parts)), changed

    def _rewrite_enc_sample_entry(self, btype: bytes, payload: bytes, track_id: int, scope: tuple[str, str]) -> tuple[bytes, bool]:
        fixed_len = _sample_entry_header_len(btype)
        if len(payload) < fixed_len:
            return _pack_box(btype, payload), False

        fixed = payload[:fixed_len]
        child_parts: list[bytes] = []
        orig_fmt: bytes | None = None
        for cstart, chdr, cend, ctype in _iter_boxes(payload, fixed_len, len(payload)):
            if ctype == b"sinf":
                parsed = _parse_sinf(payload[cstart + chdr : cend])
                if parsed is not None:
                    fmt, scheme, (is_prot, iv_sz, kid_hex, cblk, sblk, civ) = parsed
                    orig_fmt = fmt
                    info = _TrackCryptoInfo(
                        track_id=track_id,
                        orig_format=fmt,
                        scheme=scheme,
                        is_protected=is_prot,
                        iv_size=iv_sz,
                        kid_hex=kid_hex,
                        crypt_blocks=cblk,
                        skip_blocks=sblk,
                        constant_iv=civ,
                    )
                    dir_path, stem = scope
                    with self._lock:
                        self._tracks[track_id] = info
                        if dir_path or stem:
                            self._scoped_tracks[(dir_path, stem, track_id)] = info
                        if dir_path:
                            self._dir_tracks[(dir_path, track_id)] = info
                continue  # Strip sinf box
            child_parts.append(payload[cstart:cend])

        if orig_fmt is None:
            return _pack_box(btype, payload), False
        return _pack_box(orig_fmt, fixed + b"".join(child_parts)), True

    def _get_track_info(self, track_id: int, scope: tuple[str, str]) -> _TrackCryptoInfo | None:
        dir_path, stem = scope
        with self._lock:
            if dir_path or stem:
                info = self._scoped_tracks.get((dir_path, stem, track_id))
                if info is not None:
                    return info
            if dir_path:
                info = self._dir_tracks.get((dir_path, track_id))
                if info is not None:
                    return info
            info = self._tracks.get(track_id)
            if info is not None:
                return info
            if len(self._tracks) == 1:
                return next(iter(self._tracks.values()))
        return None

    def _process_media_segment(self, raw: bytes, boxes: list[tuple[int, int, int, bytes]], scope: tuple[str, str]) -> bytes:
        out_parts: list[bytes] = []
        i = 0
        n = len(boxes)
        any_changed = False

        while i < n:
            bstart, bhdr, bend, btype = boxes[i]
            if btype == b"pssh":
                any_changed = True
                i += 1
                continue

            if btype == b"moof" and i + 1 < n and boxes[i + 1][3] == b"mdat":
                mstart, mhdr, mend, _ = boxes[i + 1]
                new_moof, new_mdat, changed = self._decrypt_moof_mdat(
                    raw, bstart, bhdr, bend, mstart, mhdr, mend, scope
                )
                out_parts.append(new_moof)
                out_parts.append(new_mdat)
                any_changed = any_changed or changed
                i += 2
                continue

            out_parts.append(raw[bstart:bend])
            i += 1

        return b"".join(out_parts) if any_changed else raw

    def _decrypt_moof_mdat(
        self,
        raw: bytes,
        moof_start: int,
        moof_hdr: int,
        moof_end: int,
        mdat_start: int,
        mdat_hdr: int,
        mdat_end: int,
        scope: tuple[str, str],
    ) -> tuple[bytes, bytes, bool]:
        moof_payload = raw[moof_start + moof_hdr : moof_end]
        old_moof_size = moof_end - moof_start
        mdat_buf = bytearray(raw[mdat_start:mdat_end])

        # First pass: inspect trafs, decrypt samples in mdat_buf, and build stripped traf payloads
        traf_specs: list[tuple[bytes, list[tuple[bytes, bytes]], bool]] = []
        decrypted_any = False

        for bstart, bhdr, bend, btype in _iter_boxes(moof_payload):
            if btype == b"pssh":
                decrypted_any = True
                continue
            if btype != b"traf":
                traf_specs.append((btype, [(btype, moof_payload[bstart + bhdr : bend])], False))
                continue

            traf_payload = moof_payload[bstart + bhdr : bend]
            track_id = 0
            base_data_offset: int | None = None
            default_sample_size = 0
            default_base_is_moof = False
            truns: list[tuple[int | None, list[int]]] = []
            senc_payload: bytes | None = None
            seig_entries: list[_SeigEntry] = []
            seig_map: list[int] = []

            kept_children: list[tuple[bytes, bytes]] = []
            stripped_in_traf = False

            for cstart, chdr, cend, ctype in _iter_boxes(traf_payload):
                cbody = traf_payload[cstart + chdr : cend]
                if ctype == b"tfhd":
                    track_id, base_data_offset, def_sz, default_base_is_moof = _parse_tfhd(cbody)
                    if def_sz is not None:
                        default_sample_size = def_sz
                    kept_children.append((ctype, cbody))
                elif ctype == b"trun":
                    truns.append(_parse_trun(cbody, default_sample_size))
                    kept_children.append((ctype, cbody))
                elif ctype == b"senc":
                    senc_payload = cbody
                    stripped_in_traf = True
                elif ctype == b"uuid" and len(cbody) >= 16 and cbody[:16] == _PIFF_SENC_UUID:
                    senc_payload = cbody[16:]
                    stripped_in_traf = True
                elif ctype in _STRIP_MOOF_BOXES:
                    stripped_in_traf = True
                elif ctype == b"sgpd" and len(cbody) >= 8 and cbody[4:8] == b"seig":
                    seig_entries = _parse_seig_sgpd(cbody)
                    stripped_in_traf = True
                elif ctype == b"sbgp" and len(cbody) >= 8 and cbody[4:8] == b"seig":
                    seig_map = _parse_seig_sbgp(cbody)
                    stripped_in_traf = True
                else:
                    kept_children.append((ctype, cbody))

            tinfo = self._get_track_info(track_id, scope)
            if tinfo is None and not senc_payload:
                traf_specs.append((b"traf", kept_children, False))
                continue

            if tinfo is not None:
                iv_size = tinfo.iv_size
            elif senc_payload is not None and len(senc_payload) >= 8:
                s_flags = (senc_payload[1] << 16) | (senc_payload[2] << 8) | senc_payload[3]
                s_cnt = struct.unpack_from(">I", senc_payload, 4)[0]
                if not (s_flags & 0x000002) and s_cnt > 0 and (len(senc_payload) - 8) == s_cnt * 16:
                    iv_size = 16
                else:
                    iv_size = 8
            else:
                iv_size = 8
            scheme = tinfo.scheme if tinfo is not None else b"cenc"
            default_kid = tinfo.kid_hex if tinfo is not None else ""
            default_cblk = tinfo.crypt_blocks if tinfo is not None else 0
            default_sblk = tinfo.skip_blocks if tinfo is not None else 0
            default_civ = tinfo.constant_iv if tinfo is not None else b""

            senc_samples = _parse_senc(senc_payload, iv_size) if senc_payload is not None else []
            can_decrypt = bool(senc_samples) or (tinfo is not None and tinfo.is_protected and iv_size == 0 and bool(default_civ))

            if can_decrypt and truns:
                sample_idx = 0
                # Default cursor starts right after mdat header
                cur_mdat_off = mdat_hdr
                for data_offset, sizes in truns:
                    if data_offset is not None:
                        if base_data_offset is not None:
                            abs_pos = base_data_offset + data_offset
                            cur_mdat_off = abs_pos - mdat_start
                        else:
                            # Relative to moof_start (default_base_is_moof or standard DASH)
                            abs_pos = moof_start + data_offset
                            cur_mdat_off = abs_pos - mdat_start
                    for sz in sizes:
                        if cur_mdat_off < 0 or cur_mdat_off + sz > len(mdat_buf):
                            cur_mdat_off += max(0, sz)
                            sample_idx += 1
                            continue

                        # Determine active KID / protection / pattern (supports seig key rotation)
                        is_prot = tinfo.is_protected if tinfo is not None else 1
                        kid_hex = default_kid
                        cblk = default_cblk
                        sblk = default_sblk
                        civ = default_civ

                        if sample_idx < len(seig_map):
                            gidx = seig_map[sample_idx]
                            if gidx >= 0x10001:
                                idx0 = gidx - 0x10001
                            elif gidx >= 1:
                                idx0 = gidx - 1
                            else:
                                idx0 = -1
                            if 0 <= idx0 < len(seig_entries):
                                se = seig_entries[idx0]
                                is_prot = se.is_protected
                                kid_hex = se.kid_hex
                                cblk = se.crypt_blocks
                                sblk = se.skip_blocks
                                if se.constant_iv:
                                    civ = se.constant_iv

                        if is_prot:
                            key_bytes = self._resolve_key(kid_hex)
                            if key_bytes is not None:
                                if sample_idx < len(senc_samples):
                                    iv_bytes, subs = senc_samples[sample_idx]
                                else:
                                    iv_bytes, subs = civ, []
                                if not iv_bytes and civ:
                                    iv_bytes = civ
                                if scheme in (b"cbcs", b"cbc1"):
                                    _decrypt_sample_cbcs(
                                        mdat_buf,
                                        cur_mdat_off,
                                        sz,
                                        key_bytes,
                                        iv_bytes,
                                        subs,
                                        cblk if scheme == b"cbcs" else 0,
                                        sblk if scheme == b"cbcs" else 0,
                                    )
                                else:
                                    _decrypt_sample_cenc(
                                        mdat_buf,
                                        cur_mdat_off,
                                        sz,
                                        key_bytes,
                                        iv_bytes,
                                        subs,
                                    )
                                decrypted_any = True

                        cur_mdat_off += sz
                        sample_idx += 1

            adjust_trun = stripped_in_traf and (base_data_offset is None or default_base_is_moof)
            traf_specs.append((b"traf", kept_children, adjust_trun))
            if stripped_in_traf:
                decrypted_any = True

        if not decrypted_any:
            return raw[moof_start:moof_end], raw[mdat_start:mdat_end], False

        # Compute new moof size (before patching trun data_offsets; patching doesn't change size)
        def _build_moof(delta: int) -> bytes:
            m_parts: list[bytes] = []
            for kind, children, adjust_trun in traf_specs:
                if kind != b"traf":
                    m_parts.append(_pack_box(children[0][0], children[0][1]))
                else:
                    t_parts: list[bytes] = []
                    for ctype, cbody in children:
                        if ctype == b"trun" and adjust_trun and delta != 0:
                            cbody = _patch_trun_data_offset(cbody, delta)
                        t_parts.append(_pack_box(ctype, cbody))
                    m_parts.append(_pack_box(b"traf", b"".join(t_parts)))
            return _pack_box(b"moof", b"".join(m_parts))

        probe_moof = _build_moof(0)
        size_delta = len(probe_moof) - old_moof_size
        final_moof = _build_moof(size_delta) if size_delta != 0 else probe_moof
        return final_moof, bytes(mdat_buf), True
