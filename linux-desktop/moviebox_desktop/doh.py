"""Cloudflare/Google DNS-over-HTTPS (1.1.1.1 / 8.8.8.8) HTTP helper with singleflight cache, keep-alive & system DNS fallback."""

from __future__ import annotations

import gzip
import http.client
import json
import socket
import ssl
import threading
import time
import urllib.parse
import urllib.request
from typing import Callable

_DOH_CACHE: dict[str, tuple[float, list[str]]] = {}
_DOH_INFLIGHT: dict[str, threading.Event] = {}
_DEAD_HOST_CACHE: dict[str, float] = {}
_DOH_LOCK = threading.Lock()
_DOH_TTL_SEC = 600.0
_DEAD_HOST_TTL_SEC = 120.0
_SSL_CTX = ssl.create_default_context()

DEFAULT_UA = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
)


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


def _open_tls_conn(ip: str, port: int, server_hostname: str, timeout: float) -> http.client.HTTPSConnection:
    """Open an HTTPSConnection to an explicit IP while presenting the proper TLS SNI hostname."""
    raw_sock = socket.create_connection((ip, port), timeout=timeout)
    try:
        tls_sock = _SSL_CTX.wrap_socket(raw_sock, server_hostname=server_hostname)
    except Exception:
        try:
            raw_sock.close()
        except Exception:
            pass
        raise
    conn = http.client.HTTPSConnection(server_hostname, port, timeout=timeout, context=_SSL_CTX)
    conn.sock = tls_sock
    return conn


def _query_doh_server(
    server_ip: str,
    path_prefix: str,
    host_header: str,
    hostname: str,
    timeout: float,
) -> list[str]:
    ips: list[str] = []
    conn: http.client.HTTPSConnection | None = None
    try:
        conn = _open_tls_conn(server_ip, 443, host_header, timeout)
        q = urllib.parse.urlencode({"name": hostname, "type": "A"})
        conn.request(
            "GET",
            f"{path_prefix}?{q}",
            headers={
                "Accept": "application/dns-json",
                "Accept-Encoding": "identity",
                "Host": host_header,
                "Connection": "close",
            },
        )
        resp = conn.getresponse()
        if resp.status == 200:
            payload = json.loads(resp.read().decode("utf-8", errors="ignore"))
            for ans in payload.get("Answer", []):
                if ans.get("type") == 1 and ans.get("data"):
                    ip = str(ans["data"]).strip()
                    if ip and ip not in ips:
                        ips.append(ip)
    except Exception:
        pass
    finally:
        if conn is not None:
            try:
                conn.close()
            except Exception:
                pass
    return ips


def resolve_doh(hostname: str, timeout: float = 3.0) -> list[str]:
    """Resolve IPv4 addresses via Cloudflare (1.1.1.1) / Google (8.8.8.8) DoH with singleflight & system DNS fallback."""
    if not hostname:
        return []
    host_key = hostname.strip().lower()
    # Already an IP literal?
    try:
        socket.inet_aton(host_key)
        return [host_key]
    except OSError:
        pass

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
        # Fall through to system DNS if in-flight failed
        try:
            infos = socket.getaddrinfo(host_key, None, socket.AF_INET, socket.SOCK_STREAM)
            return list(dict.fromkeys(info[4][0] for info in infos))
        except Exception:
            return []

    try:
        ips = _query_doh_server("1.1.1.1", "/dns-query", "cloudflare-dns.com", host_key, timeout)
        if not ips:
            ips = _query_doh_server("8.8.8.8", "/resolve", "dns.google", host_key, timeout)

        if not ips:
            try:
                infos = socket.getaddrinfo(host_key, None, socket.AF_INET, socket.SOCK_STREAM)
                ips = list(dict.fromkeys(info[4][0] for info in infos))
            except Exception:
                ips = []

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


def open_via_doh(
    url: str,
    headers: dict[str, str] | None = None,
    timeout: float = 12.0,
    max_redirects: int = 5,
    method: str = "GET",
) -> tuple[int, dict[str, str], http.client.HTTPResponse, Callable[[], None], str]:
    """Open a streaming HTTP(S) response using DoH resolution (follows redirects).

    Returns (status, response_headers_dict, http_response, close_fn, final_url).
    """
    req_headers = {
        "User-Agent": DEFAULT_UA,
        "Accept": "*/*",
        "Accept-Encoding": "identity",
    }
    if headers:
        for k, v in headers.items():
            # Preserve caller headers while avoiding accidental gzip on proxied manifests
            if k.lower() == "accept-encoding":
                continue
            req_headers[k] = v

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
        path = parsed.path or "/"
        if parsed.query:
            path = f"{path}?{parsed.query}"

        hdrs = dict(req_headers)
        hdrs["Host"] = parsed.netloc

        last_err: Exception | None = None
        conn: http.client.HTTPConnection | None = None
        for ip in ips[:2]:
            try:
                if parsed.scheme == "https":
                    conn = _open_tls_conn(ip, port, host, timeout)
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
            try:
                conn.close()
            except Exception:
                pass
            if loc:
                current_url = urllib.parse.urljoin(current_url, loc)
                continue
            raise OSError(f"Redirect without Location for {current_url}")

        resp_headers = {k: v for k, v in resp.getheaders()}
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
    req_headers = {"User-Agent": DEFAULT_UA, "Accept": "*/*", "Accept-Encoding": "identity"}
    if headers:
        req_headers.update(headers)

    if prefer_doh:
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
