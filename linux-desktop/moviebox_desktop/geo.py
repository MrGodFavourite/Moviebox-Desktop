"""Geo-location country detection and default Live TV region mapping.

Ports GeoLocationDetector.kt and MovieViewModel_IN_GEO_excerpt.kt to Linux desktop.
"""

from __future__ import annotations

import locale
import os
import re

from .doh import fetch_text
from .prefs import Prefs

_COUNTRY_IS_RE = re.compile(r'"country"\s*:\s*"([A-Za-z]{2})"')

# Matches MovieViewModel_IN_GEO_excerpt.kt getLiveTvInfoForIso()
_ISO_TO_LIVETV: dict[str, tuple[str, str, str]] = {
    "IN": ("IN_GEO", "India Geo-Locked", "🇮🇳"),
    "AU": ("AU", "Australia", "🇦🇺"),
    "DE": ("DE", "Germany", "🇩🇪"),
    "MX": ("MX", "Mexico", "🇲🇽"),
    "MY": ("MY", "Malaysia", "🇲🇾"),
    "PH": ("PH", "Philippines", "🇵🇭"),
    "NL": ("NL", "Netherlands", "🇳🇱"),
    "PK": ("PK", "Pakistan", "🇵🇰"),
    "BD": ("BD", "Bangladesh", "🇧🇩"),
    "DZ": ("DZ", "Algeria", "🇩🇿"),
    "KE": ("KE", "Kenya", "🇰🇪"),
    "CI": ("CI", "Cote D'Ivoire", "🇨🇮"),
    "ID": ("ID", "Indonesia", "🇮🇩"),
    "BR": ("BR", "Brazil", "🇧🇷"),
    "RU": ("RU", "Russia", "🇷🇺"),
    "NG": ("NG", "Nigeria", "🇳🇬"),
    "FR": ("FR", "France", "🇫🇷"),
    "IT": ("IT", "Italy", "🇮🇹"),
}

DEFAULT_LIVETV_REGION: tuple[str, str, str] = ("IN_GEO", "India Geo-Locked", "🇮🇳")


def get_livetv_info_for_iso(iso: str) -> tuple[str, str, str]:
    """Map a 2-letter ISO code to (country_code, display_name, flag)."""
    return _ISO_TO_LIVETV.get((iso or "").strip().upper(), DEFAULT_LIVETV_REGION)


def detect_country_iso(timeout: float = 3.0) -> str:
    """Detect user's 2-letter ISO country code via Cloudflare trace, Country.is, or system locale."""
    # 1. Cloudflare cdn-cgi/trace (ultra-fast worldwide edge response)
    try:
        body = fetch_text(
            "https://cloudflare.com/cdn-cgi/trace",
            headers={"User-Agent": "Mozilla/5.0"},
            timeout=timeout,
            prefer_doh=True,
        )
        for line in body.splitlines():
            if line.startswith("loc="):
                iso = line.split("=", 1)[1].strip().upper()
                if len(iso) == 2 and iso != "XX" and iso.isalpha():
                    return iso
    except Exception:
        pass

    # 2. Country.is API fallback
    try:
        body = fetch_text(
            "https://api.country.is",
            headers={"User-Agent": "Mozilla/5.0"},
            timeout=timeout,
            prefer_doh=True,
        )
        m = _COUNTRY_IS_RE.search(body)
        if m:
            iso = m.group(1).upper()
            if len(iso) == 2 and iso != "XX":
                return iso
    except Exception:
        pass

    # 3. System locale fallback (e.g. en_IN.UTF-8 -> IN)
    try:
        candidates = [
            os.environ.get("LC_ALL", ""),
            os.environ.get("LC_MESSAGES", ""),
            os.environ.get("LANG", ""),
            (locale.getlocale()[0] or ""),
        ]
        for raw in candidates:
            if "_" in raw:
                part = raw.split("_", 1)[1].split(".", 1)[0].split("@", 1)[0].strip().upper()
                if len(part) == 2 and part.isalpha():
                    return part
    except Exception:
        pass

    return "IN"


def auto_detect_livetv_region(prefs: Prefs) -> tuple[str, str, str]:
    """Detect and persist default Live TV region unless the user manually chose a country."""
    if prefs.get("livetv_user_manually_set", False):
        code = str(prefs.get("livetv_country_code") or DEFAULT_LIVETV_REGION[0])
        name = str(prefs.get("livetv_country_name") or DEFAULT_LIVETV_REGION[1])
        flag = str(prefs.get("livetv_country_flag") or DEFAULT_LIVETV_REGION[2])
        return code, name, flag

    iso = detect_country_iso()
    tv_code, tv_name, tv_flag = get_livetv_info_for_iso(iso)
    prefs.set("livetv_detected_iso", iso)
    prefs.set("livetv_country_code", tv_code)
    prefs.set("livetv_country_name", tv_name)
    prefs.set("livetv_country_flag", tv_flag)
    return tv_code, tv_name, tv_flag
