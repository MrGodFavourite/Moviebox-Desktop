use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hickory_resolver::TokioResolver;
use hickory_resolver::config::{LookupIpStrategy, NameServerConfig, ResolverConfig};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// Installs rustls ring CryptoProvider once so reqwest never panics when both
/// ring and aws-lc-rs features are present in the dependency graph.
#[allow(deprecated)]
pub fn init_tls() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

pub const DEFAULT_BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
pub const APP_HTTP_USER_AGENT: &str = concat!("MovieBox-Tui/", env!("CARGO_PKG_VERSION"));

static GLOBAL_RESOLVER: std::sync::LazyLock<Option<Arc<TokioResolver>>> =
    std::sync::LazyLock::new(|| build_resolver().map(Arc::new));

static FALLBACK_RESOLVER: std::sync::LazyLock<Option<Arc<TokioResolver>>> =
    std::sync::LazyLock::new(|| build_fallback_resolver().map(Arc::new));

fn build_fallback_resolver() -> Option<TokioResolver> {
    let mut builder = TokioResolver::builder_with_config(fallback_config(), Default::default());
    builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
    match builder.build() {
        Ok(r) => Some(r),
        Err(e) => {
            log::error!("fallback DNS resolver build failed ({e}); will use OS lookup");
            None
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct FallbackResolver;

impl FallbackResolver {
    pub fn new() -> Self {
        Self
    }
}

fn fallback_config() -> ResolverConfig {
    let servers: Vec<NameServerConfig> = [
        "1.1.1.1",
        "1.0.0.1",
        "8.8.8.8",
        "8.8.4.4",
        "9.9.9.9",
        "149.112.112.112",
    ]
    .into_iter()
    .filter_map(|s| s.parse::<std::net::IpAddr>().ok())
    .map(NameServerConfig::udp_and_tcp)
    .collect();
    ResolverConfig::from_name_servers(servers)
}

fn build_resolver() -> Option<TokioResolver> {
    let use_public_primary = cfg!(target_os = "android")
        || std::env::var("MOVIEBOX_GUI_HOST")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        || std::env::var("MOVIEBOX_DESKTOP")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let mut builder = if use_public_primary {
        TokioResolver::builder_with_config(fallback_config(), Default::default())
    } else {
        match TokioResolver::builder_tokio() {
            Ok(builder) => builder,
            Err(e) => {
                log::warn!(
                    "system DNS resolver failed ({e}); falling back to public DNS (Cloudflare/Google/Quad9)"
                );
                TokioResolver::builder_with_config(fallback_config(), Default::default())
            }
        }
    };
    builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
    match builder.build() {
        Ok(r) => Some(r),
        Err(e) => {
            log::error!("primary DNS resolver build failed ({e}); will use fallback/OS lookup");
            None
        }
    }
}

fn is_non_public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_non_public_ip(std::net::IpAddr::V4(v4)))
        }
    }
}

fn name_allows_non_public(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    if let Ok(ip) = name.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unique_local()
                    || v6
                        .to_ipv4_mapped()
                        .is_some_and(|v4| v4.is_loopback() || v4.is_private())
            }
        };
    }
    let lower = name.trim_end_matches('.').to_ascii_lowercase();
    lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".lan")
        || lower.ends_with(".home")
}

fn filter_public_addrs(name: &str, addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    if name_allows_non_public(name) {
        return addrs;
    }
    addrs
        .into_iter()
        .filter(|a| !is_non_public_ip(a.ip()))
        .collect()
}

#[derive(Debug, Clone)]
struct RuntimeDohConfig {
    mode: String,
    custom_url: String,
}

static RUNTIME_DOH: std::sync::LazyLock<std::sync::RwLock<Option<RuntimeDohConfig>>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(None));

static SYSTEM_RESOLVER: std::sync::LazyLock<Option<Arc<TokioResolver>>> =
    std::sync::LazyLock::new(|| {
        let mut builder = TokioResolver::builder_tokio().ok()?;
        builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
        builder.build().ok().map(Arc::new)
    });

/// Updates the active DoH/DNS provider at runtime (used by Desktop Settings) and clears DoH cache.
pub fn set_runtime_doh_config(provider: &str, custom_url: &str) {
    let mode = provider.trim().to_ascii_lowercase();
    let custom = custom_url.trim().to_string();
    if let Ok(mut guard) = RUNTIME_DOH.write() {
        *guard = Some(RuntimeDohConfig {
            mode,
            custom_url: custom,
        });
    }
    if let Ok(mut cache) = DOH_CACHE.lock() {
        cache.clear();
    }
}

fn is_runtime_system_dns() -> bool {
    RUNTIME_DOH
        .read()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .map(|c| matches!(c.mode.as_str(), "system" | "off" | "none"))
        })
        .unwrap_or(false)
}

static DOH_CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
    let cf_addrs = [
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(1, 1, 1, 1)), 443),
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(1, 0, 0, 1)), 443),
    ];
    let gg_addrs = [
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(8, 8, 8, 8)), 443),
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(8, 8, 4, 4)), 443),
    ];
    let q9_addrs = [
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(9, 9, 9, 9)), 5053),
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(149, 112, 112, 112)), 5053),
    ];
    let ag_addrs = [
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(94, 140, 14, 14)), 443),
        SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(94, 140, 15, 15)), 443),
    ];
    reqwest::Client::builder()
        .no_proxy()
        .resolve_to_addrs("cloudflare-dns.com", &cf_addrs)
        .resolve_to_addrs("dns.google", &gg_addrs)
        .resolve_to_addrs("dns.quad9.net", &q9_addrs)
        .resolve_to_addrs("dns.adguard-dns.com", &ag_addrs)
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(3))
        .pool_idle_timeout(Some(Duration::from_secs(60)))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
});

static DOH_CACHE: std::sync::LazyLock<Mutex<HashMap<String, (Instant, Vec<IpAddr>)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

const DOH_CACHE_TTL: Duration = Duration::from_secs(600);
const DOH_CACHE_MAX_ENTRIES: usize = 256;

const DOH_PREFERRED_SUFFIXES: &[&str] = &[
    "aoneroom.com",
    "inmoviebox.com",
    "hakunaymatata.com",
    "movieboxhd.net",
    "sportslive.wine",
    "workers.dev",
    "pages.dev",
    "strem.fun",
];

pub(crate) fn should_prefer_doh(host: &str) -> bool {
    if name_allows_non_public(host) || host.parse::<IpAddr>().is_ok() {
        return false;
    }
    if let Ok(guard) = RUNTIME_DOH.read() {
        if let Some(cfg) = guard.as_ref() {
            return !matches!(cfg.mode.as_str(), "system" | "off" | "none");
        }
    }
    if let Ok(val) = std::env::var("MOVIEBOX_DOH") {
        if val == "0" || val.eq_ignore_ascii_case("false") {
            return false;
        }
        if val == "1" || val.eq_ignore_ascii_case("true") {
            return true;
        }
    }
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    DOH_PREFERRED_SUFFIXES
        .iter()
        .any(|suffix| lower == *suffix || lower.ends_with(&format!(".{suffix}")))
}

async fn query_doh_endpoint(url: &str, host: &str) -> Vec<IpAddr> {
    let resp = match DOH_CLIENT
        .get(url)
        .header(reqwest::header::ACCEPT, "application/dns-json")
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Ok(json) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let Some(answers) = json.get("Answer").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut ips = Vec::new();
    for ans in answers {
        let rec_type = ans.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
        if rec_type != 1 && rec_type != 28 {
            continue;
        }
        if let Some(data) = ans.get("data").and_then(|v| v.as_str()) {
            if let Ok(ip) = data.trim().parse::<IpAddr>() {
                if !is_non_public_ip(ip) && !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
        }
    }
    if !ips.is_empty() {
        log::debug!("DoH resolved {host} -> {} addr(s)", ips.len());
    }
    ips
}

async fn resolve_via_doh(host: &str) -> Vec<SocketAddr> {
    if name_allows_non_public(host) || host.parse::<IpAddr>().is_ok() {
        return Vec::new();
    }
    let now = Instant::now();
    {
        let cache = DOH_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((expires_at, ips)) = cache.get(host) {
            if *expires_at > now && !ips.is_empty() {
                return ips.iter().map(|ip| SocketAddr::new(*ip, 0)).collect();
            }
        }
    }

    let encoded = encode_path_segment(host);
    let mut endpoints: Vec<String> = Vec::with_capacity(3);
    if let Ok(guard) = RUNTIME_DOH.read() {
        if let Some(cfg) = guard.as_ref() {
            match cfg.mode.as_str() {
                "google" => endpoints.push(format!("https://dns.google/resolve?name={encoded}&type=A")),
                "quad9" => endpoints.push(format!("https://dns.quad9.net:5053/dns-query?name={encoded}&type=A")),
                "adguard" => endpoints.push(format!("https://dns.adguard-dns.com/resolve?name={encoded}&type=A")),
                "custom" if cfg.custom_url.starts_with("https://") => {
                    let sep = if cfg.custom_url.contains('?') { '&' } else { '?' };
                    endpoints.push(format!("{}{sep}name={encoded}&type=A", cfg.custom_url));
                }
                _ => {}
            }
        }
    }
    let cf_url = format!("https://cloudflare-dns.com/dns-query?name={encoded}&type=A");
    let gg_url = format!("https://dns.google/resolve?name={encoded}&type=A");
    if !endpoints.contains(&cf_url) {
        endpoints.push(cf_url);
    }
    if !endpoints.contains(&gg_url) {
        endpoints.push(gg_url);
    }

    let mut ips = Vec::new();
    for ep in &endpoints {
        ips = query_doh_endpoint(ep, host).await;
        if !ips.is_empty() {
            break;
        }
    }

    if !ips.is_empty() {
        let mut cache = DOH_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= DOH_CACHE_MAX_ENTRIES {
            cache.retain(|_, (exp, _)| *exp > now);
            if cache.len() >= DOH_CACHE_MAX_ENTRIES {
                cache.clear();
            }
        }
        cache.insert(host.to_string(), (now + DOH_CACHE_TTL, ips.clone()));
    }

    ips.into_iter().map(|ip| SocketAddr::new(ip, 0)).collect()
}

impl Resolve for FallbackResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let system_dns_mode = is_runtime_system_dns();
        let primary = if system_dns_mode {
            SYSTEM_RESOLVER
                .as_ref()
                .or(GLOBAL_RESOLVER.as_ref())
                .map(Arc::clone)
        } else {
            GLOBAL_RESOLVER.as_ref().map(Arc::clone)
        };
        let fallback = FALLBACK_RESOLVER.as_ref().map(Arc::clone);
        Box::pin(async move {
            let host = name.as_str().to_string();
            let prefer_doh = should_prefer_doh(&host);
            let lookup_to_addrs = |lookup: hickory_resolver::lookup_ip::LookupIp| {
                let addrs: Vec<SocketAddr> = lookup
                    .into_iter()
                    .map(|address| SocketAddr::new(address, 0))
                    .collect();
                filter_public_addrs(&host, addrs)
            };

            // For ISP-blocked streaming/provider domains (or when MOVIEBOX_DOH=1),
            // resolve over HTTPS (1.1.1.1 / 8.8.8.8) first to bypass ISP DNS poisoning.
            if prefer_doh {
                let doh_addrs = resolve_via_doh(&host).await;
                if !doh_addrs.is_empty() {
                    let addrs: Addrs = Box::new(doh_addrs.into_iter());
                    return Ok(addrs);
                }
            }

            let mut saw_non_public = false;
            if let Some(primary) = primary {
                match primary.lookup_ip(&host).await {
                    Ok(lookup) => {
                        let filtered = lookup_to_addrs(lookup);
                        if !filtered.is_empty() {
                            let addrs: Addrs = Box::new(filtered.into_iter());
                            return Ok(addrs);
                        }
                        saw_non_public = true;
                        log::warn!(
                            "primary DNS for {host} resolved only to non-public addresses; trying fallback DNS"
                        );
                    }
                    Err(primary_err) => {
                        log::debug!(
                            "primary DNS lookup for {host} failed ({primary_err}); retrying with fallback public DNS"
                        );
                    }
                }
            }
            if let Some(fallback) = fallback {
                match fallback.lookup_ip(&host).await {
                    Ok(lookup) => {
                        let filtered = lookup_to_addrs(lookup);
                        if !filtered.is_empty() {
                            let addrs: Addrs = Box::new(filtered.into_iter());
                            return Ok(addrs);
                        }
                        saw_non_public = true;
                    }
                    Err(fallback_err) => {
                        log::warn!("fallback DNS lookup for {host} also failed: {fallback_err}");
                    }
                }
            }
            if !prefer_doh && !system_dns_mode {
                let doh_addrs = resolve_via_doh(&host).await;
                if !doh_addrs.is_empty() {
                    let addrs: Addrs = Box::new(doh_addrs.into_iter());
                    return Ok(addrs);
                }
            }
            if !saw_non_public {
                if let Ok(iter) = tokio::net::lookup_host((host.as_str(), 0)).await {
                    let filtered = filter_public_addrs(&host, iter.collect());
                    if !filtered.is_empty() {
                        let addrs: Addrs = Box::new(filtered.into_iter());
                        return Ok(addrs);
                    }
                }
            }
            if saw_non_public {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("{host} resolved only to non-public addresses"),
                )) as Box<dyn std::error::Error + Send + Sync>);
            }
            Err(Box::new(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("DNS lookup failed for {host}"),
            )) as Box<dyn std::error::Error + Send + Sync>)
        })
    }
}

fn shared_dns_resolver() -> Arc<FallbackResolver> {
    static RESOLVER: std::sync::LazyLock<Arc<FallbackResolver>> =
        std::sync::LazyLock::new(|| Arc::new(FallbackResolver::new()));
    RESOLVER.clone()
}

pub fn shared_http_client() -> reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
        build_http_client(|| http_client_builder_base().timeout(std::time::Duration::from_secs(15)))
    });
    CLIENT.clone()
}

pub fn http_client_builder_base() -> reqwest::ClientBuilder {
    #[cfg(target_os = "android")]
    const MAX_IDLE_PER_HOST: usize = 4;
    #[cfg(target_os = "android")]
    const IDLE_TIMEOUT_SECS: u64 = 45;
    #[cfg(not(target_os = "android"))]
    const MAX_IDLE_PER_HOST: usize = 8;
    #[cfg(not(target_os = "android"))]
    const IDLE_TIMEOUT_SECS: u64 = 90;

    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else if !crate::proxy::is_safe_proxy_url(attempt.url().as_str())
                || (attempt.url().scheme() == "http"
                    && attempt
                        .previous()
                        .last()
                        .is_some_and(|u| u.scheme() == "https"))
            {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .dns_resolver(shared_dns_resolver())
        .tcp_nodelay(true)
        .tcp_keepalive(Some(std::time::Duration::from_secs(45)))
        .pool_idle_timeout(Some(std::time::Duration::from_secs(IDLE_TIMEOUT_SECS)))
        .pool_max_idle_per_host(MAX_IDLE_PER_HOST)
        .connect_timeout(std::time::Duration::from_secs(15))
}

pub fn http_client_builder() -> reqwest::ClientBuilder {
    http_client_builder_base().timeout(std::time::Duration::from_secs(60))
}

pub fn build_http_client<F>(make: F) -> reqwest::Client
where
    F: Fn() -> reqwest::ClientBuilder,
{
    match make().build() {
        Ok(client) => client,
        Err(e) => {
            log::error!("http client build failed ({e}); retrying without proxy env");
            make().no_proxy().build().unwrap_or_else(|e2| {
                log::error!("http client build without proxy also failed ({e2}); using default client");
                reqwest::Client::new()
            })
        }
    }
}

pub async fn read_capped(resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, String> {
    use futures::StreamExt;
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("response exceeds {max_bytes} byte cap"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

pub async fn read_capped_text(resp: reqwest::Response, max_bytes: usize) -> Result<String, String> {
    let bytes = read_capped(resp, max_bytes).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub async fn probe_url(url: &str, timeout: std::time::Duration) -> bool {
    static PROBE_CLIENT: std::sync::LazyLock<reqwest::Client> =
        std::sync::LazyLock::new(|| build_http_client(http_client_builder_base));
    match tokio::time::timeout(timeout, PROBE_CLIENT.head(url).send()).await {
        Ok(Ok(resp)) if resp.status().is_success() || resp.status().is_redirection() => {
            return true;
        }
        Ok(Ok(resp)) => {
            log::debug!(
                "probe HEAD non-success for {}: {}",
                crate::logging::sanitize_url(url),
                resp.status()
            );
        }
        Ok(Err(e)) => {
            log::debug!(
                "probe HEAD error for {}: {e}",
                crate::logging::sanitize_url(url)
            );
        }
        Err(_) => {
            log::debug!(
                "probe HEAD timed out for {}",
                crate::logging::sanitize_url(url)
            );
        }
    }
    match tokio::time::timeout(
        timeout,
        PROBE_CLIENT
            .get(url)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .send(),
    )
    .await
    {
        Ok(Ok(resp)) => resp.status().is_success() || resp.status().is_redirection(),
        Ok(Err(e)) => {
            log::debug!(
                "probe GET error for {}: {e}",
                crate::logging::sanitize_url(url)
            );
            false
        }
        Err(_) => false,
    }
}

pub fn is_http_url(source: &str) -> bool {
    let trimmed = source.trim();
    trimmed
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

pub fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for c in segment.chars() {
        if matches!(c, '/' | '?' | '#' | '\\' | '%' | ' ') || c.is_control() {
            for byte in c.encode_utf8(&mut [0u8; 4]).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn open_external_url(url: &str) -> std::io::Result<()> {
    if crate::config::is_test_environment() {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = url;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "external browser launch is not supported on this platform",
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_config_contains_public_resolvers() {
        let config = fallback_config();
        let servers = config.name_servers();
        assert_eq!(servers.len(), 6);
        for expected in ["1.1.1.1", "8.8.8.8", "9.9.9.9"] {
            let ip: std::net::IpAddr = expected.parse().unwrap();
            assert!(
                servers.iter().any(|server| server.ip == ip),
                "missing fallback resolver {expected}"
            );
        }
    }

    #[tokio::test]
    async fn built_resolver_prefers_ipv4_and_ipv6_lookup() {
        let resolver = build_resolver().expect("resolver");
        assert_eq!(
            resolver.options().ip_strategy,
            LookupIpStrategy::Ipv4AndIpv6
        );
    }

    #[tokio::test]
    async fn probe_url_falls_back_from_head_to_ranged_get() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.starts_with("HEAD ") {
                        let _ = stream
                            .write_all(
                                b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n",
                            )
                            .await;
                    } else if req.starts_with("GET ")
                        && req.to_ascii_lowercase().contains("range: bytes=0-0")
                    {
                        let _ = stream
                            .write_all(
                                b"HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\n\r\nX",
                            )
                            .await;
                    } else {
                        let _ = stream
                            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                            .await;
                    }
                }
            }
        });
        let url = format!("http://{addr}/video.mkv");
        assert!(probe_url(&url, std::time::Duration::from_secs(2)).await);
    }
    #[test]
    fn test_is_http_url() {
        assert!(is_http_url("http://example.com"));
        assert!(is_http_url("https://example.com/playlist.m3u8"));
        assert!(is_http_url("   https://example.com   "));
        assert!(!is_http_url("/local/path/file.m3u"));
        assert!(!is_http_url("stremio://addon.example.com"));
        assert!(!is_http_url(""));
    }

    #[test]
    fn test_filter_public_addrs_blocks_rebinding_but_allows_intentional_lan() {
        let loopback = SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0);
        let private = SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 5)),
            0,
        );
        let public = SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(93, 184, 216, 34)),
            0,
        );
        assert!(filter_public_addrs("127.0.0.1.nip.io", vec![loopback]).is_empty());
        assert_eq!(
            filter_public_addrs("cdn.example.com", vec![loopback, public]),
            vec![public]
        );
        assert_eq!(
            filter_public_addrs("172.16.50.7", vec![private]),
            vec![private]
        );
        assert_eq!(
            filter_public_addrs("router.local", vec![private]),
            vec![private]
        );
        assert_eq!(
            filter_public_addrs("127.0.0.1", vec![loopback]),
            vec![loopback]
        );
        let link_local = SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(169, 254, 169, 254)),
            0,
        );
        assert!(filter_public_addrs("169.254.169.254", vec![link_local]).is_empty());
        assert_eq!(
            filter_public_addrs("127.0.0.1.", vec![loopback]),
            vec![loopback]
        );
        let mapped = SocketAddr::new(
            std::net::IpAddr::V6(std::net::Ipv6Addr::from([
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 169, 254, 169, 254,
            ])),
            0,
        );
        assert!(filter_public_addrs("::ffff:169.254.169.254", vec![mapped]).is_empty());
    }

    #[tokio::test]
    async fn test_read_capped_enforces_limit() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf).await;
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123456789",
                        )
                        .await;
                }
            }
        });
        let url = format!("http://{addr}/data");
        let client = reqwest::Client::new();

        let resp = client.get(&url).send().await.unwrap();
        assert!(read_capped(resp, 4).await.is_err());

        let resp = client.get(&url).send().await.unwrap();
        assert_eq!(read_capped(resp, 64).await.unwrap(), b"0123456789");
    }
}
