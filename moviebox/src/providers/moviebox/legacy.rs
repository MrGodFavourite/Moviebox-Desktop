use crate::providers::moviebox::adapt;
use crate::providers::moviebox::client::{MovieBoxClient, ScraperError};
use crate::providers::moviebox::enc_id;
use crate::providers::moviebox::ugc;
use serde_json::Value;
use std::collections::HashSet;

const EPISODES_PER_PAGE: usize = 20;
const LEGACY_RESOURCE_LIST_PATH: &str = "/wefeed-mobile-bff/subject-api/resource";

/// Recovers missing or deprecation-notice `resourceLink` entries by querying the
/// legacy v1 `/wefeed-mobile-bff/subject-api/resource` endpoint (which automatically
/// receives `version_code = 50020121` in `X-Client-Info`), ported from
/// `hx/source/LegacyResourceList.java` in morphe-patches 1.108.0-dev.7.
pub async fn fill_missing_links(
    client: &MovieBoxClient,
    subject_id: &str,
    rows: &mut [Value],
) -> HashSet<usize> {
    let mut missing_indices: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter_map(|(idx, row)| ugc::is_missing_link(row).then_some(idx))
        .collect();

    if missing_indices.is_empty() {
        return HashSet::new();
    }

    missing_indices.sort_by_key(|&idx| {
        let r = &rows[idx];
        (
            json_u64(r, "se").unwrap_or(0),
            json_u64(r, "resolution").unwrap_or(0),
            json_u64(r, "ep").unwrap_or(0),
        )
    });

    let mut filled = HashSet::new();
    let mut listed_key: Option<(u64, u64)> = None;
    let mut last_listed_ep: u64 = 0;
    let mut listed: Vec<Value> = Vec::new();

    for idx in missing_indices {
        let se = json_u64(&rows[idx], "se").unwrap_or(0);
        let res = json_u64(&rows[idx], "resolution").unwrap_or(0);
        let ep = json_u64(&rows[idx], "ep").unwrap_or(0);

        if listed_key != Some((se, res)) || ep > last_listed_ep {
            let to_ep = ep.saturating_add((EPISODES_PER_PAGE as u64).saturating_sub(1));
            listed_key = Some((se, res));
            last_listed_ep = to_ep;
            listed = match fetch_rows(client, subject_id, se, res, ep, to_ep).await {
                Ok(items) => items,
                Err(error) => {
                    log::warn!(
                        "moviebox legacy resource list {subject_id} s{se}e{ep}@{res}p failed: {error}"
                    );
                    Vec::new()
                }
            };
        }

        if fill_from(&mut rows[idx], &listed) {
            filled.insert(idx);
        }
    }

    log::info!(
        "moviebox legacy resource list {subject_id}: filled {} rows",
        filled.len()
    );
    filled
}

async fn fetch_rows(
    client: &MovieBoxClient,
    subject_id: &str,
    season: u64,
    resolution: u64,
    from_ep: u64,
    to_ep: u64,
) -> Result<Vec<Value>, ScraperError> {
    let encoded = enc_id(subject_id);
    let path = format!(
        "{LEGACY_RESOURCE_LIST_PATH}?subjectId={encoded}&page=1&perPage={EPISODES_PER_PAGE}&all=0&pagerMode=2&resolution={resolution}&se={season}&epFrom={from_ep}&epTo={to_ep}&isVip=true"
    );
    let data = client.get(&path).await?;
    Ok(data
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn fill_from(row: &mut Value, listed: &[Value]) -> bool {
    let target_se = json_u64(row, "se").unwrap_or(0);
    let target_ep = json_u64(row, "ep").unwrap_or(0);
    let target_res = json_u64(row, "resolution").unwrap_or(0);
    let target_size = json_u64(row, "size").unwrap_or(0);

    for candidate in listed {
        let link = candidate
            .get("resourceLink")
            .and_then(Value::as_str)
            .unwrap_or("");
        if link.is_empty() || adapt::is_deprecation_notice_url(link) {
            continue;
        }
        if !ugc::has_resource_id(candidate) {
            continue;
        }
        if json_u64(candidate, "se").unwrap_or(0) == target_se
            && json_u64(candidate, "ep").unwrap_or(0) == target_ep
            && json_u64(candidate, "resolution").unwrap_or(0) == target_res
            && json_u64(candidate, "size").unwrap_or(0) == target_size
        {
            let Some(rid) = candidate
                .get("resourceId")
                .and_then(Value::as_str)
                .map(|s| s.to_string())
                .or_else(|| {
                    candidate
                        .get("resourceId")
                        .and_then(Value::as_u64)
                        .map(|n| n.to_string())
                })
            else {
                continue;
            };
            if let Some(obj) = row.as_object_mut() {
                obj.insert("resourceId".to_string(), Value::String(rid));
                obj.insert("resourceLink".to_string(), Value::String(link.to_string()));
                return true;
            }
        }
    }
    false
}

fn json_u64(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fill_from_matches_episode_resolution_and_size_and_skips_notice() {
        let mut row = json!({
            "se": 1,
            "ep": 2,
            "resolution": 1080,
            "size": "123456789",
            "resourceLink": ""
        });
        let listed = vec![
            json!({
                "se": 1,
                "ep": 2,
                "resolution": 1080,
                "size": "123456789",
                "resourceId": "111",
                "resourceLink": "https://cdn.aoneroom.com/other/upgrade.mp4"
            }),
            json!({
                "se": 1,
                "ep": 2,
                "resolution": 1080,
                "size": "123456789",
                "resourceId": "222",
                "resourceLink": "https://cdn.example.com/real-1080p.mp4"
            }),
        ];
        assert!(fill_from(&mut row, &listed));
        assert_eq!(row["resourceId"], "222");
        assert_eq!(row["resourceLink"], "https://cdn.example.com/real-1080p.mp4");
    }
}
