"""Cloudflare DNS-over-HTTPS (1.1.1.1) HTTP helper with automatic system DNS fallback."""

from __future__ import annotations

import http.client
import json
import socket
import ssl
import threading
import time
import urllib.parse
import urllib.request

_DOH_CACHE: dict[str, tuple[float, list[str]]] = {}
_DOH_LOCK = threading.Lock()
_DOH_TTL_SEC = 600.0
_SSL_CTX = ssl.create_default_context()


def resolve_doh(hostname: str, timeout: float = 4.0) -> list[str]:
    """Resolve IPv4 addresses via Cloudflare DoH (1.1.1.1) to bypass ISP DNS blocks."""
    now = time.monotonic()
    with _DOH_LOCK:
        cached = _DOH_CACHE.get(hostname)
        if cached and cached[0] > now:
            return list(cached[1])

    ips: list[str] = []
    try:
        conn = http.client.HTTPSConnection("1.1.1.1", 443, timeout=timeout, context=_SSL_CTX)
        q = urllib.parse.urlencode({"name": hostname, "type": "A"})
        conn.request(
            "GET",
            f"/dns-query?{q}",
            headers={"Accept": "application/dns-json", "Host": "cloudflare-dns.com"},
        )
        resp = conn.getresponse()
        if resp.status == 200:
            payload = json.loads(resp.read().decode("utf-8", errors="ignore"))
            for ans in payload.get("Answer", []):
                if ans.get("type") == 1 and ans.get("data"):
                    ips.append(str(ans["data"]))
        conn.close()
    except Exception:
        pass

    if not ips:
        try:
            infos = socket.getaddrinfo(hostname, None, socket.AF_INET, socket.SOCK_STREAM)
            ips = list(dict.fromkeys(info[4][0] for info in infos))
        except Exception:
            ips = []

    if ips:
        with _DOH_LOCK:
            _DOH_CACHE[hostname] = (now + _DOH_TTL_SEC, ips)
    return ips


def fetch_bytes(
    url: str,
    headers: dict[str, str] | None = None,
    timeout: float = 12.0,
    max_redirects: int = 5,
) -> bytes:
    """Fetch URL bytes using standard urllib first, falling back to Cloudflare DoH on DNS/connect failure."""
    req_headers = {
        "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        "Accept": "*/*",
    }
    if headers:
        req_headers.update(headers)

    try:
        req = urllib.request.Request(url, headers=req_headers)
        with urllib.request.urlopen(req, timeout=timeout, context=_SSL_CTX) as resp:
            return resp.read()
    except Exception:
        return _fetch_via_doh(url, req_headers, timeout=timeout, redirects_left=max_redirects)


def fetch_text(
    url: str,
    headers: dict[str, str] | None = None,
    timeout: float = 12.0,
) -> str:
    return fetch_bytes(url, headers=headers, timeout=timeout).decode("utf-8", errors="ignore")


def _fetch_via_doh(
    url: str,
    headers: dict[str, str],
    timeout: float,
    redirects_left: int,
) -> bytes:
    parsed = urllib.parse.urlsplit(url)
    host = parsed.hostname
    if not host:
        raise ValueError(f"Invalid URL: {url}")
    ips = resolve_doh(host, timeout=min(timeout, 5.0))
    if not ips:
        raise OSError(f"DoH could not resolve {host}")

    ip = ips[0]
    port = parsed.port or (443 if parsed.scheme == "https" else 80)
    path = parsed.path or "/"
    if parsed.query:
        path = f"{path}?{parsed.query}"

    req_headers = dict(headers)
    req_headers["Host"] = parsed.netloc

    if parsed.scheme == "https":
        raw_sock = socket.create_connection((ip, port), timeout=timeout)
        tls_sock = _SSL_CTX.wrap_socket(raw_sock, server_hostname=host)
        conn = http.client.HTTPSConnection(host, port, timeout=timeout, context=_SSL_CTX)
        conn.sock = tls_sock
    else:
        conn = http.client.HTTPConnection(ip, port, timeout=timeout)

    try:
        conn.request("GET", path, headers=req_headers)
        resp = conn.getresponse()
        if resp.status in (301, 302, 303, 307, 308) and redirects_left > 0:
            loc = resp.getheader("Location")
            if loc:
                next_url = urllib.parse.urljoin(url, loc)
                return _fetch_via_doh(next_url, headers, timeout, redirects_left - 1)
        if resp.status >= 400:
            raise OSError(f"HTTP {resp.status} for {url}")
        return resp.read()
    finally:
        conn.close()
