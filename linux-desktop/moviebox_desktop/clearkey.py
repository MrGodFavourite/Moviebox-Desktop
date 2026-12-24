"""W3C ClearKey DRM helper utilities (ported from ClearKeyHelper.kt)."""

from __future__ import annotations

import base64
import json
import re

_HEX32_RE = re.compile(r"^[0-9a-fA-F]{32}$")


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
