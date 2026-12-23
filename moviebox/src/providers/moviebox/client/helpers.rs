use crate::providers::moviebox::adapt::{is_preview_stream_url, resolve_dash_manifest_from_policy};
use serde_json::Value;

const UNPACED_CDN_HOST: &str = "sacdn.hakunaymatata.com";
const UPGRADE_NOTICE_PATH: &str = "aoneroom.com/other/";

pub(super) fn is_safe_method(method: &str) -> bool {
    method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD")
}

fn strip_query(path_and_query: &str) -> &str {
    let without_query = path_and_query
        .split(['?', '#'])
        .next()
        .unwrap_or(path_and_query);
    without_query.trim_end_matches('/')
}

fn matches_subject_api_endpoint(path_and_query: &str, endpoint: &str) -> bool {
    let path = strip_query(path_and_query);
    let needle = format!("/wefeed-mobile-bff/subject-api/{endpoint}");
    let Some(idx) = path.find(&needle) else {
        return false;
    };
    let tail = &path[idx + needle.len()..];
    if tail.is_empty() {
        return true;
    }
    let Some(version) = tail.strip_prefix("/v") else {
        return false;
    };
    !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn is_play_info_path(path_and_query: &str) -> bool {
    matches_subject_api_endpoint(path_and_query, "play-info")
}

pub(crate) fn is_resource_list_path(path_and_query: &str) -> bool {
    matches_subject_api_endpoint(path_and_query, "resource")
}

/// Matches the legacy v1 resource list endpoint (`/wefeed-mobile-bff/subject-api/resource`)
/// without a `/vN` suffix (ported from `hx/source/Endpoints.isLegacyResourceList`).
pub(crate) fn is_legacy_resource_list_path(path_and_query: &str) -> bool {
    let path = strip_query(path_and_query);
    let needle = "/wefeed-mobile-bff/subject-api/resource";
    path.find(needle)
        .is_some_and(|idx| path[idx + needle.len()..].is_empty())
}

pub(crate) fn is_resource_position_path(path_and_query: &str) -> bool {
    matches_subject_api_endpoint(path_and_query, "resource-position")
}

pub(crate) fn lists_resource_links(path_and_query: &str) -> bool {
    is_resource_list_path(path_and_query) || is_resource_position_path(path_and_query)
}

pub(crate) fn limits_streams_by_location(path_and_query: &str) -> bool {
    is_play_info_path(path_and_query) || lists_resource_links(path_and_query)
}

pub(crate) fn value_carries_upgrade_notice(value: &Value) -> bool {
    match value {
        Value::String(s) => s.contains(UPGRADE_NOTICE_PATH),
        Value::Array(arr) => arr.iter().any(value_carries_upgrade_notice),
        Value::Object(map) => map.values().any(value_carries_upgrade_notice),
        _ => false,
    }
}

pub(crate) fn has_edge_cache_cookie(data: &Value) -> bool {
    let payload = data.get("data").unwrap_or(data);
    if payload
        .get("signCookie")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains("Edge-Cache-Cookie="))
    {
        return true;
    }
    payload
        .get("streams")
        .or_else(|| payload.get("streamList"))
        .and_then(Value::as_array)
        .is_some_and(|streams| {
            streams.iter().any(|stream| {
                stream
                    .get("signCookie")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains("Edge-Cache-Cookie="))
            })
        })
}

pub(crate) fn is_unpaced_play_info(data: &Value) -> bool {
    let payload = data.get("data").unwrap_or(data);
    let top_cookie = payload
        .get("signCookie")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(streams) = payload
        .get("streams")
        .or_else(|| payload.get("streamList"))
        .and_then(Value::as_array)
    else {
        return false;
    };
    for stream in streams {
        let fmt = stream.get("format").and_then(Value::as_str).unwrap_or("");
        if fmt.eq_ignore_ascii_case("HLS") {
            continue;
        }
        let cookie = stream
            .get("signCookie")
            .and_then(Value::as_str)
            .filter(|c| !c.trim().is_empty())
            .unwrap_or(top_cookie);
        if let Some(mpd) = resolve_dash_manifest_from_policy(cookie) {
            if url::Url::parse(&mpd)
                .ok()
                .and_then(|u| {
                    u.host_str()
                        .map(|h| h.eq_ignore_ascii_case(UNPACED_CDN_HOST))
                })
                .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

fn is_row_without_link(row: Option<&Value>) -> bool {
    row.and_then(Value::as_object).is_some_and(|obj| {
        obj.get("resourceLink")
            .is_some_and(|v| v.as_str().unwrap_or("").is_empty())
    })
}

fn count_rows_without_link(rows: &[Value]) -> usize {
    rows.iter()
        .filter(|row| is_row_without_link(Some(*row)))
        .count()
}

pub(crate) fn are_links_withheld(path_and_query: &str, data: &Value) -> bool {
    if is_play_info_path(path_and_query) {
        let payload = data.get("data").unwrap_or(data);
        let streams = payload
            .get("streams")
            .or_else(|| payload.get("streamList"))
            .and_then(Value::as_array);
        return streams.is_some_and(|arr| arr.is_empty());
    }
    let Some(rows) = data.get("list").and_then(Value::as_array) else {
        return false;
    };
    if is_resource_position_path(path_and_query) {
        return rows.is_empty() || is_row_without_link(rows.first());
    }
    count_rows_without_link(rows) > 0
}

pub(crate) fn is_cdn_throttled(data: &Value) -> bool {
    let payload = data.get("data").unwrap_or(data);
    payload
        .get("cdnThrottleLevel")
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_u64().map(|n| n as i64))
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .unwrap_or(0)
        > 0
}

fn is_preview_only_play_info(data: &Value) -> bool {
    let payload = data.get("data").unwrap_or(data);
    let Some(streams) = payload
        .get("streams")
        .or_else(|| payload.get("streamList"))
        .and_then(Value::as_array)
    else {
        return false;
    };
    if streams.is_empty() {
        return true;
    }
    streams.iter().all(|stream| {
        let url = stream.get("url").and_then(Value::as_str).unwrap_or("");
        url.is_empty() || is_preview_stream_url(url)
    })
}

pub(crate) fn is_cacheable_play_info(payload: &Value) -> bool {
    if is_cdn_throttled(payload) {
        return false;
    }
    if crate::providers::moviebox::placeholder_stream_count(payload) > 0 {
        return false;
    }
    if is_preview_only_play_info(payload) {
        return false;
    }
    true
}
