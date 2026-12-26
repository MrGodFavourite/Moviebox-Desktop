//! Configurable DNS-over-HTTPS (DoH) resolver and latency benchmark.
//!
//! Always verifies TLS certificates via rustls webpki roots. Never falls back to
//! unverified TLS connections. Uses hardcoded bootstrap IPs for built-in DoH
//! endpoints so ISP DNS poisoning of the DoH hostname cannot break DoH itself.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

const CACHE_TTL: Duration = Duration::from_secs(300);

type DnsCache = HashMap<String, (Vec<Ipv4Addr>, Instant)>;

static ACTIVE: RwLock<Option<String>> = RwLock::new(None);
static CACHE: Mutex<Option<DnsCache>> = Mutex::new(None);
static DOH_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn doh_http_client() -> &'static reqwest::Client {
    DOH_HTTP_CLIENT.get_or_init(|| {
        let cf_addrs = [
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 443),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 0, 0, 1)), 443),
        ];
        let gg_addrs = [
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 443),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 4, 4)), 443),
        ];
        let q9_addrs = [
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)), 443),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(149, 112, 112, 112)), 443),
        ];
        let ag_addrs = [
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(94, 140, 14, 14)), 443),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(94, 140, 15, 15)), 443),
        ];
        reqwest::Client::builder()
            .no_proxy()
            .resolve_to_addrs("cloudflare-dns.com", &cf_addrs)
            .resolve_to_addrs("dns.google", &gg_addrs)
            .resolve_to_addrs("dns.quad9.net", &q9_addrs)
            .resolve_to_addrs("dns.adguard-dns.com", &ag_addrs)
            .timeout(Duration::from_secs(5))
            .connect_timeout(Duration::from_secs(3))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Selects the DoH endpoint used by Live TV requests (`system` disables DoH).
pub fn set_active(provider_id: &str, custom_url: &str) {
    if let Ok(mut active) = ACTIVE.write() {
        *active = endpoint_for(provider_id, custom_url);
    }
    if let Ok(mut cache) = CACHE.lock() {
        *cache = None;
    }
}

/// Returns true when a DoH endpoint is currently active (not `system`).
pub fn is_active() -> bool {
    ACTIVE.read().ok().is_some_and(|a| a.is_some())
}

/// A `reqwest` client builder that resolves host names through the selected DoH provider.
pub fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder().dns_resolver(Arc::new(DohResolver))
}

struct DohResolver;

impl Resolve for DohResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = lookup(&host).await?;
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

fn cached(host: &str) -> Option<Vec<Ipv4Addr>> {
    let cache = CACHE.lock().ok()?;
    let (ips, at) = cache.as_ref()?.get(host)?;
    (at.elapsed() < CACHE_TTL).then(|| ips.clone())
}

fn remember(host: &str, ips: &[Ipv4Addr]) {
    if let Ok(mut cache) = CACHE.lock() {
        cache
            .get_or_insert_with(HashMap::new)
            .insert(host.to_string(), (ips.to_vec(), Instant::now()));
    }
}

/// DoH first, falling back to the system resolver. Port 0 is replaced by reqwest.
async fn lookup(host: &str) -> std::io::Result<Vec<SocketAddr>> {
    let endpoint = ACTIVE.read().ok().and_then(|a| a.clone());
    if let Some(endpoint) = endpoint {
        let mut ips = cached(host).unwrap_or_default();
        if ips.is_empty() {
            ips = resolve_a_via_doh(&endpoint, host).await.unwrap_or_default();
            if !ips.is_empty() {
                remember(host, &ips);
            }
        }
        if !ips.is_empty() {
            return Ok(ips
                .into_iter()
                .map(|ip| SocketAddr::from((ip, 0)))
                .collect());
        }
    }
    Ok(tokio::net::lookup_host((host, 0)).await?.collect())
}

#[derive(Debug, Clone, Copy)]
pub struct DohProvider {
    pub id: &'static str,
    pub label: &'static str,
    pub url: &'static str,
}

pub const DOH_PROVIDERS: &[DohProvider] = &[
    DohProvider {
        id: "system",
        label: "System DNS",
        url: "",
    },
    DohProvider {
        id: "cloudflare",
        label: "Cloudflare (1.1.1.1)",
        url: "https://cloudflare-dns.com/dns-query",
    },
    DohProvider {
        id: "google",
        label: "Google (8.8.8.8)",
        url: "https://dns.google/dns-query",
    },
    DohProvider {
        id: "quad9",
        label: "Quad9 (9.9.9.9)",
        url: "https://dns.quad9.net/dns-query",
    },
    DohProvider {
        id: "adguard",
        label: "AdGuard DNS",
        url: "https://dns.adguard-dns.com/dns-query",
    },
    DohProvider {
        id: "custom",
        label: "Custom DoH Endpoint",
        url: "",
    },
];

pub fn endpoint_for(provider_id: &str, custom_url: &str) -> Option<String> {
    if provider_id.eq_ignore_ascii_case("custom") {
        let trimmed = custom_url.trim();
        if trimmed.starts_with("https://") {
            return Some(trimmed.to_string());
        }
        return None;
    }
    DOH_PROVIDERS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(provider_id))
        .filter(|p| !p.url.is_empty())
        .map(|p| p.url.to_string())
}

/// Builds a minimal RFC 1035 DNS A-record query wire packet for `host`.
pub fn build_dns_query_a(host: &str) -> Result<Vec<u8>, String> {
    let trimmed = host.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 {
        return Err("Invalid DNS hostname".to_string());
    }
    let mut pkt = Vec::with_capacity(trimmed.len() + 18);
    // Header: ID=0x1234, Flags=0x0100 (RD=1), QDCOUNT=1, AN=0, NS=0, AR=0
    pkt.extend_from_slice(&[
        0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    for label in trimmed.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return Err("Invalid DNS label length".to_string());
        }
        pkt.push(bytes.len() as u8);
        pkt.extend_from_slice(bytes);
    }
    pkt.push(0);
    // QTYPE = A (1), QCLASS = IN (1)
    pkt.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
    Ok(pkt)
}

/// Parses IPv4 A records from an RFC 1035 DNS wire response safely without panicking.
pub fn parse_dns_response_a(data: &[u8]) -> Vec<Ipv4Addr> {
    if data.len() < 12 {
        return Vec::new();
    }
    let qdcount = u16::from_be_bytes([data[4], data[5]]) as usize;
    let ancount = u16::from_be_bytes([data[6], data[7]]) as usize;
    let mut pos = 12usize;

    for _ in 0..qdcount {
        let Some(next) = skip_dns_name(data, pos) else {
            return Vec::new();
        };
        if next + 4 > data.len() {
            return Vec::new();
        }
        pos = next + 4;
    }

    let mut out = Vec::new();
    for _ in 0..ancount {
        let Some(next) = skip_dns_name(data, pos) else {
            break;
        };
        if next + 10 > data.len() {
            break;
        }
        let rtype = u16::from_be_bytes([data[next], data[next + 1]]);
        let rdlen = u16::from_be_bytes([data[next + 8], data[next + 9]]) as usize;
        let rdata_start = next + 10;
        let Some(rdata_end) = rdata_start.checked_add(rdlen) else {
            break;
        };
        if rdata_end > data.len() {
            break;
        }
        if rtype == 1 && rdlen == 4 {
            out.push(Ipv4Addr::new(
                data[rdata_start],
                data[rdata_start + 1],
                data[rdata_start + 2],
                data[rdata_start + 3],
            ));
        }
        pos = rdata_end;
    }
    out
}

fn skip_dns_name(data: &[u8], mut pos: usize) -> Option<usize> {
    let mut steps = 0usize;
    while pos < data.len() && steps < 128 {
        steps += 1;
        let len = data[pos];
        if len == 0 {
            return Some(pos + 1);
        }
        if (len & 0xC0) == 0xC0 {
            return (pos + 2 <= data.len()).then_some(pos + 2);
        }
        pos = pos.checked_add(1 + len as usize)?;
    }
    None
}

/// Resolves `host` via RFC 8484 POST `application/dns-message` over verified HTTPS.
pub async fn resolve_a_via_doh(endpoint: &str, host: &str) -> Result<Vec<Ipv4Addr>, String> {
    if !endpoint.starts_with("https://") {
        return Err("DoH endpoint must use https://".to_string());
    }
    let query = build_dns_query_a(host)?;
    let client = doh_http_client();

    let resp = client
        .post(endpoint)
        .header("Content-Type", "application/dns-message")
        .header("Accept", "application/dns-message")
        .body(query)
        .send()
        .await
        .map_err(|e| format!("DoH request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("DoH HTTP {}", resp.status().as_u16()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("DoH read failed: {e}"))?;
    Ok(parse_dns_response_a(&bytes))
}

/// Benchmarks all built-in DoH providers against `cloudflare.com`.
pub async fn benchmark_providers() -> Vec<(String, Option<u128>)> {
    let mut results = Vec::new();
    for p in DOH_PROVIDERS {
        if p.url.is_empty() {
            continue;
        }
        let start = Instant::now();
        let latency = match resolve_a_via_doh(p.url, "cloudflare.com").await {
            Ok(ips) if !ips.is_empty() => Some(start.elapsed().as_millis()),
            _ => None,
        };
        results.push((p.id.to_string(), latency));
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_parses_dns_a_packets() {
        let q = build_dns_query_a("example.com").expect("valid host");
        assert!(q.len() > 16);

        // Minimal synthetic response echoing 93.184.216.34
        let mut resp = q.clone();
        resp[7] = 1; // ANCOUNT = 1
        resp.extend_from_slice(&[
            0xC0, 0x0C, // pointer to QNAME
            0x00, 0x01, // TYPE A
            0x00, 0x01, // CLASS IN
            0x00, 0x00, 0x00, 0x3C, // TTL 60
            0x00, 0x04, // RDLENGTH 4
            93, 184, 216, 34,
        ]);
        let ips = parse_dns_response_a(&resp);
        assert_eq!(ips, vec![Ipv4Addr::new(93, 184, 216, 34)]);
    }

    #[test]
    fn rejects_truncated_dns_packet_without_panic() {
        assert!(parse_dns_response_a(&[0, 1, 2]).is_empty());
    }

    #[test]
    fn custom_provider_is_listed_and_resolves_endpoint() {
        assert!(DOH_PROVIDERS.iter().any(|p| p.id == "custom"));
        assert_eq!(
            endpoint_for("custom", "https://dns.example.com/dns-query").as_deref(),
            Some("https://dns.example.com/dns-query")
        );
    }
}
