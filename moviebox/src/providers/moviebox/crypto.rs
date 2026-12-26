use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use md5::Md5;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const DEFAULT_SECRET_BYTES: &[u8] = b"\xef\xa8\x91\x97\x4e\xec\xd3\x14\x8d\xf6\x3a\xa6\x11\x60\x2d\xef\xd1\x01\x25\x9b\xa5\x21\x02\x2c\x57\xae\x05\x66\xbd\x8e";
const SIGNATURE_BODY_MAX_BYTES: usize = 102_400;

type HmacMd5 = Hmac<Md5>;

const STOCK_CERT_SHA256: &str = "03d4b741632d136bc23e2de4c6adcdb7712f1980b619c183221801730bbd0410";
const BUILD_TAG_SALT: &str = "oneroom";
const BUILD_TAG_HEADER: reqwest::header::HeaderName =
    reqwest::header::HeaderName::from_static("x-client-build");
const VIEWER_ADDRESS_HEADER: reqwest::header::HeaderName =
    reqwest::header::HeaderName::from_static("cloudfront-viewer-address");
const BUILD_TAG_INFO_KEY: &str = "X-Client-Build";
const CARRIER_INFO_KEY: &str = "sp_code";
const REGION_INFO_KEY: &str = "region";
const VERSION_CODE_INFO_KEY: &str = "version_code";

pub const MOVIEBOX_APP_ID: &str = "4U01pxRu278GqCZKY9";
pub const MOVIEBOX_VERSION_NAME: &str = "4.0.04.1127.03";
pub const MOVIEBOX_VERSION_CODE: u32 = 50020139;
pub const MOVIEBOX_PLAY_INFO_M_VERSION: &str = "4.0.04";
pub const MOVIEBOX_SIGN_VERSION: &str = "2.0";
pub const PLAYBACK_USER_AGENT: &str = "okhttp/4.12.0";
pub const DEFAULT_REGION: &str = "US";
pub const DEFAULT_LANG: &str = "en";

pub const WITHHELD_FORWARDED_FOR: &str = "unknown";
pub const DIRECT_FILE_CARRIER: &str = "21403";
pub const LEGACY_LIST_VERSION_CODE: u32 = 50020121;
pub const THROTTLE_RETRY_BD_PREFIX: &str = "114.130.128";

#[derive(Debug, Clone, Copy)]
pub struct SignedHeaderOptions<'a> {
    pub forwarded_for: &'a str,
    pub viewer_address: Option<&'a str>,
    pub withhold_carrier: bool,
    pub carrier_override: Option<&'a str>,
    pub version_code_override: Option<u32>,
    pub region: &'a str,
    pub lang: &'a str,
    pub send_region_header: bool,
    pub extended_headers: bool,
}

fn build_tag_stamp(ts_ms: u64, rand_part: u32) -> String {
    format!("{}{:03}000{}", ts_ms / 1000, ts_ms % 1000, rand_part)
}

fn build_tag_for_cert(ts_ms: u64, rand_part: u32, cert_sha256_hex: &str) -> String {
    let stamp = build_tag_stamp(ts_ms, rand_part);
    let hash = crate::cache::md5_hex_bytes(
        format!("{}{}{}", cert_sha256_hex, BUILD_TAG_SALT, stamp).as_bytes(),
    );
    format!("{}.{}-", stamp, hash)
}

fn is_playback_endpoint_url(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .trim_end_matches('/');
    path.ends_with("/wefeed-mobile-bff/subject-api/play-info")
        || path.ends_with("/wefeed-mobile-bff/subject-api/play-info/v2")
        || path.ends_with("/wefeed-mobile-bff/subject-api/resource")
        || path.ends_with("/wefeed-mobile-bff/subject-api/resource/v2")
        || path.ends_with("/wefeed-mobile-bff/subject-api/resource-position")
        || path.ends_with("/wefeed-mobile-bff/subject-api/resource-position/v2")
}

pub fn generate_x_client_build(ts_ms: u64) -> String {
    use rand::RngExt;
    let mut rng = rand::rng();
    build_tag_for_cert(ts_ms, rng.random_range(0..1000), STOCK_CERT_SHA256)
}

fn client_info_with_overrides(
    client_info: &str,
    tag: &str,
    withhold_carrier: bool,
    carrier_override: Option<&str>,
    version_code_override: Option<u32>,
    region: &str,
    is_playback_endpoint: bool,
) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(client_info) else {
        return client_info.to_string();
    };
    if let Some(obj) = value.as_object_mut() {
        obj.insert(
            BUILD_TAG_INFO_KEY.to_string(),
            serde_json::Value::String(tag.to_string()),
        );
        if !region.is_empty() {
            obj.insert(
                REGION_INFO_KEY.to_string(),
                serde_json::Value::String(region.to_string()),
            );
        }
        if is_playback_endpoint {
            obj.insert("brand".to_string(), serde_json::Value::String(String::new()));
        }
        if let Some(carrier) = carrier_override {
            obj.insert(
                CARRIER_INFO_KEY.to_string(),
                serde_json::Value::String(carrier.to_string()),
            );
        } else if withhold_carrier || is_playback_endpoint {
            obj.insert(
                CARRIER_INFO_KEY.to_string(),
                serde_json::Value::String(String::new()),
            );
        }
        if let Some(version_code) = version_code_override {
            obj.insert(
                VERSION_CODE_INFO_KEY.to_string(),
                serde_json::Value::Number(serde_json::Number::from(version_code)),
            );
        }
    }
    serde_json::to_string(&value).unwrap_or_else(|_| client_info.to_string())
}

#[cfg(test)]
fn client_info_with_build_tag(client_info: &str, tag: &str) -> String {
    client_info_with_overrides(client_info, tag, false, None, None, DEFAULT_REGION, false)
}

fn insert_header(
    headers: &mut reqwest::header::HeaderMap,
    name: reqwest::header::HeaderName,
    value: &str,
) {
    match value.parse() {
        Ok(parsed) => {
            headers.insert(name, parsed);
        }
        Err(error) => {
            log::warn!("moviebox signing header skipped: {error}");
        }
    }
}

pub fn generate_x_client_token(ts: u64) -> String {
    let ts_str = ts.to_string();
    let reversed_ts: String = ts_str.chars().rev().collect();
    let hash_val = crate::cache::md5_hex_bytes(reversed_ts.as_bytes());
    format!("{},{}", ts_str, hash_val)
}

fn sorted_query_string(url: &str) -> String {
    let Ok(parsed) = Url::parse(url) else {
        return String::new();
    };

    let mut params = BTreeMap::new();
    for (k, v) in parsed.query_pairs() {
        params
            .entry(k.into_owned())
            .or_insert_with(Vec::new)
            .push(v.into_owned());
    }

    if params.is_empty() {
        return String::new();
    }

    let mut parts = Vec::new();
    for (key, values) in params {
        for val in values {
            parts.push(format!("{}={}", key, val));
        }
    }
    parts.join("&")
}

pub fn build_canonical_string(
    method: &str,
    accept: Option<&str>,
    content_type: Option<&str>,
    url: &str,
    body: Option<&str>,
    timestamp_ms: u64,
) -> String {
    let canonical_url = if let Ok(parsed) = Url::parse(url) {
        let path = parsed.path();
        let query = sorted_query_string(url);
        if query.is_empty() {
            path.to_string()
        } else {
            format!("{}?{}", path, query)
        }
    } else {
        url.to_string()
    };

    let body_bytes = body.map(|b| b.as_bytes());
    let (body_hash, body_length) = if let Some(bytes) = body_bytes {
        let len = bytes.len();
        let truncated = if len > SIGNATURE_BODY_MAX_BYTES {
            &bytes[..SIGNATURE_BODY_MAX_BYTES]
        } else {
            bytes
        };
        (crate::cache::md5_hex_bytes(truncated), len.to_string())
    } else {
        (String::new(), String::new())
    };

    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}",
        method.to_uppercase(),
        accept.unwrap_or(""),
        content_type.unwrap_or(""),
        body_length,
        timestamp_ms,
        body_hash,
        canonical_url
    )
}

pub fn generate_x_tr_signature(
    method: &str,
    accept: Option<&str>,
    content_type: Option<&str>,
    url: &str,
    body: Option<&str>,
    timestamp_ms: u64,
) -> String {
    let canonical = build_canonical_string(method, accept, content_type, url, body, timestamp_ms);
    let Ok(mut mac) = HmacMd5::new_from_slice(DEFAULT_SECRET_BYTES) else {
        log::warn!("moviebox signature fallback: invalid HMAC key material");
        return format!("{}|2|", timestamp_ms);
    };
    mac.update(canonical.as_bytes());
    let sig_b64 = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());

    format!("{}|2|{}", timestamp_ms, sig_b64)
}

pub fn build_signed_headers(
    method: &str,
    url: &str,
    body: Option<&str>,
    auth_token: Option<&str>,
    user_agent: &str,
    client_info: &str,
    spoofed_ip: &str,
) -> reqwest::header::HeaderMap {
    build_signed_headers_with_options(
        method,
        url,
        body,
        auth_token,
        user_agent,
        client_info,
        SignedHeaderOptions {
            forwarded_for: spoofed_ip,
            viewer_address: None,
            withhold_carrier: false,
            carrier_override: None,
            version_code_override: None,
            region: DEFAULT_REGION,
            lang: DEFAULT_LANG,
            send_region_header: false,
            extended_headers: false,
        },
    )
}

pub fn build_signed_headers_with_options(
    method: &str,
    url: &str,
    body: Option<&str>,
    auth_token: Option<&str>,
    user_agent: &str,
    client_info: &str,
    options: SignedHeaderOptions<'_>,
) -> reqwest::header::HeaderMap {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    let accept = "application/json";
    let content_type = "application/json";

    let client_token = generate_x_client_token(ts);
    let signature =
        generate_x_tr_signature(method, Some(accept), Some(content_type), url, body, ts);
    let build_tag = generate_x_client_build(ts);
    let effective_region = if options.region.is_empty() {
        DEFAULT_REGION
    } else {
        options.region
    };
    let effective_lang = if options.lang.is_empty() {
        DEFAULT_LANG
    } else {
        options.lang
    };
    let is_playback = is_playback_endpoint_url(url);
    let client_info = client_info_with_overrides(
        client_info,
        &build_tag,
        options.withhold_carrier,
        options.carrier_override,
        options.version_code_override,
        effective_region,
        is_playback,
    );
    let m_version = if url.contains("/play-info") {
        MOVIEBOX_PLAY_INFO_M_VERSION
    } else {
        MOVIEBOX_VERSION_NAME
    };
    let ts_str = ts.to_string();

    let mut headers = reqwest::header::HeaderMap::new();

    let effective_ua = if is_playback {
        PLAYBACK_USER_AGENT
    } else {
        user_agent
    };
    insert_header(&mut headers, reqwest::header::USER_AGENT, effective_ua);
    insert_header(&mut headers, reqwest::header::ACCEPT, accept);
    insert_header(&mut headers, reqwest::header::CONTENT_TYPE, content_type);
    insert_header(&mut headers, reqwest::header::CONNECTION, "keep-alive");
    if options.extended_headers {
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("appid"),
            MOVIEBOX_APP_ID,
        );
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("region"),
            effective_region,
        );
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("lang"),
            effective_lang,
        );
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("os"),
            "android",
        );
    } else if options.send_region_header {
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("region"),
            effective_region,
        );
    }
    insert_header(
        &mut headers,
        reqwest::header::HeaderName::from_static("x-client-token"),
        &client_token,
    );
    insert_header(
        &mut headers,
        reqwest::header::HeaderName::from_static("x-tr-signature"),
        &signature,
    );
    insert_header(&mut headers, BUILD_TAG_HEADER, &build_tag);
    insert_header(
        &mut headers,
        reqwest::header::HeaderName::from_static("x-client-info"),
        &client_info,
    );
    insert_header(
        &mut headers,
        reqwest::header::HeaderName::from_static("x-client-status"),
        "0",
    );
    if is_playback {
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("x-play-mode"),
            "2",
        );
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("x-family-mode"),
            "0",
        );
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("x-idle-data"),
            "1",
        );
    }
    if options.extended_headers {
        if !is_playback {
            insert_header(
                &mut headers,
                reqwest::header::HeaderName::from_static("x-play-mode"),
                "2",
            );
        }
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("x-m-version"),
            m_version,
        );
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("x-sign-version"),
            MOVIEBOX_SIGN_VERSION,
        );
        insert_header(
            &mut headers,
            reqwest::header::HeaderName::from_static("x-timestamp"),
            &ts_str,
        );
    }
    insert_header(
        &mut headers,
        reqwest::header::HeaderName::from_static("x-forwarded-for"),
        options.forwarded_for,
    );

    if let Some(viewer_address) = options.viewer_address {
        insert_header(&mut headers, VIEWER_ADDRESS_HEADER, viewer_address);
    }

    if let Some(token) = auth_token {
        let bearer = format!("Bearer {}", token);
        insert_header(&mut headers, reqwest::header::AUTHORIZATION, &bearer);
    }

    headers
}

#[cfg(test)]
pub(crate) fn generate_client_info_and_ua() -> (String, String) {
    generate_client_info_and_ua_for_region(&crate::config::resolved_moviebox_region(None))
}

pub(crate) fn generate_client_info_and_ua_for_region(region: &str) -> (String, String) {
    use rand::RngExt;
    let mut rng = rand::rng();

    let android_versions = [
        ("11", "RP1A.200720.011"),
        ("12", "SP1A.210812.016"),
        ("13", "TQ2A.230405.003"),
        ("13", "TQ3A.230805.001"),
        ("14", "UP1A.231005.007"),
        ("14", "AP2A.240805.005"),
        ("15", "AP3A.241005.015"),
    ];
    let redmi_devices = [
        ("SM-S918B", "Samsung"),
        ("SM-A546E", "Samsung"),
        ("SM-M346B", "Samsung"),
        ("Pixel 7", "Google"),
        ("Pixel 8", "Google"),
        ("CPH2449", "OnePlus"),
        ("NE2215", "OnePlus"),
        ("23049PCD8G", "Xiaomi"),
        ("23078RKD5C", "Redmi"),
        ("22101316G", "Redmi"),
        ("2311DRK48G", "POCO"),
        ("A065", "Nothing"),
        ("RMX3741", "realme"),
        ("XT2343-2", "motorola"),
    ];
    let version_codes = [MOVIEBOX_VERSION_CODE];
    let network_types = ["NETWORK_WIFI", "NETWORK_MOBILE"];
    let timezones = [
        "Asia/Kolkata",
        "Asia/Shanghai",
        "Asia/Tokyo",
        "America/New_York",
        "Europe/London",
    ];

    let android = android_versions[rng.random_range(0..android_versions.len())];
    let device = redmi_devices[rng.random_range(0..redmi_devices.len())];
    let version_code = version_codes[rng.random_range(0..version_codes.len())];
    let network = network_types[rng.random_range(0..network_types.len())];
    let timezone = timezones[rng.random_range(0..timezones.len())];
    let gaid = random_uuid();
    let device_id = random_hex(32);

    let user_agent = format!(
        "com.community.oneroom/{} (Linux; U; Android {}; en_US; {}; Build/{}; Cronet/135.0.7012.3)",
        version_code, android.0, device.0, android.1
    );

    let safe_region = crate::config::normalize_region_code(region).unwrap_or_else(|| DEFAULT_REGION.to_string());
    let client_info = format!(
        r#"{{"package_name":"com.community.oneroom","version_name":"{}","version_code":{},"os":"android","os_version":"{}","install_ch":"ps","device_id":"{}","install_store":"ps","gaid":"{}","brand":"{}","model":"{}","system_language":"en","net":"{}","region":"{}","timezone":"{}","sp_code":"40401","X-Play-Mode":"2"}}"#,
        MOVIEBOX_VERSION_NAME, version_code, android.0, device_id, gaid, device.1, device.0, network, safe_region, timezone
    );

    (user_agent, client_info)
}

fn random_hex(len: usize) -> String {
    use rand::RngExt;
    let mut rng = rand::rng();
    (0..len)
        .map(|_| format!("{:x}", rng.random_range(0..16)))
        .collect()
}

fn random_uuid() -> String {
    format!(
        "{}-{}-{}-{}-{}",
        random_hex(8),
        random_hex(4),
        random_hex(4),
        random_hex(4),
        random_hex(12)
    )
}

pub(crate) fn random_device_id() -> String {
    random_hex(32)
}

pub(crate) fn replace_client_info_device_id(client_info: &str, new_device_id: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(client_info) else {
        return client_info.to_string();
    };
    if let Some(obj) = value.as_object_mut() {
        obj.insert(
            "device_id".to_string(),
            serde_json::Value::String(new_device_id.to_string()),
        );
    }
    serde_json::to_string(&value).unwrap_or_else(|_| client_info.to_string())
}

pub(crate) fn random_host_octet() -> u8 {
    use rand::RngExt;
    let mut rng = rand::rng();
    rng.random_range(1..255)
}

pub(crate) fn country_ip_prefix(region: &str) -> Option<&'static str> {
    match region.trim().to_ascii_uppercase().as_str() {
        "AE" => Some("94.204.0"),
        "AR" => Some("186.136.0"),
        "AU" => Some("1.144.0"),
        "BD" => Some("114.130.128"),
        "BE" => Some("109.136.0"),
        "BR" => Some("179.144.0"),
        "CA" => Some("9.96.0"),
        "CH" => Some("85.4.0"),
        "CL" => Some("191.116.0"),
        "CO" => Some("181.144.0"),
        "DE" => Some("53.128.0"),
        "DK" => Some("80.164.0"),
        "EG" => Some("156.176.0"),
        "ES" => Some("83.48.0"),
        "FI" => Some("91.156.0"),
        "FR" => Some("86.224.0"),
        "GB" | "UK" => Some("25.128.0"),
        "HK" => Some("113.254.0"),
        "ID" => Some("39.224.0"),
        "IE" => Some("34.248.0"),
        "IN" => Some("117.224.0"),
        "IT" => Some("79.16.0"),
        "JP" => Some("133.64.0"),
        "KE" => Some("105.56.0"),
        "KR" => Some("121.160.0"),
        "MX" => Some("189.160.0"),
        "MY" => Some("175.140.0"),
        "NG" => Some("105.120.0"),
        "NL" => Some("145.112.0"),
        "NO" => Some("84.212.0"),
        "NZ" => Some("122.60.0"),
        "PH" => Some("49.148.0"),
        "PK" => Some("39.48.0"),
        "PL" => Some("83.16.0"),
        "PT" => Some("85.244.0"),
        "RO" => Some("92.84.0"),
        "SA" => Some("188.52.0"),
        "SE" => Some("78.72.0"),
        "SG" => Some("13.214.0"),
        "TH" => Some("171.100.0"),
        "TR" => Some("78.168.0"),
        "TW" => Some("120.112.0"),
        "US" => Some("29.0.0"),
        "VN" => Some("14.176.0"),
        "ZA" => Some("41.16.0"),
        _ => None,
    }
}

pub(crate) fn spoofed_ip_for_region(region: &str, host_octet: u8) -> String {
    if let Some(prefix) = country_ip_prefix(region) {
        let host = host_octet.clamp(1, 254);
        return format!("{prefix}.{host}");
    }
    random_spoofed_ip()
}

pub(crate) fn random_spoofed_ip() -> String {
    use rand::RngExt;
    let mut rng = rand::rng();

    let prefixes: &[&str] = &[
        "103.241", "49.36", "117.195", "106.198", "122.162", "157.32", "182.70", "103.58", "27.60",
        "59.90",
    ];
    let prefix = prefixes[rng.random_range(0..prefixes.len())];
    let c: u8 = rng.random_range(1..254);
    let d: u8 = rng.random_range(1..254);
    format!("{}.{}.{}", prefix, c, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sorted_query_string() {
        let url = "https://api.example.com/endpoint?b=2&a=1&c=3";
        assert_eq!(sorted_query_string(url), "a=1&b=2&c=3");

        let no_query = "https://api.example.com/endpoint";
        assert_eq!(sorted_query_string(no_query), "");
    }

    #[test]
    fn test_generate_x_client_token() {
        let token = generate_x_client_token(1700000000000);
        let parts: Vec<&str> = token.split(',').collect();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], "1700000000000");
        assert_eq!(parts[1].len(), 32);
    }

    #[test]
    fn test_generate_x_tr_signature() {
        let sig = generate_x_tr_signature(
            "GET",
            Some("application/json"),
            Some("application/json"),
            "https://api.example.com/path?tab=1&page=2",
            None,
            1700000000000,
        );
        let parts: Vec<&str> = sig.split('|').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "1700000000000");
        assert_eq!(parts[1], "2");
        assert!(!parts[2].is_empty());
    }

    #[test]
    fn test_generate_client_info_and_ua() {
        let (ua, client_info) = generate_client_info_and_ua();
        assert!(ua.contains("com.community.oneroom/500201"));
        assert!(ua.contains("Cronet/135.0.7012.3"));

        let parsed: serde_json::Value =
            serde_json::from_str(&client_info).expect("valid JSON client_info");
        assert_eq!(parsed["version_name"], MOVIEBOX_VERSION_NAME);
        assert_eq!(parsed["package_name"], "com.community.oneroom");
        let code = parsed["version_code"]
            .as_i64()
            .expect("version_code is number");
        assert_eq!(code, i64::from(MOVIEBOX_VERSION_CODE));
        assert_eq!(parsed["sp_code"], "40401");
        assert_eq!(parsed["X-Play-Mode"], "2");
    }

    fn test_cert_hex() -> String {
        use sha2::Digest;
        sha2::Sha256::digest(b"stock-certificate")
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect()
    }

    #[test]
    fn test_build_tag_matches_published_vectors() {
        assert_eq!(
            build_tag_for_cert(1700000000123, 45, &test_cert_hex()),
            "170000000012300045.1a8f8b991f95799fba169a8a7f889ebc-"
        );
        assert_eq!(
            build_tag_for_cert(1700000000007, 7, &test_cert_hex()),
            "17000000000070007.d1c4e3525f7a8bf894ffdb6fcda377b2-"
        );
    }

    #[test]
    fn test_generate_x_client_build_format() {
        let tag = generate_x_client_build(1700000000123);
        let (stamp, hash_with_dash) = tag.split_once('.').expect("tag has stamp.hash- shape");
        assert!((17..=19).contains(&stamp.len()));
        assert!(stamp.chars().all(|c| c.is_ascii_digit()));
        assert!(stamp.starts_with("1700000000123"));
        let hash = hash_with_dash
            .strip_suffix('-')
            .expect("X-Client-Build hash ends with trailing dash");
        assert_eq!(hash.len(), 32);
        assert!(
            hash.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
    }

    #[test]
    fn test_client_info_with_build_tag_inserts_and_replaces() {
        let tagged = client_info_with_build_tag(r#"{"device_id":"d1"}"#, "stamp.hash");
        let parsed: serde_json::Value = serde_json::from_str(&tagged).expect("valid JSON");
        assert_eq!(parsed["device_id"], "d1");
        assert_eq!(parsed["X-Client-Build"], "stamp.hash");

        let replaced = client_info_with_build_tag(&tagged, "new.tag");
        let parsed: serde_json::Value = serde_json::from_str(&replaced).expect("valid JSON");
        assert_eq!(parsed["X-Client-Build"], "new.tag");

        assert_eq!(
            client_info_with_build_tag("not json", "stamp.hash"),
            "not json"
        );
    }

    #[test]
    fn test_build_signed_headers_include_build_tag() {
        let (_, client_info) = generate_client_info_and_ua();
        let headers = build_signed_headers(
            "GET",
            "https://api.example.com/path",
            None,
            None,
            "ua",
            &client_info,
            "1.2.3.4",
        );
        let tag = headers
            .get("x-client-build")
            .and_then(|v| v.to_str().ok())
            .expect("x-client-build header present");
        let (stamp, hash_with_dash) = tag.split_once('.').expect("tag shape");
        assert!((17..=19).contains(&stamp.len()));
        assert_eq!(hash_with_dash.strip_suffix('-').map(str::len), Some(32));

        let info = headers
            .get("x-client-info")
            .and_then(|v| v.to_str().ok())
            .expect("x-client-info header present");
        let parsed: serde_json::Value = serde_json::from_str(info).expect("valid JSON");
        assert_eq!(parsed["X-Client-Build"], tag);
        assert_eq!(parsed["sp_code"], "40401");
        assert!(headers.get("cloudfront-viewer-address").is_none());
    }

    #[test]
    fn test_classic_headers_omit_extended_headers() {
        let (_, client_info) = generate_client_info_and_ua_for_region("US");
        let headers = build_signed_headers(
            "GET",
            "https://api6.aoneroom.com/wefeed-mobile-bff/subject-api/play-info/v2?subjectId=1",
            None,
            None,
            "ua",
            &client_info,
            "1.2.3.4",
        );
        for extra in [
            "appid",
            "region",
            "lang",
            "os",
            "x-m-version",
            "x-sign-version",
            "x-timestamp",
            "cloudfront-viewer-address",
        ] {
            assert!(
                headers.get(extra).is_none(),
                "classic mode must not send {extra}"
            );
        }
        assert_eq!(
            headers.get("user-agent").and_then(|v| v.to_str().ok()),
            Some(PLAYBACK_USER_AGENT)
        );
        assert_eq!(
            headers.get("x-play-mode").and_then(|v| v.to_str().ok()),
            Some("2")
        );
        assert_eq!(
            headers.get("x-family-mode").and_then(|v| v.to_str().ok()),
            Some("0")
        );
        assert_eq!(
            headers.get("x-idle-data").and_then(|v| v.to_str().ok()),
            Some("1")
        );
        let info = headers
            .get("x-client-info")
            .and_then(|v| v.to_str().ok())
            .expect("x-client-info header present");
        let parsed: serde_json::Value = serde_json::from_str(info).expect("valid JSON");
        assert_eq!(parsed["region"], "US");
        assert_eq!(parsed["brand"], "");
        assert_eq!(parsed["sp_code"], "");
    }

    #[test]
    fn test_build_signed_headers_with_location_overrides() {
        let (_, client_info) = generate_client_info_and_ua();
        let headers = build_signed_headers_with_options(
            "GET",
            "https://api6.aoneroom.com/wefeed-mobile-bff/subject-api/resource/v2?subjectId=1",
            None,
            None,
            "ua",
            &client_info,
            SignedHeaderOptions {
                forwarded_for: WITHHELD_FORWARDED_FOR,
                viewer_address: Some("145.112.0.42:443"),
                withhold_carrier: true,
                carrier_override: None,
                version_code_override: None,
                region: "SG",
                lang: "en",
                send_region_header: true,
                extended_headers: true,
            },
        );

        assert_eq!(
            headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok()),
            Some("unknown")
        );
        assert_eq!(
            headers
                .get("cloudfront-viewer-address")
                .and_then(|v| v.to_str().ok()),
            Some("145.112.0.42:443")
        );

        let info = headers
            .get("x-client-info")
            .and_then(|v| v.to_str().ok())
            .expect("x-client-info header present");
        let parsed: serde_json::Value = serde_json::from_str(info).expect("valid JSON");
        assert_eq!(parsed["sp_code"], "");
        assert_eq!(parsed["region"], "SG");
        assert!(parsed["X-Client-Build"].as_str().is_some());
        assert_eq!(
            headers.get("appid").and_then(|v| v.to_str().ok()),
            Some(MOVIEBOX_APP_ID)
        );
        assert_eq!(
            headers.get("region").and_then(|v| v.to_str().ok()),
            Some("SG")
        );
        assert_eq!(
            headers.get("x-play-mode").and_then(|v| v.to_str().ok()),
            Some("2")
        );
        assert_eq!(
            headers.get("x-m-version").and_then(|v| v.to_str().ok()),
            Some(MOVIEBOX_VERSION_NAME)
        );
    }

    #[test]
    fn test_extended_play_info_uses_play_info_m_version_header() {
        let (_, client_info) = generate_client_info_and_ua_for_region("US");
        let headers = build_signed_headers_with_options(
            "GET",
            "https://apig.inmoviebox.com/wefeed-mobile-bff/subject-api/play-info/v2?subjectId=1",
            None,
            None,
            "ua",
            &client_info,
            SignedHeaderOptions {
                forwarded_for: "1.2.3.4",
                viewer_address: None,
                withhold_carrier: false,
                carrier_override: None,
                version_code_override: None,
                region: "US",
                lang: "en",
                send_region_header: true,
                extended_headers: true,
            },
        );
        assert_eq!(
            headers.get("x-m-version").and_then(|v| v.to_str().ok()),
            Some(MOVIEBOX_PLAY_INFO_M_VERSION)
        );
        assert_eq!(
            headers.get("x-sign-version").and_then(|v| v.to_str().ok()),
            Some(MOVIEBOX_SIGN_VERSION)
        );
        assert!(headers.get("x-timestamp").is_some());
    }
}