"""Configurable DNS-over-HTTPS (DoH) resolver & HTTP helper.

Ports AppDohDns.kt to Linux desktop Python with:
- Provider presets: Off (System DNS), Cloudflare (1.1.1.1), Google (8.8.8.8),
  AdGuard DNS, Quad9 (9.9.9.9), and Custom DoH URL
- Bootstrap IP connections with TLS SNI so DoH bypasses ISP DNS poisoning
- RFC 8484 wire-format (application/dns-message) + JSON (application/dns-json) fallback
- Singleflight resolution cache, connection eviction on switch, retry + System DNS fallback
- Concurrent latency benchmarking across System DNS and all DoH providers
"""

from __future__ import annotations

import base64
import gzip
import http.client
import json
import random
import re
import socket
import ssl
import struct
import threading
import time
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
from typing import Callable

DOH_OFF = "off"
DOH_CLOUDFLARE = "cloudflare"
DOH_GOOGLE = "google"
DOH_ADGUARD = "adguard"
DOH_QUAD9 = "quad9"
DOH_CUSTOM = "custom"


@dataclass(frozen=True)
class DohProviderOption:
    id: str
    display_name: str
    subtitle: str
    url: str
    bootstrap_ips: tuple[str, ...] = ()


DOH_PROVIDERS: tuple[DohProviderOption, ...] = (
    DohProviderOption(
        id=DOH_OFF,
        display_name="Off (System DNS)",
        subtitle="Use device/ISP default DNS",
        url="",
        bootstrap_ips=(),
    ),
    DohProviderOption(
        id=DOH_CLOUDFLARE,
        display_name="Cloudflare (1.1.1.1)",
        subtitle="Fast & privacy-focused",
        url="https://1.1.1.1/dns-query",
        bootstrap_ips=("1.1.1.1", "1.0.0.1"),
    ),
    DohProviderOption(
        id=DOH_GOOGLE,
        display_name="Google (8.8.8.8)",
        subtitle="Reliable global public DNS",
        url="https://dns.google/dns-query",
        bootstrap_ips=("8.8.8.8", "8.8.4.4"),
    ),
    DohProviderOption(
        id=DOH_ADGUARD,
        display_name="AdGuard DNS",
        subtitle="Encrypted DNS with ad blocking",
        url="https://dns.adguard-dns.com/dns-query",
        bootstrap_ips=("94.140.14.14", "94.140.15.15"),
    ),
    DohProviderOption(
        id=DOH_QUAD9,
        display_name="Quad9 (9.9.9.9)",
        subtitle="Security & malware blocking",
        url="https://dns.quad9.net/dns-query",
        bootstrap_ips=("9.9.9.9", "149.112.112.112"),
    ),
    DohProviderOption(
        id=DOH_CUSTOM,
        display_name="Custom DoH",
        subtitle="Enter your own DNS-over-HTTPS URL",
        url="",
        bootstrap_ips=(),
    ),
)

_PROVIDERS_BY_ID: dict[str, DohProviderOption] = {p.id: p for p in DOH_PROVIDERS}

_DOH_CACHE: dict[str, tuple[float, list[str]]] = {}
_DOH_INFLIGHT: dict[str, threading.Event] = {}
_DEAD_HOST_CACHE: dict[str, float] = {}
_DOH_LOCK = threading.Lock()
_DOH_TTL_SEC = 600.0
_DEAD_HOST_TTL_SEC = 120.0
_SSL_CTX = ssl.create_default_context()
_SSL_UNVERIFIED_CTX = ssl._create_unverified_context()
_HDNEA_IN_STR_RE = re.compile(r"__hdnea__=([^&;\s\"']+)")

_ACTIVE_PROVIDER_ID: str = DOH_CLOUDFLARE
_CUSTOM_DOH_URL: str = ""

DEFAULT_UA = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
)


class _NxDomainError(Exception):
    """Raised when an authoritative DoH server explicitly returns NXDOMAIN (RCODE 3)."""


def _merge_headers_ci(base: dict[str, str], extra: dict[str, str] | None, skip_lower: set[str] | None = None) -> dict[str, str]:
    """Merge HTTP headers case-insensitively so User-Agent/Cookie never duplicate."""
    out: dict[str, str] = {}
    key_map: dict[str, str] = {}
    skip = skip_lower or set()
    for k, v in base.items():
        kl = k.strip().lower()
        if not kl or kl in skip:
            continue
        out[k] = v
        key_map[kl] = k
    if extra:
        for k, v in extra.items():
            kl = k.strip().lower()
            if not kl or kl in skip:
                continue
            prev = key_map.get(kl)
            if prev is not None and prev != k:
                out.pop(prev, None)
            out[k] = v
            key_map[kl] = k
    return out


def _set_header_ci(hdrs: dict[str, str], name: str, value: str) -> None:
    target = name.lower()
    for k in list(hdrs.keys()):
        if k.lower() == target:
            hdrs.pop(k, None)
    hdrs[name] = value


def _get_header_ci(hdrs: dict[str, str], name: str) -> str:
    target = name.lower()
    for k, v in hdrs.items():
        if k.lower() == target:
            return v
    return ""


def merge_cookie_headers(existing_cookie: str, set_cookies: list[str]) -> str:
    """Merge Set-Cookie name=value pairs into an existing Cookie header string."""
    jar: dict[str, str] = {}
    if existing_cookie:
        for part in existing_cookie.split(";"):
            p = part.strip()
            if "=" in p:
                k, v = p.split("=", 1)
                k = k.strip()
                if k:
                    jar[k] = v.strip()
    for sc in set_cookies:
        first = sc.split(";", 1)[0].strip()
        if "=" in first:
            k, v = first.split("=", 1)
            k = k.strip()
            if k:
                jar[k] = v.strip()
    return "; ".join(f"{k}={v}" for k, v in jar.items())


def get_doh_provider(provider_id: str | None) -> DohProviderOption:
    if provider_id and provider_id in _PROVIDERS_BY_ID:
        return _PROVIDERS_BY_ID[provider_id]
    return _PROVIDERS_BY_ID[DOH_OFF]


def get_doh_config() -> tuple[str, str]:
    with _DOH_LOCK:
        return _ACTIVE_PROVIDER_ID, _CUSTOM_DOH_URL


def configure_doh(provider_id: str | None, custom_url: str = "") -> None:
    """Update active DoH provider and evict cached DNS entries if settings changed."""
    global _ACTIVE_PROVIDER_ID, _CUSTOM_DOH_URL
    next_id = provider_id if provider_id in _PROVIDERS_BY_ID else DOH_CLOUDFLARE
    next_custom = (custom_url or "").strip()
    with _DOH_LOCK:
        changed = (next_id != _ACTIVE_PROVIDER_ID) or (next_custom != _CUSTOM_DOH_URL)
        _ACTIVE_PROVIDER_ID = next_id
        _CUSTOM_DOH_URL = next_custom
        if changed:
            _DOH_CACHE.clear()
            _DEAD_HOST_CACHE.clear()


def is_ip_or_local_host(host: str) -> bool:
    """Matches AppDohDns.isIpOrLocalHost(): skip DoH for IPs, localhost, and single-label hosts."""
    trimmed = (host or "").strip().lower()
    if not trimmed:
        return True
    if trimmed == "localhost" or trimmed.endswith(".local") or "." not in trimmed:
        return True
    if ":" in trimmed:
        return True
    if all(ch.isdigit() or ch == "." for ch in trimmed):
        return True
    return False


def is_host_recently_dead(url: str) -> bool:
    host = (urllib.parse.urlsplit(url).hostname or "").lower()
    if not host:
        return False
    now = time.monotonic()
    with _DOH_LOCK:
        exp = _DEAD_HOST_CACHE.get(host)
        if exp is None:
            return False
        if exp > now:
            return True
        _DEAD_HOST_CACHE.pop(host, None)
        return False


def mark_host_dead(url: str, ttl: float = _DEAD_HOST_TTL_SEC) -> None:
    host = (urllib.parse.urlsplit(url).hostname or "").lower()
    if not host:
        return
    with _DOH_LOCK:
        if len(_DEAD_HOST_CACHE) > 256:
            _DEAD_HOST_CACHE.clear()
        _DEAD_HOST_CACHE[host] = time.monotonic() + ttl


def _open_tls_conn(
    ip: str,
    port: int,
    server_hostname: str,
    timeout: float,
    verify_ssl: bool = True,
) -> http.client.HTTPSConnection:
    """Open an HTTPSConnection to an explicit IP while presenting the proper TLS SNI hostname."""
    ctx = _SSL_CTX if verify_ssl else _SSL_UNVERIFIED_CTX
    raw_sock = socket.create_connection((ip, port), timeout=timeout)
    try:
        tls_sock = ctx.wrap_socket(raw_sock, server_hostname=server_hostname)
    except Exception:
        try:
            raw_sock.close()
        except Exception:
            pass
        raise
    conn = http.client.HTTPSConnection(server_hostname, port, timeout=timeout, context=ctx)
    conn.sock = tls_sock
    return conn


def _build_dns_query_a(hostname: str) -> bytes:
    """Build a minimal RFC 1035 DNS wire-format query for an IPv4 A record."""
    tx_id = random.randint(0, 65535)
    header = struct.pack("!HHHHHH", tx_id, 0x0100, 1, 0, 0, 0)
    labels = b"".join(
        bytes([len(part)]) + part.encode("ascii", errors="ignore")
        for part in hostname.strip(".").split(".")
        if part
    )
    question = labels + b"\x00" + struct.pack("!HH", 1, 1)  # QTYPE=A (1), QCLASS=IN (1)
    return header + question


def _skip_dns_name(msg: bytes, offset: int) -> int:
    n = len(msg)
    while offset < n:
        length = msg[offset]
        if length == 0:
            return offset + 1
        if (length & 0xC0) == 0xC0:
            return offset + 2
        offset += 1 + length
    return n


def _parse_dns_response_a(msg: bytes) -> list[str]:
    """Parse IPv4 A records from an RFC 1035 DNS wire-format response."""
    if len(msg) < 12:
        return []
    _tx, flags, qdcount, ancount, _nscount, _arcount = struct.unpack("!HHHHHH", msg[:12])
    rcode = flags & 0x000F
    if rcode == 3:
        raise _NxDomainError("NXDOMAIN")
    if rcode != 0:
        return []

    offset = 12
    for _ in range(qdcount):
        offset = _skip_dns_name(msg, offset)
        offset += 4
        if offset > len(msg):
            return []

    ips: list[str] = []
    for _ in range(ancount):
        if offset >= len(msg):
            break
        offset = _skip_dns_name(msg, offset)
        if offset + 10 > len(msg):
            break
        rtype, _rclass, _ttl, rdlength = struct.unpack("!HHIH", msg[offset : offset + 10])
        offset += 10
        if offset + rdlength > len(msg):
            break
        if rtype == 1 and rdlength == 4:
            ip = socket.inet_ntoa(msg[offset : offset + 4])
            if ip not in ips:
                ips.append(ip)
        offset += rdlength
    return ips


def _query_doh_endpoint(
    doh_url: str,
    bootstrap_ips: tuple[str, ...],
    hostname: str,
    timeout: float,
) -> list[str]:
    """Query a DoH endpoint using RFC 8484 wire format, with dns-json fallback."""
    parsed = urllib.parse.urlsplit(doh_url)
    host_header = parsed.hostname or ""
    if not host_header:
        return []
    port = parsed.port or 443
    path = parsed.path or "/dns-query"

    targets: list[str] = list(bootstrap_ips)
    if not targets:
        try:
            infos = socket.getaddrinfo(host_header, port, socket.AF_INET, socket.SOCK_STREAM)
            targets = list(dict.fromkeys(info[4][0] for info in infos))
        except Exception:
            targets = [host_header]

    wire_query = _build_dns_query_a(hostname)
    dns_b64 = base64.urlsafe_b64encode(wire_query).decode("ascii").rstrip("=")
    wire_sep = "&" if parsed.query else "?"
    wire_path = f"{path}?{parsed.query}{wire_sep}dns={dns_b64}" if parsed.query else f"{path}?dns={dns_b64}"

    for ip in targets[:2]:
        conn: http.client.HTTPSConnection | None = None
        try:
            conn = _open_tls_conn(ip, port, host_header, timeout)
            conn.request(
                "GET",
                wire_path,
                headers={
                    "Accept": "application/dns-message",
                    "Accept-Encoding": "identity",
                    "Host": parsed.netloc or host_header,
                    "Connection": "close",
                },
            )
            resp = conn.getresponse()
            body = resp.read()
            if resp.status == 200 and body:
                ips = _parse_dns_response_a(body)
                if ips:
                    return ips
        except _NxDomainError:
            raise
        except Exception:
            pass
        finally:
            if conn is not None:
                try:
                    conn.close()
                except Exception:
                    pass

        # Fallback: JSON DoH (application/dns-json) for endpoints that prefer JSON
        conn = None
        try:
            conn = _open_tls_conn(ip, port, host_header, timeout)
            q = urllib.parse.urlencode({"name": hostname, "type": "A"})
            json_path = f"{path}?{parsed.query}&{q}" if parsed.query else f"{path}?{q}"
            conn.request(
                "GET",
                json_path,
                headers={
                    "Accept": "application/dns-json",
                    "Accept-Encoding": "identity",
                    "Host": parsed.netloc or host_header,
                    "Connection": "close",
                },
            )
            resp = conn.getresponse()
            if resp.status == 200:
                payload = json.loads(resp.read().decode("utf-8", errors="ignore"))
                if payload.get("Status") == 3:
                    raise _NxDomainError("NXDOMAIN")
                ips: list[str] = []
                for ans in payload.get("Answer", []):
                    if ans.get("type") == 1 and ans.get("data"):
                        addr = str(ans["data"]).strip()
                        if addr and addr not in ips:
                            ips.append(addr)
                if ips:
                    return ips
        except _NxDomainError:
            raise
        except Exception:
            pass
        finally:
            if conn is not None:
                try:
                    conn.close()
                except Exception:
                    pass
    return []


def _system_resolve(hostname: str) -> list[str]:
    try:
        infos = socket.getaddrinfo(hostname, None, socket.AF_INET, socket.SOCK_STREAM)
        return list(dict.fromkeys(info[4][0] for info in infos))
    except Exception:
        return []


def resolve_doh(hostname: str, timeout: float = 3.0) -> list[str]:
    """Resolve IPv4 addresses via active DoH provider with singleflight cache & System DNS fallback."""
    if not hostname:
        return []
    host_key = hostname.strip().lower()
    if is_ip_or_local_host(host_key):
        try:
            socket.inet_aton(host_key)
            return [host_key]
        except OSError:
            return _system_resolve(host_key)

    provider_id, custom_url = get_doh_config()
    if provider_id == DOH_OFF:
        return _system_resolve(host_key)

    now = time.monotonic()
    wait_ev: threading.Event | None = None
    own_ev: threading.Event | None = None
    with _DOH_LOCK:
        cached = _DOH_CACHE.get(host_key)
        if cached and cached[0] > now:
            return list(cached[1])
        wait_ev = _DOH_INFLIGHT.get(host_key)
        if wait_ev is None:
            own_ev = threading.Event()
            _DOH_INFLIGHT[host_key] = own_ev

    if wait_ev is not None:
        wait_ev.wait(timeout=timeout + 1.0)
        with _DOH_LOCK:
            cached = _DOH_CACHE.get(host_key)
            if cached and cached[0] > time.monotonic():
                return list(cached[1])
        return _system_resolve(host_key)

    try:
        provider = get_doh_provider(provider_id)
        if provider.id == DOH_CUSTOM:
            target_url = custom_url if custom_url.lower().startswith("https://") else ""
            bootstrap = ()
        else:
            target_url = provider.url
            bootstrap = provider.bootstrap_ips

        ips: list[str] = []
        if target_url:
            try:
                ips = _query_doh_endpoint(target_url, bootstrap, host_key, timeout)
                if not ips:
                    ips = _query_doh_endpoint(target_url, bootstrap, host_key, timeout)
            except _NxDomainError:
                return []
            except Exception:
                ips = []

        if not ips and provider.id == DOH_CLOUDFLARE:
            try:
                g = _PROVIDERS_BY_ID[DOH_GOOGLE]
                ips = _query_doh_endpoint(g.url, g.bootstrap_ips, host_key, timeout)
            except _NxDomainError:
                return []
            except Exception:
                ips = []

        if not ips:
            ips = _system_resolve(host_key)

        if ips:
            with _DOH_LOCK:
                if len(_DOH_CACHE) > 256:
                    _DOH_CACHE.clear()
                _DOH_CACHE[host_key] = (time.monotonic() + _DOH_TTL_SEC, ips)
        return ips
    finally:
        with _DOH_LOCK:
            _DOH_INFLIGHT.pop(host_key, None)
        if own_ev is not None:
            own_ev.set()


def benchmark_providers(custom_url_input: str = "") -> dict[str, int | None]:
    """Benchmarks System DNS and all DoH providers concurrently (ports AppDohDns.benchmarkProviders)."""
    test_host = "image.tmdb.org"
    trimmed_custom = (custom_url_input or "").strip()

    def bench_one(opt: DohProviderOption) -> tuple[str, int | None]:
        try:
            if opt.id == DOH_OFF:
                start = time.monotonic()
                res = _system_resolve(test_host)
                if not res:
                    return opt.id, None
                return opt.id, max(1, int((time.monotonic() - start) * 1000))

            if opt.id == DOH_CUSTOM:
                if not trimmed_custom.lower().startswith("https://"):
                    return opt.id, None
                url = trimmed_custom
                boot: tuple[str, ...] = ()
            else:
                url = opt.url
                boot = opt.bootstrap_ips

            _query_doh_endpoint(url, boot, "example.com", timeout=4.0)
            start = time.monotonic()
            res = _query_doh_endpoint(url, boot, test_host, timeout=4.0)
            if not res:
                return opt.id, None
            return opt.id, max(1, int((time.monotonic() - start) * 1000))
        except Exception:
            return opt.id, None

    results: dict[str, int | None] = {}
    with ThreadPoolExecutor(max_workers=len(DOH_PROVIDERS), thread_name_prefix="mb-doh-bench") as pool:
        futs = [pool.submit(bench_one, opt) for opt in DOH_PROVIDERS]
        for fut in as_completed(futs):
            pid, ms = fut.result()
            results[pid] = ms
    return results


def open_via_doh(
    url: str,
    headers: dict[str, str] | None = None,
    timeout: float = 12.0,
    max_redirects: int = 5,
    method: str = "GET",
    verify_ssl: bool = True,
) -> tuple[int, dict[str, str], http.client.HTTPResponse, Callable[[], None], str]:
    """Open a streaming HTTP(S) response using active DoH resolution (follows redirects).

    Returns (status, response_headers_dict, http_response, close_fn, final_url).
    """
    req_headers = _merge_headers_ci(
        {
            "User-Agent": DEFAULT_UA,
            "Accept": "*/*",
            "Accept-Encoding": "identity",
        },
        headers,
        skip_lower={"accept-encoding", "host"},
    )

    current_url = url
    for _ in range(max_redirects + 1):
        parsed = urllib.parse.urlsplit(current_url)
        host = parsed.hostname
        if not host:
            raise ValueError(f"Invalid URL: {current_url}")
        ips = resolve_doh(host, timeout=min(timeout, 3.0))
        if not ips:
            raise OSError(f"DoH could not resolve {host}")

        port = parsed.port or (443 if parsed.scheme == "https" else 80)
        safe_path = urllib.parse.quote(parsed.path or "/", safe="/:@!$&'()*+,;=-._~%")
        if parsed.query:
            safe_query = parsed.query.replace(" ", "%20")
            path = f"{safe_path}?{safe_query}"
        else:
            path = safe_path

        hdrs = dict(req_headers)
        hdrs["Host"] = parsed.netloc

        last_err: Exception | None = None
        conn: http.client.HTTPConnection | None = None
        for ip in ips[:2]:
            try:
                if parsed.scheme == "https":
                    conn = _open_tls_conn(ip, port, host, timeout, verify_ssl=verify_ssl)
                else:
                    conn = http.client.HTTPConnection(ip, port, timeout=timeout)
                conn.request(method, path, headers=hdrs)
                resp = conn.getresponse()
                break
            except Exception as exc:
                last_err = exc
                if conn is not None:
                    try:
                        conn.close()
                    except Exception:
                        pass
                    conn = None
        else:
            raise last_err or OSError(f"Connection failed for {current_url}")

        if resp.status in (301, 302, 303, 307, 308):
            loc = resp.getheader("Location")
            set_cookies = resp.headers.get_all("Set-Cookie") if hasattr(resp.headers, "get_all") else []
            try:
                conn.close()
            except Exception:
                pass
            if loc:
                next_url = urllib.parse.urljoin(current_url, loc.strip())
                # Preserve all redirect Set-Cookie headers (Akamai hdnea, CloudFront, session cookies)
                if set_cookies:
                    merged_cookie = merge_cookie_headers(_get_header_ci(req_headers, "Cookie"), list(set_cookies))
                    if merged_cookie:
                        _set_header_ci(req_headers, "Cookie", merged_cookie)
                # Also sync __hdnea__ token from Location query if present
                m_loc = _HDNEA_IN_STR_RE.search(next_url)
                if m_loc:
                    merged_cookie = merge_cookie_headers(
                        _get_header_ci(req_headers, "Cookie"),
                        [f"__hdnea__={m_loc.group(1)}"],
                    )
                    if merged_cookie:
                        _set_header_ci(req_headers, "Cookie", merged_cookie)
                current_url = next_url
                continue
            raise OSError(f"Redirect without Location for {current_url}")

        resp_headers: dict[str, str] = {}
        set_cookie_vals: list[str] = []
        for k, v in resp.getheaders():
            if k.lower() == "set-cookie":
                set_cookie_vals.append(v)
            else:
                resp_headers[k] = v
        if set_cookie_vals:
            resp_headers["Set-Cookie"] = "\n".join(set_cookie_vals)
        return resp.status, resp_headers, resp, conn.close, current_url

    raise OSError(f"Too many redirects for {url}")


def _maybe_decompress(raw: bytes, headers: dict[str, str]) -> bytes:
    enc = ""
    for k, v in headers.items():
        if k.lower() == "content-encoding":
            enc = v.lower()
            break
    if "gzip" in enc or (len(raw) >= 2 and raw[0] == 0x1F and raw[1] == 0x8B):
        try:
            return gzip.decompress(raw)
        except Exception:
            return raw
    return raw


def fetch_bytes(
    url: str,
    headers: dict[str, str] | None = None,
    timeout: float = 10.0,
    max_redirects: int = 5,
    prefer_doh: bool = False,
) -> bytes:
    """Fetch URL bytes with DoH support (can prefer DoH directly or fall back to DoH)."""
    req_headers = _merge_headers_ci(
        {"User-Agent": DEFAULT_UA, "Accept": "*/*", "Accept-Encoding": "identity"},
        headers,
    )

    provider_id, _ = get_doh_config()
    use_doh_first = prefer_doh and provider_id != DOH_OFF

    if use_doh_first:
        status, resp_hdrs, resp, close_fn, _final = open_via_doh(
            url, headers=req_headers, timeout=timeout, max_redirects=max_redirects
        )
        try:
            if status >= 400:
                raise OSError(f"HTTP {status} for {url}")
            return _maybe_decompress(resp.read(), resp_hdrs)
        finally:
            close_fn()

    try:
        req = urllib.request.Request(url, headers=req_headers)
        with urllib.request.urlopen(req, timeout=timeout, context=_SSL_CTX) as resp:
            resp_hdrs = dict(resp.headers.items())
            return _maybe_decompress(resp.read(), resp_hdrs)
    except Exception:
        if provider_id == DOH_OFF:
            raise
        status, resp_hdrs, resp, close_fn, _final = open_via_doh(
            url, headers=req_headers, timeout=timeout, max_redirects=max_redirects
        )
        try:
            if status >= 400:
                raise OSError(f"HTTP {status} for {url}")
            return _maybe_decompress(resp.read(), resp_hdrs)
        finally:
            close_fn()


def fetch_text(
    url: str,
    headers: dict[str, str] | None = None,
    timeout: float = 10.0,
    prefer_doh: bool = False,
) -> str:
    return fetch_bytes(url, headers=headers, timeout=timeout, prefer_doh=prefer_doh).decode(
        "utf-8", errors="ignore"
    )
