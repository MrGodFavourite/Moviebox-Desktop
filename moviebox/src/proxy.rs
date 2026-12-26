use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

const MAX_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADERS: usize = 64;
const MAX_MANIFEST_BYTES: usize = 10 * 1024 * 1024;
const CHUNK_IDLE_TIMEOUT_SECS: u64 = 60;
const WATCHDOG_IDLE_SECS: u64 = 21_600;
// Bigger ranges mean far fewer round trips per segment (was 95 KiB).
const DASH_RANGE_CHUNK_BYTES: usize = 512 * 1024;
#[cfg(not(target_os = "android"))]
const MAX_CACHED_SEGMENTS: usize = 24;
#[cfg(not(target_os = "android"))]
const MAX_SEGMENT_BYTES: usize = 16 * 1024 * 1024;
// Segments above MAX_SEGMENT_BYTES are still fetched whole (just not cached), up to this
// hard limit. They used to be silently cut to the first range, which broke playback.
#[cfg(not(target_os = "android"))]
const MAX_FETCH_SEGMENT_BYTES: usize = 64 * 1024 * 1024;
// TV boxes with 1.5-2 GB RAM: at most ~64 MB of cached segments. Prefetch queues the next
// video and audio segment, so 4 slots were evicted before use and refetched (stalls).
#[cfg(target_os = "android")]
const MAX_CACHED_SEGMENTS: usize = 8;
#[cfg(target_os = "android")]
const MAX_SEGMENT_BYTES: usize = 8 * 1024 * 1024;
#[cfg(target_os = "android")]
const MAX_FETCH_SEGMENT_BYTES: usize = 32 * 1024 * 1024;
// Prefetching many segments at once multiplies the number of parallel connections to the
// CDN, which can make it reset or refuse some of them. One segment ahead is enough.
const PREFETCH_LOOKAHEAD: u32 = 1;
// Range requests kept in flight per segment (rolling window, not lockstep batches).
const DASH_PARALLEL_RANGES: usize = 6;

type CachedSegment = (String, String, Arc<[u8]>);
type CachedManifest = (String, Arc<[u8]>);

#[derive(Default)]
struct SegmentCache {
    completed: Mutex<std::collections::VecDeque<CachedSegment>>,
    in_flight: Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>>,
}

impl SegmentCache {
    fn get(&self, url: &str) -> Option<(String, Arc<[u8]>)> {
        let lock = self.completed.lock().ok()?;
        lock.iter()
            .find(|(u, _, _)| u == url)
            .map(|(_, ct, b)| (ct.clone(), b.clone()))
    }

    fn contains_or_in_flight(&self, url: &str) -> bool {
        if let Ok(lock) = self.completed.lock() {
            if lock.iter().any(|(u, _, _)| u == url) {
                return true;
            }
        }
        if let Ok(lock) = self.in_flight.lock() {
            if lock.contains_key(url) {
                return true;
            }
        }
        false
    }

    fn max_cache_bytes() -> usize {
        static MAX_BYTES: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
            if let Ok(raw) = std::env::var("MOVIEBOX_PROXY_MAX_CACHE_MB")
                && let Ok(mb) = raw.trim().parse::<usize>()
                && mb >= 4
            {
                return mb.saturating_mul(1024 * 1024);
            }
            #[cfg(target_os = "android")]
            {
                if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
                    for line in meminfo.lines() {
                        if let Some(rest) = line.strip_prefix("MemTotal:") {
                            if let Some(kb) = rest
                                .split_whitespace()
                                .next()
                                .and_then(|s| s.parse::<u64>().ok())
                            {
                                let mb = kb / 1024;
                                if mb <= 1536 {
                                    return 16 * 1024 * 1024;
                                } else if mb <= 2560 {
                                    return 32 * 1024 * 1024;
                                }
                            }
                            break;
                        }
                    }
                }
            }
            MAX_CACHED_SEGMENTS * MAX_SEGMENT_BYTES
        });
        *MAX_BYTES
    }

    fn insert(&self, url: String, content_type: String, data: Arc<[u8]>) {
        let budget = Self::max_cache_bytes();
        if data.len() > budget {
            return;
        }
        if let Ok(mut lock) = self.completed.lock() {
            if lock.iter().any(|(u, _, _)| u == &url) {
                return;
            }
            let mut used: usize = lock.iter().map(|(_, _, b)| b.len()).sum();
            while (lock.len() >= MAX_CACHED_SEGMENTS || used.saturating_add(data.len()) > budget)
                && !lock.is_empty()
            {
                if let Some((_, _, evicted)) = lock.pop_front() {
                    used = used.saturating_sub(evicted.len());
                }
            }
            lock.push_back((url, content_type, data));
        }
    }
}

struct InFlightGuard {
    cache: Arc<SegmentCache>,
    url: String,
    notify: Arc<tokio::sync::Notify>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut lock) = self.cache.in_flight.lock() {
            lock.remove(&self.url);
        }
        self.notify.notify_waiters();
    }
}

#[derive(Clone)]
struct ProxyContext {
    proxy_port: u16,
    token: String,
    client: reqwest::Client,
    auth_headers: Arc<Vec<(String, String)>>,
    target_host: Option<String>,
    subtitle_url: Option<String>,
    max_height: Option<u64>,
    segment_cache: Arc<SegmentCache>,
    manifest_cache: Arc<Mutex<Option<CachedManifest>>>,
    extra_hosts: Arc<Mutex<Vec<String>>>,
}
struct ConnectionGuard {
    conns: Arc<AtomicUsize>,
    activity: Arc<Mutex<Instant>>,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.conns.fetch_sub(1, Ordering::Relaxed);
        if let Ok(mut lock) = self.activity.lock() {
            *lock = Instant::now();
        }
    }
}

/// Detaches the proxy sidecar from the terminal session.
///
/// This deliberately does NOT use `PR_SET_PDEATHSIG`. That flag fires when the
/// *thread* that spawned the child exits, not when the process exits. The sidecar
/// is spawned from a tokio `spawn_blocking` worker, and those workers are retired
/// after ~10 s idle, which silently SIGKILLed the proxy mid-playback (the external
/// player then closed a few seconds after "loading stream"). On Android the sidecar
/// instead watches its parent PID itself, see `run_sidecar`.
fn configure_sidecar_process(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                let _ = libc::setsid();
                libc::signal(libc::SIGHUP, libc::SIG_IGN);
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    {
        crate::player::configure_detached_process(cmd);
    }
}

pub fn spawn_sidecar(
    target_url: &str,
    headers: &[(String, String)],
    subtitle_url: Option<&str>,
    max_height: Option<u64>,
) -> Result<(String, std::process::Child), String> {
    let exe = std::env::current_exe()
        .ok()
        .or_else(|| std::env::args().next().map(PathBuf::from))
        .ok_or_else(|| "unable to locate current executable".to_string())?;

    let token = {
        use rand::RngExt;
        format!("{:032x}", rand::rng().random::<u128>())
    };
    let headers_json = serde_json::json!({"token": token, "headers": headers}).to_string();
    let sub_arg = subtitle_url.unwrap_or("");
    let height_arg = max_height.map(|h| h.to_string()).unwrap_or_default();

    let mut cmd = Command::new(exe);
    cmd.args(["--proxy-for-vlc", target_url, sub_arg, &height_arg]);
    cmd.stdin(Stdio::piped());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::null());
    configure_sidecar_process(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn proxy sidecar: {e}"))?;

    {
        use std::io::Write as _;
        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("failed to capture sidecar stdin".to_string());
        };
        if stdin.write_all(headers_json.as_bytes()).is_err() || stdin.write_all(b"\n").is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("failed to send headers to proxy sidecar".to_string());
        }
    }

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "failed to capture sidecar stdout".to_string())?;

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        let mut line = String::new();
        let _ = std::io::BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });

    let line = rx.recv_timeout(Duration::from_secs(8)).map_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
        "proxy sidecar timed out waiting for PORT line".to_string()
    })?;

    let port: u16 = line
        .trim()
        .strip_prefix("PORT ")
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| {
            let _ = child.kill();
            let _ = child.wait();
            format!("proxy sidecar returned unexpected output: {line:?}")
        })?;

    let proxy_path = if let Some(rest) = target_url.strip_prefix("https://") {
        format!("/https/{rest}")
    } else if let Some(rest) = target_url.strip_prefix("http://") {
        format!("/http/{rest}")
    } else {
        format!("/https/{target_url}")
    };

    Ok((format!("http://127.0.0.1:{port}/{token}{proxy_path}"), child))
}

pub async fn run_sidecar(
    target_url: String,
    subtitle_url: Option<String>,
    max_height: Option<u64>,
) {
    if !target_url.contains("://") {
        log::error!("proxy sidecar requires a target URL, got: {target_url}");
        return;
    }
    let headers_line = tokio::task::spawn_blocking(|| {
        use std::io::BufRead as _;
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        line
    })
    .await
    .unwrap_or_default();
    let (token, headers): (String, Vec<(String, String)>) =
        match serde_json::from_str::<serde_json::Value>(headers_line.trim()) {
            Ok(serde_json::Value::Object(map)) => {
                let token = map
                    .get("token")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let headers = map
                    .get("headers")
                    .map(|v| serde_json::from_value(v.clone()).unwrap_or_default())
                    .unwrap_or_default();
                (token, headers)
            }
            _ => (String::new(), Vec::new()),
        };
    if token.is_empty() {
        log::error!("proxy sidecar received no token on stdin; exiting");
        return;
    }

    let client = crate::net::build_http_client(|| {
        crate::net::http_client_builder_base()
            .http1_only()
            .pool_max_idle_per_host(16)
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 10 {
                    attempt.error("too many redirects")
                } else if (attempt.url().scheme() == "http"
                    && attempt
                        .previous()
                        .last()
                        .is_some_and(|u| u.scheme() == "https"))
                    || !is_safe_proxy_url(attempt.url().as_str())
                {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
    });

    let listener = match TcpListener::bind("127.0.0.1:0").await {
        Ok(l) => l,
        Err(_) => return,
    };

    let port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(_) => return,
    };

    println!("PORT {port}");
    use std::io::Write;
    let _ = std::io::stdout().flush();

    // Android: exit when the parent (the app's Rust process) goes away, so the proxy
    // never outlives the app. Replaces PR_SET_PDEATHSIG, which is thread-scoped.
    #[cfg(target_os = "android")]
    {
        let parent_pid = unsafe { libc::getppid() };
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if unsafe { libc::getppid() } != parent_pid {
                    std::process::exit(0);
                }
            }
        });
    }

    let active_connections = Arc::new(AtomicUsize::new(0));
    let last_activity = Arc::new(Mutex::new(Instant::now()));

    let watchdog_conns = Arc::clone(&active_connections);
    let watchdog_activity = Arc::clone(&last_activity);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            let conns = watchdog_conns.load(Ordering::Relaxed);
            let elapsed = match watchdog_activity.lock() {
                Ok(lock) => lock.elapsed(),
                Err(poisoned) => poisoned.into_inner().elapsed(),
            };
            if conns == 0 && elapsed > Duration::from_secs(WATCHDOG_IDLE_SECS) {
                std::process::exit(0);
            }
        }
    });

    let ctx = ProxyContext {
        proxy_port: port,
        token: token.clone(),
        client,
        auth_headers: Arc::new(headers),
        target_host: extract_host_authority(&target_url),
        subtitle_url,
        max_height,
        segment_cache: Arc::new(SegmentCache::default()),
        manifest_cache: Arc::new(Mutex::new(None)),
        extra_hosts: Arc::new(Mutex::new(Vec::new())),
    };

    if crate::player::is_dash_url(&target_url) {
        let warm_ctx = ctx.clone();
        let warm_url = target_url.clone();
        tokio::spawn(async move {
            warmup_dash_sidecar(&warm_ctx, &warm_url).await;
        });
    }
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(conn) => {
                let _ = conn.0.set_nodelay(true);
                conn
            }
            Err(err) => {
                log::warn!("transient proxy accept error: {err}");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let conn_ctx = ctx.clone();
        let active_conns = Arc::clone(&active_connections);
        let activity = Arc::clone(&last_activity);

        active_conns.fetch_add(1, Ordering::Relaxed);
        {
            if let Ok(mut lock) = activity.lock() {
                *lock = Instant::now();
            }
        }

        tokio::spawn(async move {
            let _guard = ConnectionGuard {
                conns: active_conns,
                activity,
            };
            let _ = handle_connection(stream, &conn_ctx).await;
        });
    }
}

pub(crate) fn is_safe_proxy_url(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host() else {
        return false;
    };
    if crate::config::is_test_environment() {
        return true;
    }
    !is_forbidden_proxy_host(&host)
}

fn is_forbidden_proxy_host(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(domain) => {
            let lower = domain.to_ascii_lowercase();
            lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
        }
        url::Host::Ipv4(ip) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
        }
        url::Host::Ipv6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.to_ipv4_mapped().is_some_and(|v4| {
                    v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
                })
        }
    }
}

pub(crate) fn extract_host_authority(url: &str) -> Option<String> {
    let after_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = after_scheme.split('/').next()?;
    if authority.is_empty() {
        None
    } else {
        Some(authority.to_string())
    }
}

pub(crate) fn should_forward_header(forward_all: bool, name: &str) -> bool {
    forward_all
        || name.eq_ignore_ascii_case("user-agent")
        || name.eq_ignore_ascii_case("referer")
        || name.eq_ignore_ascii_case("origin")
}

async fn read_line_capped(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut limited = tokio::io::AsyncReadExt::take(&mut *reader, MAX_LINE_BYTES as u64 + 2);
    let n = limited.read_until(b'\n', &mut buf).await?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_LINE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "request line too large",
        ));
    }
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

fn is_too_large(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::InvalidData
}

async fn handle_connection(
    stream: TcpStream,
    ctx: &ProxyContext,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let proxy_port = ctx.proxy_port;
    let client = &ctx.client;
    let auth_headers = ctx.auth_headers.as_slice();
    let target_host = ctx.target_host.as_deref();
    let subtitle_url = ctx.subtitle_url.as_deref();
    let max_height = ctx.max_height;
    let (reader, writer) = stream.into_split();
    let mut buf_reader = BufReader::new(reader);
    let mut writer = tokio::io::BufWriter::with_capacity(128 * 1024, writer);

    loop {
        let request_line = match read_line_capped(&mut buf_reader).await {
            Ok(Some(line)) => line,
            Ok(None) => return Ok(()),
            Err(e) if is_too_large(&e) => {
                writer
                    .write_all(b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await?;
                writer.flush().await?;
                return Ok(());
            }
            Err(e) => return Err(Box::new(e)),
        };

        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("GET");
        let path_and_query_raw = parts.next().unwrap_or("/");
        let path_and_query_owned;
        let path_and_query: &str = if ctx.token.is_empty() {
            path_and_query_raw
        } else {
            let expected = format!("/{}/", ctx.token);
            match path_and_query_raw.strip_prefix(expected.as_str()) {
                Some(rest) => {
                    path_and_query_owned = format!("/{rest}");
                    &path_and_query_owned
                }
                None => {
                    let response =
                        "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    writer.write_all(response.as_bytes()).await?;
                    writer.flush().await?;
                    return Ok(());
                }
            }
        };

        let mut range_header = None;
        let mut client_close = false;
        let mut header_count = 0usize;
        loop {
            let header_line = match read_line_capped(&mut buf_reader).await {
                Ok(Some(line)) => line,
                Ok(None) => break,
                Err(e) if is_too_large(&e) => {
                    writer
                        .write_all(b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await?;
                    writer.flush().await?;
                    return Ok(());
                }
                Err(e) => return Err(Box::new(e)),
            };
            let trimmed = header_line.trim();
            if trimmed.is_empty() {
                break;
            }
            header_count += 1;
            if header_count > MAX_HEADERS {
                writer
                    .write_all(b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await?;
                writer.flush().await?;
                return Ok(());
            }
            if let Some((name, val)) = trimmed.split_once(':') {
                if name.trim().eq_ignore_ascii_case("range") {
                    range_header = Some(val.trim().to_string());
                } else if name.trim().eq_ignore_ascii_case("connection") {
                    if val.trim().eq_ignore_ascii_case("close") {
                        client_close = true;
                    }
                }
            }
        }

        let target_url = match extract_target_url(path_and_query) {
            Some(url) => url,
            None => {
                let response =
                    "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                writer.write_all(response.as_bytes()).await?;
                writer.flush().await?;
                return Ok(());
            }
        };
        let extracted_host = extract_host_authority(&target_url);
        let sub_host = subtitle_url.and_then(extract_host_authority);
        let extra_hosts_snapshot: Vec<String> = ctx
            .extra_hosts
            .lock()
            .map(|hosts| hosts.clone())
            .unwrap_or_default();
        let is_allowed = is_safe_proxy_url(&target_url)
            && proxy_host_allowed(
                extracted_host.as_deref(),
                target_host,
                sub_host.as_deref(),
                &extra_hosts_snapshot,
            );
        if !is_allowed {
            let response =
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            writer.write_all(response.as_bytes()).await?;
            writer.flush().await?;
            return Ok(());
        }

        let forward_all_headers = extracted_host.as_deref() == target_host;
        proxy_log(&format!("req {method} {target_url} range={range_header:?}"));

        if method == "GET" && crate::player::is_dash_url(&target_url) {
            let cached_mpd = ctx.manifest_cache.lock().ok().and_then(|g| {
                g.as_ref()
                    .filter(|(u, _)| u == &target_url)
                    .map(|(_, b)| Arc::clone(b))
            });
            if let Some(rewritten_bytes) = cached_mpd {
                let conn_header = if client_close {
                    "Connection: close\r\n"
                } else {
                    "Connection: keep-alive\r\n"
                };
                let headers_out = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/dash+xml\r\nContent-Length: {}\r\n{conn_header}\r\n",
                    rewritten_bytes.len()
                );
                writer.write_all(headers_out.as_bytes()).await?;
                writer.write_all(&rewritten_bytes).await?;
                writer.flush().await?;
                if client_close {
                    return Ok(());
                }
                continue;
            }
        }

        if method == "GET" && is_m4s_segment(&target_url) {
            for next_url in next_dash_segment_urls(&target_url, PREFETCH_LOOKAHEAD) {
                if !ctx.segment_cache.contains_or_in_flight(&next_url) {
                    let cache_clone = Arc::clone(&ctx.segment_cache);
                    let client_clone = client.clone();
                    let headers_clone = Arc::clone(&ctx.auth_headers);
                    tokio::spawn(async move {
                        let _ = fetch_or_get_segment(
                            &cache_clone,
                            &client_clone,
                            &next_url,
                            &headers_clone,
                            forward_all_headers,
                        )
                        .await;
                    });
                }
            }

            let fresh_mode = match range_header.as_deref().map(str::trim) {
                None => Some(false),
                Some("bytes=0-") => Some(true),
                Some(_) => None,
            };
            if let Some(as_partial) = fresh_mode
                && !ctx.segment_cache.contains_or_in_flight(&target_url)
            {
                let stream_conn_hdr = if client_close { "close" } else { "keep-alive" };
                if stream_fresh_segment(
                    &ctx.segment_cache,
                    client,
                    &target_url,
                    auth_headers,
                    forward_all_headers,
                    &mut writer,
                    stream_conn_hdr,
                    as_partial,
                )
                .await?
                {
                    if client_close {
                        return Ok(());
                    }
                    continue;
                }
            }

            match fetch_or_get_segment(
                &ctx.segment_cache,
                client,
                &target_url,
                auth_headers,
                forward_all_headers,
            )
            .await
            {
                Ok((seg_status, content_type, seg_bytes)) => {
                    let conn_hdr = if client_close { "close" } else { "keep-alive" };
                    let total = seg_bytes.len();
                    let parsed_range = range_header
                        .as_deref()
                        .and_then(|r| parse_byte_range_request(r, total));
                    let (out_status, content_range_hdr, body_slice) = if seg_status.is_success()
                        && let Some((start, end)) = parsed_range
                    {
                        (
                            reqwest::StatusCode::PARTIAL_CONTENT,
                            format!("Content-Range: bytes {start}-{end}/{total}\r\n"),
                            &seg_bytes[start..=end],
                        )
                    } else {
                        (seg_status, String::new(), seg_bytes.as_ref())
                    };
                    let response_hdr = format!(
                        "HTTP/1.1 {} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{content_range_hdr}Accept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\nConnection: {conn_hdr}\r\n\r\n",
                        out_status.as_u16(),
                        out_status.canonical_reason().unwrap_or("OK"),
                        body_slice.len()
                    );
                    writer.write_all(response_hdr.as_bytes()).await?;
                    writer.write_all(body_slice).await?;
                    writer.flush().await?;
                    if client_close {
                        return Ok(());
                    }
                    continue;
                }
                Err(e) => {
                    proxy_log(&format!("502 {method} {target_url}: {e:?}"));
                    let body = format!("Gateway Error: {e}");
                    let response = format!(
                        "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    writer.write_all(response.as_bytes()).await?;
                    writer.flush().await?;
                    return Ok(());
                }
            }
        }

        let upstream_res = match send_upstream_with_referer_fallback(
            client,
            method,
            &target_url,
            auth_headers,
            forward_all_headers,
            range_header.as_deref(),
        )
        .await
        {
            Ok(res) => res,
            Err(e) => {
                proxy_log(&format!("502 {method} {target_url}: {e:?}"));
                let body = format!("Gateway Error: {e}");
                let response = format!(
                    "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                writer.write_all(response.as_bytes()).await?;
                writer.flush().await?;
                return Ok(());
            }
        };

        let status = upstream_res.status();
        if !status.is_success() {
            proxy_log(&format!("resp {} {method} {target_url}", status.as_u16()));
        }

        let content_length = upstream_res
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<usize>().ok());

        let is_dash_manifest = crate::player::is_dash_url(&target_url)
            || upstream_res
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|ct| ct.contains("dash+xml") || ct.contains("xml"))
                .unwrap_or(false);

        let within_manifest_limit = content_length.is_none_or(|len| len <= MAX_MANIFEST_BYTES);

        if is_dash_manifest && status.is_success() && within_manifest_limit {
            let manifest_bytes = upstream_res.bytes().await?;
            if manifest_bytes.len() > MAX_MANIFEST_BYTES {
                let body = "Manifest too large";
                writer
                .write_all(
                    format!(
                        "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await?;
                writer.flush().await?;
                return Ok(());
            }
            let manifest_str = String::from_utf8_lossy(&manifest_bytes);
            let mpd_scheme = if target_url.starts_with("https://") {
                Some("https")
            } else if target_url.starts_with("http://") {
                Some("http")
            } else {
                None
            };
            let (rewritten, foreign_authorities) = rewrite_dash_manifest(
                &manifest_str,
                proxy_port,
                &ctx.token,
                target_host,
                mpd_scheme,
                subtitle_url,
                max_height,
            );
            register_extra_hosts(ctx, &foreign_authorities);
            let rewritten_bytes = rewritten.as_bytes();
            if !is_dynamic_mpd(&manifest_bytes)
                && let Ok(mut lock) = ctx.manifest_cache.lock()
            {
                *lock = Some((target_url.clone(), Arc::from(rewritten_bytes)));
            }

            let conn_header = if client_close {
                "Connection: close\r\n"
            } else {
                "Connection: keep-alive\r\n"
            };
            let headers_out = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/dash+xml\r\nContent-Length: {}\r\n{conn_header}\r\n",
                rewritten_bytes.len()
            );
            writer.write_all(headers_out.as_bytes()).await?;
            writer.write_all(rewritten_bytes).await?;
            writer.flush().await?;
            if client_close {
                return Ok(());
            }
            continue;
        }
        let status_line = format!(
            "HTTP/1.1 {} {}\r\n",
            status.as_u16(),
            status.canonical_reason().unwrap_or("OK")
        );
        writer.write_all(status_line.as_bytes()).await?;
        let keep_alive = !client_close && content_length.is_some();
        let headers_bytes =
            format_proxy_response_headers(upstream_res.headers(), &target_url, keep_alive);
        writer.write_all(&headers_bytes).await?;
        writer.flush().await?;
        let mut stream = upstream_res.bytes_stream();
        loop {
            let chunk_result =
                tokio::time::timeout(Duration::from_secs(CHUNK_IDLE_TIMEOUT_SECS), stream.next())
                    .await;
            match chunk_result {
                Ok(Some(Ok(chunk))) => {
                    writer.write_all(&chunk).await?;
                    writer.flush().await?;
                }
                Ok(Some(Err(e))) => return Err(Box::new(e)),
                Ok(None) => break,
                // A stalled upstream is a failed transfer, not a finished file: drop the
                // connection so the player sees an error and retries, instead of a
                // silent early end of video.
                Err(_elapsed) => return Err("upstream stalled".into()),
            }
        }
        writer.flush().await?;

        if !keep_alive {
            return Ok(());
        }
    }
}

const H5_FALLBACK_REFERERS: [Option<&str>; 3] = [
    Some("https://123movienow.cc/"),
    Some("https://h5.aoneroom.com/"),
    None,
];
const H5_PROXY_FALLBACK_UA: &str =
    "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36";

fn build_upstream_request(
    client: &reqwest::Client,
    method: &str,
    target_url: &str,
    auth_headers: &[(String, String)],
    forward_all_headers: bool,
    range_header: Option<&str>,
    referer_override: Option<Option<&str>>,
) -> reqwest::RequestBuilder {
    let mut req = match method {
        "HEAD" => client.head(target_url),
        _ => client.get(target_url),
    };
    let mut has_ua = false;
    for (name, val) in auth_headers {
        if !should_forward_header(forward_all_headers, name) {
            continue;
        }
        if referer_override.is_some()
            && (name.eq_ignore_ascii_case("referer") || name.eq_ignore_ascii_case("origin"))
        {
            continue;
        }
        if name.eq_ignore_ascii_case("user-agent") {
            has_ua = true;
        }
        req = req.header(name.as_str(), val.as_str());
    }
    if let Some(ref_opt) = referer_override {
        if !has_ua {
            req = req.header("User-Agent", H5_PROXY_FALLBACK_UA);
        }
        if let Some(referer) = ref_opt {
            req = req.header("Referer", referer);
        }
    }
    if let Some(range) = range_header {
        req = req.header("Range", range);
    }
    req
}

async fn send_upstream_with_referer_fallback(
    client: &reqwest::Client,
    method: &str,
    target_url: &str,
    auth_headers: &[(String, String)],
    forward_all_headers: bool,
    range_header: Option<&str>,
) -> Result<reqwest::Response, reqwest::Error> {
    let mut res = build_upstream_request(
        client,
        method,
        target_url,
        auth_headers,
        forward_all_headers,
        range_header,
        None,
    )
    .send()
    .await?;

    let status_code = res.status().as_u16();
    let has_cookie = auth_headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
    if (status_code == 403 || status_code == 429)
        && !has_cookie
        && !crate::player::is_dash_url(target_url)
    {
        let initial_referer = auth_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("referer"))
            .map(|(_, v)| v.as_str());
        for candidate in H5_FALLBACK_REFERERS {
            if candidate == initial_referer {
                continue;
            }
            proxy_log(&format!(
                "retry {status_code} {target_url} with referer={candidate:?}"
            ));
            match build_upstream_request(
                client,
                method,
                target_url,
                auth_headers,
                forward_all_headers,
                range_header,
                Some(candidate),
            )
            .send()
            .await
            {
                Ok(retry_res) => {
                    let retry_code = retry_res.status().as_u16();
                    res = retry_res;
                    if retry_code != 403 && retry_code != 429 {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    }

    Ok(res)
}

fn is_m4s_segment(url: &str) -> bool {
    let clean = url
        .split('?')
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("");
    clean.to_ascii_lowercase().ends_with(".m4s")
}

async fn warmup_dash_sidecar(ctx: &ProxyContext, mpd_url: &str) {
    if !is_safe_proxy_url(mpd_url) {
        log::warn!(
            "warmup blocked unsafe manifest URL: {}",
            crate::logging::sanitize_url(mpd_url)
        );
        return;
    }
    if let (Some(allowed), Some(actual)) = (
        ctx.target_host.as_deref(),
        extract_host_authority(mpd_url).as_deref(),
    ) && allowed != actual
    {
        log::warn!(
            "warmup blocked manifest URL off target host: {}",
            crate::logging::sanitize_url(mpd_url)
        );
        return;
    }
    let mut req = ctx.client.get(mpd_url);
    for (name, val) in ctx.auth_headers.iter() {
        req = req.header(name.as_str(), val.as_str());
    }
    let Ok(res) = req.send().await else {
        return;
    };
    if !res.status().is_success() {
        return;
    }
    let Ok(manifest_bytes) = res.bytes().await else {
        return;
    };
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return;
    }
    let manifest_str = String::from_utf8_lossy(&manifest_bytes);
    let mpd_scheme = if mpd_url.starts_with("https://") {
        Some("https")
    } else if mpd_url.starts_with("http://") {
        Some("http")
    } else {
        None
    };
    let (rewritten, foreign_authorities) = rewrite_dash_manifest(
        &manifest_str,
        ctx.proxy_port,
        &ctx.token,
        ctx.target_host.as_deref(),
        mpd_scheme,
        ctx.subtitle_url.as_deref(),
        ctx.max_height,
    );
    register_extra_hosts(ctx, &foreign_authorities);
    if !is_dynamic_mpd(&manifest_bytes)
        && let Ok(mut lock) = ctx.manifest_cache.lock()
    {
        *lock = Some((mpd_url.to_string(), Arc::from(rewritten.as_bytes())));
    }
    let Some((base_dir, _)) = mpd_url.rsplit_once('/') else {
        return;
    };
    let vid_id = if rewritten.contains("id=\"0\"") {
        "0"
    } else if rewritten.contains("id=\"1\"") {
        "1"
    } else {
        "2"
    };
    for rel in [
        format!("init-stream{vid_id}.m4s"),
        "init-stream3.m4s".to_string(),
        format!("chunk-stream{vid_id}-00001.m4s"),
        "chunk-stream3-00001.m4s".to_string(),
    ] {
        let seg_url = format!("{base_dir}/{rel}");
        let seg_host_ok = match (
            ctx.target_host.as_deref(),
            extract_host_authority(&seg_url).as_deref(),
        ) {
            (Some(allowed), Some(actual)) => allowed == actual,
            _ => true,
        };
        if seg_host_ok && !ctx.segment_cache.contains_or_in_flight(&seg_url) {
            let cache_clone = Arc::clone(&ctx.segment_cache);
            let client_clone = ctx.client.clone();
            let headers_clone = Arc::clone(&ctx.auth_headers);
            tokio::spawn(async move {
                let _ = fetch_or_get_segment(
                    &cache_clone,
                    &client_clone,
                    &seg_url,
                    &headers_clone,
                    true,
                )
                .await;
            });
        }
    }
}

fn next_dash_segment_urls(url: &str, count: u32) -> Vec<String> {
    let (base, query_suffix) = match url.find('?') {
        Some(idx) => (&url[..idx], &url[idx..]),
        None => (url, ""),
    };
    if !base.to_ascii_lowercase().ends_with(".m4s") {
        return Vec::new();
    }
    let without_ext = &base[..base.len() - 4];
    let file_stem = without_ext.rsplit('/').next().unwrap_or(without_ext);
    if let Some(init_id) = file_stem.strip_prefix("init-stream") {
        let dir_prefix = &without_ext[..without_ext.len() - file_stem.len()];
        return if init_id == "3" {
            vec![format!("{dir_prefix}init-stream0.m4s{query_suffix}")]
        } else {
            vec![format!("{dir_prefix}init-stream3.m4s{query_suffix}")]
        };
    }
    if file_stem.to_ascii_lowercase().starts_with("init") {
        return Vec::new();
    }
    let digit_count = without_ext
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digit_count == 0 || digit_count > 9 {
        return Vec::new();
    }
    let split_pos = without_ext.len() - digit_count;
    let prefix = &without_ext[..split_pos];
    if !prefix.ends_with(['-', '_', '/']) {
        return Vec::new();
    }
    let digits = &without_ext[split_pos..];
    let Ok(num) = digits.parse::<u64>() else {
        return Vec::new();
    };
    let mut out: Vec<String> = (1..=u64::from(count))
        .map(|step| {
            let next_num = num.saturating_add(step);
            format!("{prefix}{next_num:0digit_count$}.m4s{query_suffix}")
        })
        .collect();

    for vid_tag in ["chunk-stream0-", "chunk-stream1-", "chunk-stream2-"] {
        if let Some(dir_prefix) = prefix.strip_suffix(vid_tag) {
            out.push(format!(
                "{dir_prefix}chunk-stream3-{num:0digit_count$}.m4s{query_suffix}"
            ));
            let next_num = num.saturating_add(1);
            out.push(format!(
                "{dir_prefix}chunk-stream3-{next_num:0digit_count$}.m4s{query_suffix}"
            ));
            break;
        }
    }
    out
}

fn parse_content_range_total(header_val: &str) -> Option<usize> {
    let (_, total_str) = header_val.trim().split_once('/')?;
    total_str.trim().parse::<usize>().ok()
}

fn parse_content_range_start_end(header_val: &str) -> Option<(usize, usize)> {
    let spec = header_val.trim().strip_prefix("bytes ")?;
    let (range, _) = spec.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    Some((
        start.trim().parse::<usize>().ok()?,
        end.trim().parse::<usize>().ok()?,
    ))
}

fn parse_byte_range_request(header_val: &str, total: usize) -> Option<(usize, usize)> {
    if total == 0 {
        return None;
    }
    let spec = header_val.trim().strip_prefix("bytes=")?;
    let (start_str, end_str) = spec.split_once('-')?;
    // "bytes=-N" asks for the last N bytes.
    if start_str.trim().is_empty() {
        let suffix = end_str.trim().parse::<usize>().ok()?;
        return (suffix > 0).then(|| (total.saturating_sub(suffix), total - 1));
    }
    let start = start_str.trim().parse::<usize>().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_str.trim().is_empty() {
        total - 1
    } else {
        end_str.trim().parse::<usize>().ok()?.min(total - 1)
    };
    if start <= end {
        Some((start, end))
    } else {
        None
    }
}

/// Appends a line to `<data>/logs/proxy.log` (the sidecar's stderr is discarded, so this is
/// the only place its upstream errors become visible). The file is reset past 512 KB.
fn proxy_log(msg: &str) {
    use std::io::Write;
    let dir = crate::config::logs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("proxy.log");
    if std::fs::metadata(&path)
        .map(|m| m.len() > 512 * 1024)
        .unwrap_or(false)
    {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

async fn fetch_or_get_segment(
    cache: &Arc<SegmentCache>,
    client: &reqwest::Client,
    url: &str,
    auth_headers: &[(String, String)],
    forward_all_headers: bool,
) -> Result<(reqwest::StatusCode, String, Arc<[u8]>), reqwest::Error> {
    if let Some((ct, data)) = cache.get(url) {
        return Ok((reqwest::StatusCode::OK, ct, data));
    }

    let (is_owner, notify, notified_fut) = match cache.in_flight.lock() {
        Ok(mut lock) => {
            if let Some(existing) = lock.get(url) {
                let n = Arc::clone(existing);
                (false, Arc::clone(&n), Some(n.notified_owned()))
            } else {
                let n = Arc::new(tokio::sync::Notify::new());
                lock.insert(url.to_string(), Arc::clone(&n));
                (true, n, None)
            }
        }
        Err(_) => (true, Arc::new(tokio::sync::Notify::new()), None),
    };

    if let Some(fut) = notified_fut {
        let _ = tokio::time::timeout(Duration::from_secs(15), fut).await;
        if let Some((ct, data)) = cache.get(url) {
            return Ok((reqwest::StatusCode::OK, ct, data));
        }
    }

    let _guard = if is_owner {
        Some(InFlightGuard {
            cache: Arc::clone(cache),
            url: url.to_string(),
            notify,
        })
    } else {
        None
    };

    let (status, content_type, data) =
        fetch_m4s_chunked(client, url, auth_headers, forward_all_headers).await?;
    if !status.is_success() {
        // 401/403 here usually means the signed cookie expired mid-playback.
        proxy_log(&format!("segment HTTP {} for {url}", status.as_u16()));
    }
    if status.is_success() && !data.is_empty() && data.len() <= MAX_SEGMENT_BYTES {
        cache.insert(url.to_string(), content_type.clone(), Arc::clone(&data));
    }
    Ok((status, content_type, data))
}

/// One range request with up to 4 attempts.
async fn fetch_range_chunk(
    client: &reqwest::Client,
    url: &str,
    auth_headers: &[(String, String)],
    forward_all_headers: bool,
    start: usize,
    end: usize,
) -> Result<Vec<u8>, reqwest::Error> {
    for attempt in 0..4u32 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(300 * u64::from(attempt))).await;
        }
        let mut sub_req = client
            .get(url)
            .header("Range", format!("bytes={start}-{end}"));
        for (name, val) in auth_headers {
            if should_forward_header(forward_all_headers, name) {
                sub_req = sub_req.header(name.as_str(), val.as_str());
            }
        }
        let result = match sub_req.send().await.and_then(|r| r.error_for_status()) {
            Ok(res) => {
                let cr_mismatch = res
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_range_start_end)
                    .is_some_and(|(rs, re)| rs != start || re != end);
                if cr_mismatch {
                    proxy_log(&format!(
                        "range {start}-{end} attempt {attempt} content-range mismatch for {url}"
                    ));
                    if attempt < 3 {
                        continue;
                    }
                }
                res.bytes().await.map(|b| b.to_vec())
            }
            Err(e) => Err(e),
        };
        match result {
            Ok(bytes) => {
                if bytes.len() != end.saturating_sub(start).saturating_add(1) && attempt < 3 {
                    proxy_log(&format!(
                        "range {start}-{end} attempt {attempt} short read ({} bytes) for {url}",
                        bytes.len()
                    ));
                    continue;
                }
                return Ok(bytes);
            }
            Err(e) => {
                proxy_log(&format!(
                    "range {start}-{end} attempt {attempt} failed for {url}: {e:?}"
                ));
                if attempt == 3 {
                    return Err(e);
                }
            }
        }
    }
    unreachable!("loop always returns on attempt 3")
}

/// Streams a segment that is not cached to the player while it downloads: the first bytes
/// go out after a single round trip instead of after the whole segment is assembled.
/// Returns `Ok(false)` when nothing was written yet and the caller should use the normal
/// whole-segment path instead.
#[allow(clippy::too_many_arguments)]
async fn stream_fresh_segment<W>(
    cache: &Arc<SegmentCache>,
    client: &reqwest::Client,
    url: &str,
    auth_headers: &[(String, String)],
    forward_all_headers: bool,
    writer: &mut W,
    conn_hdr: &str,
    as_partial: bool,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let first_end = DASH_RANGE_CHUNK_BYTES - 1;
    let mut req = client
        .get(url)
        .header("Range", format!("bytes=0-{first_end}"));
    for (name, val) in auth_headers {
        if should_forward_header(forward_all_headers, name) {
            req = req.header(name.as_str(), val.as_str());
        }
    }
    let Ok(res) = req.send().await else {
        return Ok(false);
    };
    if res.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        return Ok(false);
    }
    let content_type = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let Some(total) = res
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_total)
    else {
        return Ok(false);
    };
    if total == 0 || total > MAX_FETCH_SEGMENT_BYTES {
        return Ok(false);
    }
    let Ok(first) = res.bytes().await else {
        return Ok(false);
    };
    if first.is_empty() || first.len() > total {
        return Ok(false);
    }

    let (status_line, range_line) = if as_partial {
        (
            "206 Partial Content",
            format!("Content-Range: bytes 0-{}/{total}\r\n", total - 1),
        )
    } else {
        ("200 OK", String::new())
    };
    let head = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {total}\r\n{range_line}Accept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\nConnection: {conn_hdr}\r\n\r\n"
    );
    writer.write_all(head.as_bytes()).await?;
    writer.write_all(&first).await?;
    writer.flush().await?;

    let keep = total <= MAX_SEGMENT_BYTES;
    let mut assembled: Vec<u8> = Vec::new();
    if keep {
        assembled.reserve(total);
        assembled.extend_from_slice(&first);
    }
    let mut sent = first.len();

    let mut ranges = Vec::new();
    let mut pos = sent;
    while pos < total {
        let end = (pos + DASH_RANGE_CHUNK_BYTES - 1).min(total - 1);
        ranges.push((pos, end));
        pos = end + 1;
    }
    let chunks = futures::stream::iter(ranges.into_iter().map(|(start, end)| {
        fetch_range_chunk(client, url, auth_headers, forward_all_headers, start, end)
    }))
    .buffered(DASH_PARALLEL_RANGES);
    futures::pin_mut!(chunks);
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        writer.write_all(&chunk).await?;
        writer.flush().await?;
        sent += chunk.len();
        if keep {
            assembled.extend_from_slice(&chunk);
        }
    }
    if sent != total {
        // Headers already promised `total` bytes: drop the connection so the player retries.
        return Err("segment length mismatch".into());
    }
    if keep {
        cache.insert(url.to_string(), content_type, Arc::from(assembled));
    }
    Ok(true)
}

async fn fetch_m4s_chunked(
    client: &reqwest::Client,
    url: &str,
    auth_headers: &[(String, String)],
    forward_all_headers: bool,
) -> Result<(reqwest::StatusCode, String, Arc<[u8]>), reqwest::Error> {
    let first_end = DASH_RANGE_CHUNK_BYTES - 1;
    let mut req = client
        .get(url)
        .header("Range", format!("bytes=0-{first_end}"));
    for (name, val) in auth_headers {
        if should_forward_header(forward_all_headers, name) {
            req = req.header(name.as_str(), val.as_str());
        }
    }

    let res = req.send().await?;
    let status = res.status();
    let content_type = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();

    if !status.is_success() {
        let body = res.bytes().await.unwrap_or_default();
        return Ok((status, content_type, Arc::from(body.as_ref())));
    }

    if status == reqwest::StatusCode::OK {
        let body = res.bytes().await?;
        return Ok((
            reqwest::StatusCode::OK,
            content_type,
            Arc::from(body.as_ref()),
        ));
    }

    let total_opt = res
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_total);
    let first_chunk = res.bytes().await?;

    let Some(total) = total_opt.filter(|&t| t > first_chunk.len() && t <= MAX_FETCH_SEGMENT_BYTES) else {
        return Ok((
            reqwest::StatusCode::OK,
            content_type,
            Arc::from(first_chunk.as_ref()),
        ));
    };

    let mut ranges = Vec::new();
    let mut pos = first_chunk.len();
    while pos < total {
        let end = (pos + DASH_RANGE_CHUNK_BYTES - 1).min(total - 1);
        ranges.push((pos, end));
        pos = end + 1;
    }

    let mut assembled = Vec::with_capacity(total);
    assembled.extend_from_slice(&first_chunk);
    let chunks = futures::stream::iter(ranges.into_iter().map(|(start, end)| {
        fetch_range_chunk(client, url, auth_headers, forward_all_headers, start, end)
    }))
    .buffered(DASH_PARALLEL_RANGES);
    futures::pin_mut!(chunks);
    while let Some(chunk) = chunks.next().await {
        assembled.extend_from_slice(&chunk?);
    }

    Ok((reqwest::StatusCode::OK, content_type, Arc::from(assembled)))
}
fn format_proxy_response_headers(
    headers: &reqwest::header::HeaderMap,
    target_url: &str,
    keep_alive: bool,
) -> Vec<u8> {
    let mut out = Vec::new();
    let clean_path = target_url
        .split('?')
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_srt = clean_path.ends_with(".srt");
    let is_vtt = clean_path.ends_with(".vtt");

    for (header_name, header_val) in headers {
        let name_str = header_name.as_str();
        if (is_srt || is_vtt) && name_str.eq_ignore_ascii_case("content-type") {
            continue;
        }
        if name_str.eq_ignore_ascii_case("content-type")
            || name_str.eq_ignore_ascii_case("content-length")
            || name_str.eq_ignore_ascii_case("content-range")
            || name_str.eq_ignore_ascii_case("accept-ranges")
        {
            if let Ok(val_str) = header_val.to_str() {
                out.extend_from_slice(format!("{name_str}: {val_str}\r\n").as_bytes());
            }
        }
    }

    out.extend_from_slice(b"Access-Control-Allow-Origin: *\r\n");
    if is_srt {
        out.extend_from_slice(b"Content-Type: application/x-subrip\r\n");
    } else if is_vtt {
        out.extend_from_slice(b"Content-Type: text/vtt\r\n");
    }
    if keep_alive {
        out.extend_from_slice(b"Connection: keep-alive\r\n\r\n");
    } else {
        out.extend_from_slice(b"Connection: close\r\n\r\n");
    }
    out
}

fn extract_target_url(path_and_query: &str) -> Option<String> {
    let raw = path_and_query.strip_prefix('/')?;
    if let Some(rest) = raw.strip_prefix("sub/") {
        if let Ok(decoded) = percent_encoding::percent_decode_str(rest).decode_utf8() {
            let s = decoded.into_owned();
            if s.starts_with("http://") || s.starts_with("https://") {
                return Some(s);
            }
        }
    }
    if let Some(rest) = raw.strip_prefix("https/") {
        Some(format!("https://{rest}"))
    } else if let Some(rest) = raw.strip_prefix("http/") {
        Some(format!("http://{rest}"))
    } else if raw.starts_with("proxy?") || raw.contains("&url=") || raw.starts_with("proxy?url=") {
        let query_start = raw.find('?')?;
        let query = &raw[query_start + 1..];
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "url" {
                    return percent_encoding::percent_decode_str(v)
                        .decode_utf8()
                        .ok()
                        .map(|s| s.into_owned())
                        .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
                }
            }
        }
        None
    } else {
        None
    }
}

fn filter_dash_representations(manifest: &str, max_height: u64) -> String {
    let mut reps = Vec::new();
    let mut cursor = 0;
    while let Some(start_rel) = manifest[cursor..].find("<Representation") {
        let start = cursor + start_rel;
        let rest = &manifest[start..];
        if let Some(tag_end_rel) = rest.find('>') {
            let tag_content = &rest[..=tag_end_rel];
            if tag_content.ends_with("/>") {
                let end = start + tag_end_rel + 1;
                reps.push((start, end));
                cursor = end;
            } else if let Some(close_rel) = rest.find("</Representation>") {
                let end = start + close_rel + "</Representation>".len();
                reps.push((start, end));
                cursor = end;
            } else {
                cursor = start + tag_end_rel + 1;
            }
        } else {
            break;
        }
    }

    if reps.is_empty() {
        return manifest.to_string();
    }

    let parse_height = |block: &str| -> Option<u64> {
        let mut search = block;
        while let Some(pos) = search.find("height=") {
            let after = &search[pos + "height=".len()..];
            let quote = after.chars().next()?;
            if quote == '"' || quote == '\'' {
                let digits: String = after[1..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(h) = digits.parse::<u64>() {
                    return Some(h);
                }
            }
            search = after;
        }
        None
    };

    let heights: Vec<Option<u64>> = reps
        .iter()
        .map(|&(s, e)| parse_height(&manifest[s..e]))
        .collect();
    let video_heights: Vec<u64> = heights.iter().filter_map(|&h| h).collect();
    if video_heights.is_empty() {
        return manifest.to_string();
    }

    let target_ceiling = if video_heights.iter().any(|&h| h <= max_height) {
        max_height
    } else {
        *video_heights.iter().min().unwrap_or(&max_height)
    };

    let mut out = String::with_capacity(manifest.len());
    let mut last = 0;
    for (&(s, e), h_opt) in reps.iter().zip(heights.iter()) {
        if let Some(h) = h_opt {
            if *h > target_ceiling {
                out.push_str(&manifest[last..s]);
                last = e;
            }
        }
    }
    out.push_str(&manifest[last..]);
    out
}

fn proxy_host_allowed(
    extracted_host: Option<&str>,
    target_host: Option<&str>,
    sub_host: Option<&str>,
    extra_hosts: &[String],
) -> bool {
    match extracted_host {
        None => false,
        Some(extracted) => {
            extra_hosts.iter().any(|h| h == extracted)
                || match target_host {
                    Some(allowed) => {
                        extracted == allowed || (sub_host.is_some() && Some(extracted) == sub_host)
                    }
                    None => false,
                }
        }
    }
}

fn register_extra_hosts(ctx: &ProxyContext, authorities: &[String]) {
    if authorities.is_empty() {
        return;
    }
    if let Ok(mut lock) = ctx.extra_hosts.lock() {
        for authority in authorities {
            if !lock.iter().any(|a| a == authority) {
                lock.push(authority.clone());
            }
        }
    }
}

fn is_dynamic_mpd(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.contains("type=\"dynamic\"") || text.contains("type='dynamic'")
}

fn rewrite_dash_manifest(
    manifest: &str,
    proxy_port: u16,
    token: &str,
    target_host: Option<&str>,
    target_scheme: Option<&str>,
    subtitle_url: Option<&str>,
    max_height: Option<u64>,
) -> (String, Vec<String>) {
    let Some(host) = target_host else {
        return (manifest.to_string(), Vec::new());
    };

    let filtered_manifest = if let Some(limit) = max_height.filter(|&h| h > 0) {
        filter_dash_representations(manifest, limit)
    } else {
        manifest.to_string()
    };

    let https_prefix = format!("https://{host}/");
    let http_prefix = format!("http://{host}/");
    let mpd_scheme = target_scheme.unwrap_or_else(|| {
        if filtered_manifest.contains(&https_prefix) {
            "https"
        } else {
            "http"
        }
    });

    let token_prefix = if token.is_empty() {
        String::new()
    } else {
        format!("/{token}")
    };
    let proxy_https = format!("http://127.0.0.1:{proxy_port}{token_prefix}/https/{host}/");
    let proxy_http = format!("http://127.0.0.1:{proxy_port}{token_prefix}/http/{host}/");

    let same_host_rewritten = filtered_manifest
        .replace(&https_prefix, &proxy_https)
        .replace(&http_prefix, &proxy_http);
    let (mut rewritten, foreign_authorities) = rewrite_foreign_dash_urls(
        &same_host_rewritten,
        proxy_port,
        &token_prefix,
        mpd_scheme,
        host,
    );

    if let Some(sub) = subtitle_url {
        if !sub.is_empty() {
            let encoded_sub =
                percent_encoding::utf8_percent_encode(sub, percent_encoding::NON_ALPHANUMERIC);
            let sub_proxy_url =
                format!("http://127.0.0.1:{proxy_port}{token_prefix}/sub/{encoded_sub}");
            let sub_mime = match crate::service::subtitle_extension_from_url(sub) {
                "vtt" => "text/vtt",
                "ass" | "ssa" => "text/x-ssa",
                _ => "application/x-subrip",
            };
            let plain = rewritten.find("</Period>");
            let namespaced = rewritten.find("</dash:Period>");
            let closer = match (plain, namespaced) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            if let Some(idx) = closer {
                let closing_tag = if rewritten[idx..].starts_with("</dash:Period>") {
                    "</dash:Period>"
                } else {
                    "</Period>"
                };
                let sub_adaptation_set = format!(
                    r#"<AdaptationSet contentType="text" mimeType="{sub_mime}" lang="en">
    <Role schemeIdUri="urn:mpeg:dash:role:2011" value="subtitle"/>
    <Representation id="sub_en" bandwidth="1000">
      <BaseURL>{sub_proxy_url}</BaseURL>
    </Representation>
  </AdaptationSet>
{closing_tag}"#
                );
                rewritten.replace_range(idx..idx + closing_tag.len(), &sub_adaptation_set);
            }
        }
    }

    (rewritten, foreign_authorities)
}

fn rewrite_foreign_dash_urls(
    manifest: &str,
    proxy_port: u16,
    token_prefix: &str,
    mpd_scheme: &str,
    target_host: &str,
) -> (String, Vec<String>) {
    let bytes = manifest.as_bytes();
    let mut out = String::with_capacity(manifest.len() + 1024);
    let mut authorities: Vec<String> = Vec::new();
    let mut i = 0usize;
    let is_url_start = |idx: usize| -> Option<(&str, usize)> {
        if idx == 0 {
            return None;
        }
        let prev = bytes[idx - 1];
        if prev == b'"' {
            if idx < 2 || bytes[idx - 2] != b'=' {
                return None;
            }
            let mut end = idx - 2;
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            let mut start = end;
            while start > 0
                && (bytes[start - 1].is_ascii_alphanumeric()
                    || matches!(bytes[start - 1], b':' | b'_' | b'-'))
            {
                start -= 1;
            }
            let attr_name = &manifest[start..end];
            if attr_name.eq_ignore_ascii_case("schemeIdUri")
                || attr_name.len() >= 5 && attr_name[..5].eq_ignore_ascii_case("xmlns")
                || attr_name.len() >= 4 && attr_name[..4].eq_ignore_ascii_case("xsi:")
            {
                return None;
            }
        } else if prev != b'>' {
            return None;
        }
        let rest = &manifest[idx..];
        if let Some(r) = rest.strip_prefix("https://") {
            Some(("https", r.len()))
        } else if let Some(r) = rest.strip_prefix("http://") {
            Some(("http", r.len()))
        } else if rest.starts_with("//") {
            Some((mpd_scheme, rest.len()))
        } else if rest.starts_with('/') {
            Some(("", rest.len()))
        } else {
            None
        }
    };
    while i < bytes.len() {
        match is_url_start(i) {
            Some((scheme, _)) => {
                let mut end = i;
                while end < bytes.len()
                    && !matches!(
                        bytes[end],
                        b'"' | b'<' | b'>' | b'\'' | b' ' | b'\t' | b'\r' | b'\n'
                    )
                {
                    end += 1;
                }
                let token = &manifest[i..end];
                if scheme.is_empty() {
                    out.push_str(&format!(
                        "http://127.0.0.1:{proxy_port}{token_prefix}/{mpd_scheme}/{target_host}{token}"
                    ));
                } else {
                    let after_scheme = token
                        .strip_prefix("https://")
                        .or_else(|| token.strip_prefix("http://"))
                        .unwrap_or_else(|| token.strip_prefix("//").unwrap_or(token));
                    let (authority, path_and_query) = match after_scheme.find('/') {
                        Some(slash) => (&after_scheme[..slash], &after_scheme[slash..]),
                        None => (after_scheme, ""),
                    };
                    if authority.eq_ignore_ascii_case(target_host)
                        || authority == format!("127.0.0.1:{proxy_port}")
                    {
                        out.push_str(token);
                    } else {
                        if !authorities.iter().any(|a| a == authority) {
                            authorities.push(authority.to_string());
                        }
                        out.push_str(&format!(
                            "http://127.0.0.1:{proxy_port}{token_prefix}/{scheme}/{authority}{path_and_query}"
                        ));
                    }
                }
                i = end;
            }
            None => {
                let ch_len = manifest[i..].chars().next().map_or(1, |c| c.len_utf8());
                out.push_str(&manifest[i..i + ch_len]);
                i += ch_len;
            }
        }
    }
    (out, authorities)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_target_url() {
        assert_eq!(
            extract_target_url("/https/sacdn.example.com/dash/index.mpd").as_deref(),
            Some("https://sacdn.example.com/dash/index.mpd")
        );
        assert_eq!(
            extract_target_url("/http/example.com/video.mp4").as_deref(),
            Some("http://example.com/video.mp4")
        );
        assert_eq!(
            extract_target_url("/https/example.com/seg.m4s?token=abc&exp=123").as_deref(),
            Some("https://example.com/seg.m4s?token=abc&exp=123")
        );
        assert_eq!(
            extract_target_url("/proxy?url=https%3A%2F%2Fexample.com%2Ffallback.mpd").as_deref(),
            Some("https://example.com/fallback.mpd")
        );
        assert_eq!(extract_target_url("/invalid/path"), None);
    }
    #[test]
    fn test_extract_target_url_sub_rejects_non_http() {
        assert_eq!(
            extract_target_url("/sub/file%3A%2F%2F%2Fetc%2Fpasswd"),
            None
        );
        assert_eq!(extract_target_url("/sub/data%3Atext%2Fhtml%2Chello"), None);
        assert!(
            extract_target_url("/sub/https%3A%2F%2Fcdn.example.com%2Fsub.vtt")
                .as_deref()
                .unwrap_or("")
                .starts_with("https://")
        );
    }

    #[test]
    fn test_extract_host_authority_strips_path_preserves_port() {
        assert_eq!(
            extract_host_authority("https://cdn.example.com/dash/index.mpd").as_deref(),
            Some("cdn.example.com")
        );
        assert_eq!(
            extract_host_authority("http://cdn.example.com:8080/dash/index.mpd").as_deref(),
            Some("cdn.example.com:8080")
        );
        assert_eq!(extract_host_authority("not-a-url"), None);
    }
    #[test]
    fn test_host_whitelist_allows_target_and_subtitle_hosts() {
        let target_host = "video.example.com";
        let subtitle_url = "https://captions.example.com/sub.srt";
        let sub_host = extract_host_authority(subtitle_url);

        let is_allowed = |url: &str| -> bool {
            let host = extract_host_authority(url);
            host.as_deref() == Some(target_host) || (sub_host.is_some() && host == sub_host)
        };

        assert!(is_allowed("https://video.example.com/chunk.m4s"));
        assert!(is_allowed("https://captions.example.com/sub.srt"));
        assert!(!is_allowed("https://evil.example.com/steal"));
        assert!(!is_allowed("https://sub.evil.com/fake"));
    }
    #[test]
    fn test_host_whitelist_rejects_missing_target_host() {
        let target_host: Option<&str> = None;
        let subtitle_url: Option<&str> = None;
        let sub_host = subtitle_url.and_then(extract_host_authority);

        let is_allowed = |url: &str| -> bool {
            let extracted_host = extract_host_authority(url);
            match (target_host, extracted_host.as_deref()) {
                (Some(allowed), Some(extracted)) => {
                    extracted == allowed || (sub_host.is_some() && extracted_host == sub_host)
                }
                _ => false,
            }
        };

        assert!(!is_allowed("https://video.example.com/chunk.m4s"));
        assert!(!is_allowed("http://127.0.0.1:8080"));
    }

    #[test]
    fn test_rewrite_dash_manifest_scoped_to_target_host() {
        let manifest = r#"<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" xsi:schemaLocation="urn:mpeg:dash:schema:mpd:2011 https://standards.iso.org/schema.xsd">
<Period>
  <AdaptationSet>
    <Representation id="1080p">
      <BaseURL>https://sacdn.example.com/dash/123/1080.mp4</BaseURL>
      <SegmentTemplate initialization="https://sacdn.example.com/dash/123/init.m4s" media="seg_$Number$.m4s" />
    </Representation>
  </AdaptationSet>
</Period>
</MPD>"#;

        let (rewritten, _) = rewrite_dash_manifest(
            manifest,
            8888,
            "",
            Some("sacdn.example.com"),
            Some("https"),
            None,
            None,
        );
        assert!(
            rewritten.contains("https://standards.iso.org/schema.xsd"),
            "XML namespace schema must not be corrupted"
        );

        assert!(
            rewritten.contains("http://127.0.0.1:8888/https/sacdn.example.com/dash/123/1080.mp4"),
            "Matching host BaseURL must be rewritten to proxy route"
        );

        assert!(
            rewritten.contains("http://127.0.0.1:8888/https/sacdn.example.com/dash/123/init.m4s"),
            "Matching host initialization URL must be rewritten to proxy route"
        );

        assert!(
            rewritten.contains("media=\"seg_$Number$.m4s\""),
            "Relative media template must remain relative"
        );
    }

    #[test]
    fn test_rewrite_dash_manifest_with_explicit_port() {
        let manifest = r#"<MPD><Period><BaseURL>https://cdn.example.com:8080/dash/seg.mp4</BaseURL></Period></MPD>"#;
        let (rewritten, _) = rewrite_dash_manifest(
            manifest,
            9999,
            "",
            Some("cdn.example.com:8080"),
            Some("https"),
            None,
            None,
        );
        assert!(
            rewritten.contains("http://127.0.0.1:9999/https/cdn.example.com:8080/dash/seg.mp4"),
            "Port must be preserved in proxy route"
        );
    }

    #[test]
    fn test_is_forbidden_proxy_host_blocks_private_and_metadata_targets() {
        for raw in [
            "http://127.0.0.1/secret",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.1/internal",
            "http://192.168.1.1/router",
            "http://localhost/admin",
            "http://[::1]/loopback",
        ] {
            let parsed = url::Url::parse(raw).unwrap();
            let host = parsed.host().unwrap();
            assert!(is_forbidden_proxy_host(&host), "expected forbidden: {raw}");
        }
        let public = url::Url::parse("https://cdn.example.com/seg.m4s").unwrap();
        assert!(!is_forbidden_proxy_host(&public.host().unwrap()));
    }

    #[test]
    fn test_proxy_host_allowed_table() {
        let extra = vec!["cdn2.example.com".to_string()];
        assert!(proxy_host_allowed(
            Some("cdn1.example.com"),
            Some("cdn1.example.com"),
            None,
            &extra
        ));
        assert!(proxy_host_allowed(
            Some("cdn2.example.com"),
            Some("cdn1.example.com"),
            None,
            &extra
        ));
        assert!(proxy_host_allowed(
            Some("subs.example.com"),
            Some("cdn1.example.com"),
            Some("subs.example.com"),
            &extra
        ));
        assert!(!proxy_host_allowed(
            Some("evil.example.com"),
            Some("cdn1.example.com"),
            Some("subs.example.com"),
            &extra
        ));
        assert!(!proxy_host_allowed(
            None,
            Some("cdn1.example.com"),
            None,
            &extra
        ));
    }

    #[test]
    fn test_rewrite_dash_manifest_foreign_urls_and_namespaced_period() {
        let manifest = r#"<dash:MPD><dash:Period><BaseURL>https://other-cdn.example.com/a/seg.m4s</BaseURL></dash:Period></dash:MPD>"#;
        let (rewritten, extras) = rewrite_dash_manifest(
            manifest,
            7777,
            "tok123",
            Some("main.example.com"),
            Some("https"),
            Some("https://subs.example.com/en.vtt"),
            None,
        );
        assert!(rewritten.contains("http://127.0.0.1:7777/tok123/https/other-cdn.example.com/a/seg.m4s"));
        assert!(rewritten.contains("http://127.0.0.1:7777/tok123/sub/"));
        assert!(rewritten.contains("</dash:Period>"));
        assert_eq!(extras, vec!["other-cdn.example.com".to_string()]);
    }
    #[test]
    fn test_format_proxy_response_headers_for_srt_with_query_and_case() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("content-type", "text/plain".parse().unwrap());
        headers.insert("content-length", "1234".parse().unwrap());
        headers.insert("accept-ranges", "bytes".parse().unwrap());
        headers.insert("server", "cloudflare".parse().unwrap());

        let url = "https://cdn.example.com/subs.SRT?token=abc123&expires=999#top";
        let out = String::from_utf8(format_proxy_response_headers(&headers, url, false)).unwrap();
        assert_eq!(out.matches("Access-Control-Allow-Origin: *").count(), 1);
        assert_eq!(out.matches("Content-Type: application/x-subrip").count(), 1);
        assert_eq!(out.matches("Connection: close").count(), 1);
        assert!(!out.contains("text/plain"));
        assert!(out.contains("content-length: 1234"));
        assert!(out.contains("accept-ranges: bytes"));
    }

    #[test]
    fn test_format_proxy_response_headers_for_vtt() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("content-type", "application/octet-stream".parse().unwrap());
        headers.insert("content-length", "500".parse().unwrap());

        let url = "https://cdn.example.com/subs.vtt";
        let out = String::from_utf8(format_proxy_response_headers(&headers, url, false)).unwrap();
        assert_eq!(out.matches("Access-Control-Allow-Origin: *").count(), 1);
        assert_eq!(out.matches("Content-Type: text/vtt").count(), 1);
        assert!(!out.contains("application/octet-stream"));
        assert!(out.contains("content-length: 500"));
    }

    #[test]
    fn test_format_proxy_response_headers_for_media_stream() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("content-type", "video/mp4".parse().unwrap());
        headers.insert("content-length", "10000000".parse().unwrap());

        let url = "https://cdn.example.com/video.mp4";
        let out = String::from_utf8(format_proxy_response_headers(&headers, url, true)).unwrap();
        assert_eq!(out.matches("Access-Control-Allow-Origin: *").count(), 1);
        assert!(out.contains("content-type: video/mp4"));
        assert!(!out.contains("application/x-subrip"));
        assert!(!out.contains("text/vtt"));
    }

    #[test]
    fn test_format_proxy_response_headers_keep_alive() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("content-type", "video/mp4".parse().unwrap());
        headers.insert("content-length", "1000".parse().unwrap());

        let url = "https://cdn.example.com/segment.m4s";
        let out = String::from_utf8(format_proxy_response_headers(&headers, url, true)).unwrap();
        assert!(out.contains("Connection: keep-alive"));
        assert!(!out.contains("Connection: close"));
    }

    #[test]
    fn test_filter_dash_representations_caps_height() {
        let manifest = r#"<MPD>
<Period>
  <AdaptationSet>
    <Representation id="1080" height="1080" bandwidth="800000"><BaseURL>1080.m4s</BaseURL></Representation>
    <Representation id="720" height="720" bandwidth="400000"><BaseURL>720.m4s</BaseURL></Representation>
    <Representation id="480" height="480" bandwidth="200000"><BaseURL>480.m4s</BaseURL></Representation>
  </AdaptationSet>
</Period>
</MPD>"#;
        let filtered = filter_dash_representations(manifest, 720);
        assert!(!filtered.contains("height=\"1080\""));
        assert!(filtered.contains("height=\"720\""));
        assert!(filtered.contains("height=\"480\""));

        let filtered_480 = filter_dash_representations(manifest, 480);
        assert!(!filtered_480.contains("height=\"1080\""));
        assert!(!filtered_480.contains("height=\"720\""));
        assert!(filtered_480.contains("height=\"480\""));
    }

    #[test]
    fn test_next_dash_segment_urls_preserves_zero_padding_and_prefetches_audio() {
        let next = next_dash_segment_urls(
            "https://sbcdn3.hakunaymatata.com/dash/123/chunk-stream0-00721.m4s?token=abc",
            3,
        );
        assert_eq!(
            next,
            vec![
                "https://sbcdn3.hakunaymatata.com/dash/123/chunk-stream0-00722.m4s?token=abc",
                "https://sbcdn3.hakunaymatata.com/dash/123/chunk-stream0-00723.m4s?token=abc",
                "https://sbcdn3.hakunaymatata.com/dash/123/chunk-stream0-00724.m4s?token=abc",
                "https://sbcdn3.hakunaymatata.com/dash/123/chunk-stream3-00721.m4s?token=abc",
                "https://sbcdn3.hakunaymatata.com/dash/123/chunk-stream3-00722.m4s?token=abc",
            ]
        );
        assert_eq!(
            next_dash_segment_urls(
                "https://sbcdn3.hakunaymatata.com/dash/123/init-stream0.m4s",
                3
            ),
            vec!["https://sbcdn3.hakunaymatata.com/dash/123/init-stream3.m4s"]
        );
        assert!(
            next_dash_segment_urls("https://sbcdn3.hakunaymatata.com/dash/123/init.m4s", 3)
                .is_empty()
        );
    }

    #[tokio::test]
    async fn test_fetch_m4s_chunked_splits_ranges_and_caches() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let total_size = 600 * 1024;
        let payload: Arc<Vec<u8>> = Arc::new((0..total_size).map(|i| (i % 253) as u8).collect());
        let request_count = Arc::new(AtomicUsize::new(0));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{port}/dash/chunk-stream0-00001.m4s");

        let srv_payload = Arc::clone(&payload);
        let srv_reqs = Arc::clone(&request_count);
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let data = Arc::clone(&srv_payload);
                let reqs = Arc::clone(&srv_reqs);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let Ok(n) = socket.read(&mut buf).await else {
                        return;
                    };
                    reqs.fetch_add(1, Ordering::Relaxed);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let mut range_val = None;
                    for line in req.lines() {
                        if let Some(v) = line
                            .strip_prefix("Range: bytes=")
                            .or_else(|| line.strip_prefix("range: bytes="))
                        {
                            range_val = Some(v.trim().to_string());
                        }
                    }
                    let total = data.len();
                    let (start, end) = range_val
                        .and_then(|r| {
                            let (s, e) = r.split_once('-')?;
                            Some((
                                s.parse::<usize>().ok()?,
                                e.parse::<usize>().ok()?.min(total - 1),
                            ))
                        })
                        .unwrap_or((0, total - 1));
                    let slice = &data[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/iso.segment\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = socket.write_all(slice).await;
                });
            }
        });

        let client = crate::net::http_client_builder_base().build().unwrap();
        let cache = Arc::new(SegmentCache::default());
        let (status, ct, assembled) = fetch_or_get_segment(&cache, &client, &url, &[], true)
            .await
            .unwrap();
        assert_eq!(status, reqwest::StatusCode::OK);
        assert_eq!(ct, "video/iso.segment");
        assert_eq!(assembled.as_ref(), payload.as_slice());
        let expected_chunks = (total_size as usize).div_ceil(DASH_RANGE_CHUNK_BYTES);
        assert_eq!(request_count.load(Ordering::Relaxed), expected_chunks);

        let (_, _, cached) = fetch_or_get_segment(&cache, &client, &url, &[], true)
            .await
            .unwrap();
        assert_eq!(cached.as_ref(), payload.as_slice());
        assert_eq!(request_count.load(Ordering::Relaxed), expected_chunks);
        server.abort();
    }

    #[tokio::test]
    async fn test_warmup_dash_sidecar_populates_manifest_and_opening_segments() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.contains("/dash/index.mpd") {
                        let mpd = r#"<MPD><Period><AdaptationSet contentType="video"><Representation id="0" height="720" bandwidth="1000"><SegmentTemplate initialization="init-stream$RepresentationID$.m4s" media="chunk-stream$RepresentationID$-$Number%05d$.m4s"/></Representation></AdaptationSet></Period></MPD>"#;
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/dash+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            mpd.len(),
                            mpd
                        );
                        let _ = socket.write_all(hdr.as_bytes()).await;
                    } else {
                        let seg = b"SEGMENT_BYTES";
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/iso.segment\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            seg.len()
                        );
                        let _ = socket.write_all(hdr.as_bytes()).await;
                        let _ = socket.write_all(seg).await;
                    }
                });
            }
        });

        let target_url = format!("http://{addr}/dash/index.mpd");
        let ctx = ProxyContext {
            proxy_port: addr.port(),
            token: String::new(),
            client: crate::net::http_client_builder_base().build().unwrap(),
            auth_headers: Arc::new(Vec::new()),
            target_host: Some(addr.to_string()),
            subtitle_url: None,
            max_height: Some(720),
            segment_cache: Arc::new(SegmentCache::default()),
            manifest_cache: Arc::new(Mutex::new(None)),
            extra_hosts: Arc::new(Mutex::new(Vec::new())),
        };

        warmup_dash_sidecar(&ctx, &target_url).await;
        for _ in 0..20 {
            if ctx
                .segment_cache
                .get(&format!("http://{addr}/dash/chunk-stream0-00001.m4s"))
                .is_some()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        assert!(ctx.manifest_cache.lock().unwrap().is_some());
        assert!(
            ctx.segment_cache
                .get(&format!("http://{addr}/dash/init-stream0.m4s"))
                .is_some()
        );
        assert!(
            ctx.segment_cache
                .get(&format!("http://{addr}/dash/init-stream3.m4s"))
                .is_some()
        );
        assert!(
            ctx.segment_cache
                .get(&format!("http://{addr}/dash/chunk-stream0-00001.m4s"))
                .is_some()
        );
        server.abort();
    }

    #[test]
    fn test_parse_content_range_total() {
        assert_eq!(parse_content_range_total("bytes 0-99/1234"), Some(1234));
        assert_eq!(parse_content_range_total("bytes 0-99/*"), None);
        assert_eq!(parse_content_range_total("garbage"), None);
        assert_eq!(parse_content_range_total("bytes 0-99/"), None);
    }

    #[test]
    fn test_parse_content_range_start_end() {
        assert_eq!(parse_content_range_start_end("bytes 0-99/1234"), Some((0, 99)));
        assert_eq!(parse_content_range_start_end("bytes 100-199/*"), Some((100, 199)));
        assert_eq!(parse_content_range_start_end("garbage"), None);
    }

    #[test]
    fn test_parse_byte_range_request() {
        assert_eq!(parse_byte_range_request("bytes=0-99", 500), Some((0, 99)));
        assert_eq!(parse_byte_range_request("bytes=400-999", 500), Some((400, 499)));
        assert_eq!(parse_byte_range_request("bytes=100-", 500), Some((100, 499)));
        assert_eq!(parse_byte_range_request("bytes=-50", 500), Some((450, 499)));
        assert_eq!(parse_byte_range_request("bytes=600-700", 500), None);
        assert_eq!(parse_byte_range_request("bytes=0-99", 0), None);
    }
}
