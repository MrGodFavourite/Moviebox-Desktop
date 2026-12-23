use base64::Engine;
use moviebox_tui::providers::ReleaseProvider;
use moviebox_tui::providers::moviebox::adapt;
use moviebox_tui::providers::moviebox::client::{MovieBoxClient, ScraperError};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
struct RecordedRequest {
    path: String,
    headers: HashMap<String, String>,
}

type HandlerFn = Arc<dyn Fn(RecordedRequest) -> (u16, Vec<(String, String)>, String) + Send + Sync>;

async fn spawn_mock_server(
    handler: HandlerFn,
    delay: Duration,
) -> (
    String,
    Arc<Mutex<Vec<RecordedRequest>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_clone = Arc::clone(&recorded);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let handler = Arc::clone(&handler);
            let recorded_clone = Arc::clone(&recorded_clone);
            tokio::spawn(async move {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let mut buf = vec![0u8; 8192];
                let mut raw = String::new();
                for _ in 0..16 {
                    match tokio::time::timeout(
                        Duration::from_millis(500),
                        socket.read(&mut buf),
                    )
                    .await
                    {
                        Ok(Ok(0)) | Err(_) => break,
                        Ok(Ok(n)) => {
                            raw.push_str(&String::from_utf8_lossy(&buf[..n]));
                            if raw.contains("\r\n\r\n") {
                                break;
                            }
                        }
                        Ok(Err(_)) => break,
                    }
                }
                let mut lines = raw.split("\r\n");
                let first = lines.next().unwrap_or("");
                let path = first.split_whitespace().nth(1).unwrap_or("/").to_string();
                let mut headers = HashMap::new();
                for line in lines {
                    if line.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                let req = RecordedRequest { path, headers };
                recorded_clone.lock().await.push(req.clone());

                let (status, extra_headers, body) = handler(req);
                let reason = match status {
                    200 => "OK",
                    302 => "Found",
                    403 => "Forbidden",
                    500 => "Internal Server Error",
                    _ => "Error",
                };
                let mut resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for (k, v) in extra_headers {
                    resp.push_str(&format!("{k}: {v}\r\n"));
                }
                resp.push_str("\r\n");
                resp.push_str(&body);
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    (format!("http://127.0.0.1:{port}"), recorded, handle)
}

#[tokio::test]
async fn baseline_classic_headers_match_tui() {
    let handler: HandlerFn = Arc::new(|req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_classic_1", "uid": "1"}}).to_string(),
            );
        }
        (200, vec![], json!({"data": {"ok": true}}).to_string())
    });
    let (base, recorded, srv) = spawn_mock_server(handler, Duration::ZERO).await;

    let client = MovieBoxClient::with_hosts_and_options(
        vec![base],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    let _ = client
        .get("/wefeed-mobile-bff/subject-api/get?subjectId=42")
        .await
        .expect("classic GET should succeed");

    let reqs = recorded.lock().await;
    assert_eq!(reqs.len(), 2);
    for req in reqs.iter() {
        for forbidden in [
            "appid",
            "region",
            "lang",
            "os",
            "x-play-mode",
            "x-m-version",
            "x-sign-version",
            "x-timestamp",
            "cloudfront-viewer-address",
        ] {
            assert!(
                !req.headers.contains_key(forbidden),
                "classic mode must not send {forbidden}"
            );
        }
        assert!(req.headers.contains_key("x-tr-signature"));
        assert!(req.headers.contains_key("x-client-build"));
        assert!(req.headers.contains_key("x-client-info"));
        let info: serde_json::Value =
            serde_json::from_str(&req.headers["x-client-info"]).expect("valid client info");
        assert_eq!(info["region"], "US");
        assert_eq!(info["sp_code"], "40401");
    }
    srv.abort();
}

#[tokio::test]
async fn redirect_3xx_triggers_host_failover() {
    let redirect_handler: HandlerFn = Arc::new(|_| {
        (
            302,
            vec![("Location".to_string(), "https://evil.example/".to_string())],
            String::new(),
        )
    });
    let ok_handler: HandlerFn = Arc::new(|req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_failover"}}).to_string(),
            );
        }
        (200, vec![], json!({"data": {"title": "OK"}}).to_string())
    });

    let (base1, rec1, srv1) = spawn_mock_server(redirect_handler, Duration::ZERO).await;
    let (base2, rec2, srv2) = spawn_mock_server(ok_handler, Duration::ZERO).await;

    let client = MovieBoxClient::with_hosts_and_options(
        vec![base1, base2],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    let val = client
        .get("/wefeed-mobile-bff/subject-api/get?subjectId=1")
        .await
        .expect("should fail over past 302 host");
    assert_eq!(val["title"], "OK");
    assert!(!rec1.lock().await.is_empty());
    assert!(!rec2.lock().await.is_empty());
    srv1.abort();
    srv2.abort();
}

#[tokio::test]
async fn region_blocked_403_escalates_once_and_expires() {
    let handler: HandlerFn = Arc::new(|req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_region"}}).to_string(),
            );
        }
        if req.headers.get("region").map(String::as_str) == Some("SG") {
            return (200, vec![], json!({"data": {"title": "SG OK"}}).to_string());
        }
        (
            403,
            vec![],
            "Service not available in current region".to_string(),
        )
    });

    let (base, _rec, srv) = spawn_mock_server(handler, Duration::ZERO).await;
    let client = MovieBoxClient::with_hosts_and_options(
        vec![base],
        false,
        Duration::from_secs(5),
        Duration::from_millis(120),
    );

    let val = client
        .get("/wefeed-mobile-bff/subject-api/get?subjectId=1")
        .await
        .expect("region fallback should succeed");
    assert_eq!(val["title"], "SG OK");
    assert!(client.is_region_escalated());

    tokio::time::sleep(Duration::from_millis(160)).await;
    assert!(
        !client.is_region_escalated(),
        "region escalation flag must expire after TTL"
    );
    srv.abort();
}

#[tokio::test]
async fn plain_403_relogs_in_once_and_network_error_keeps_session() {
    let login_count = Arc::new(AtomicUsize::new(0));
    let login_count_clone = Arc::clone(&login_count);

    let handler: HandlerFn = Arc::new(move |req| {
        if req.path.contains("visitor-login") {
            let n = login_count_clone.fetch_add(1, Ordering::SeqCst) + 1;
            return (
                200,
                vec![],
                json!({"data": {"token": format!("tok_{n}")}}).to_string(),
            );
        }
        if req.path.contains("trigger-500") {
            return (500, vec![], "upstream error".to_string());
        }
        let auth = req.headers.get("authorization").cloned().unwrap_or_default();
        if auth == "Bearer tok_1" {
            return (403, vec![], "token expired".to_string());
        }
        (200, vec![], json!({"data": {"ok": true}}).to_string())
    });

    let (base, _rec, srv) = spawn_mock_server(handler, Duration::ZERO).await;
    let client = MovieBoxClient::with_hosts_and_options(
        vec![base],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );

    let val = client
        .get("/wefeed-mobile-bff/subject-api/get?subjectId=7")
        .await
        .expect("plain 403 should re-login once and succeed");
    assert_eq!(val["ok"], true);
    assert_eq!(login_count.load(Ordering::SeqCst), 2);

    // Now trigger a 500 -> HostsExhausted must NOT wipe the valid session!
    let err = client
        .get("/wefeed-mobile-bff/subject-api/trigger-500")
        .await
        .expect_err("500 should fail");
    assert!(matches!(err, ScraperError::HostsExhausted));
    assert!(
        client.has_session(),
        "network/500 failure must NOT wipe a valid session"
    );
    assert_eq!(
        login_count.load(Ordering::SeqCst),
        2,
        "must not re-login on HostsExhausted"
    );
    srv.abort();
}

#[tokio::test]
async fn request_respects_overall_deadline() {
    let slow_handler: HandlerFn = Arc::new(|_| (200, vec![], json!({"data": {}}).to_string()));
    let (base1, _rec1, srv1) = spawn_mock_server(slow_handler.clone(), Duration::from_secs(3)).await;
    let (base2, _rec2, srv2) = spawn_mock_server(slow_handler, Duration::from_secs(3)).await;

    let client = MovieBoxClient::with_hosts_and_options(
        vec![base1, base2],
        false,
        Duration::from_millis(300),
        Duration::from_secs(60),
    );
    let started = Instant::now();
    let res = client
        .get("/wefeed-mobile-bff/subject-api/get?subjectId=1")
        .await;
    assert!(res.is_err());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "request must stop at the overall deadline"
    );
    srv1.abort();
    srv2.abort();
}

#[tokio::test]
async fn ids_with_special_chars_stay_encoded_on_the_wire() {
    let handler: HandlerFn = Arc::new(|req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_enc"}}).to_string(),
            );
        }
        (200, vec![], json!({"data": {"title": "Enc"}}).to_string())
    });
    let (base, recorded, srv) = spawn_mock_server(handler, Duration::ZERO).await;
    let client = MovieBoxClient::with_hosts_and_options(
        vec![base],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );

    let _ = client.get_details("id&1+2/3").await.expect("details ok");
    let reqs = recorded.lock().await;
    assert!(
        reqs.iter()
            .any(|r| r.path.contains("subjectId=id%261%2B2%2F3")),
        "subjectId must be URL-encoded on the wire"
    );
    srv.abort();
}

#[test]
fn offline_adapt_safety_and_dash_resolution_invariants() {
    // 1. _addon_release injection is ignored
    let injected = json!({
        "_addon_release": {
            "provider": "MovieBox",
            "filename": "Injected",
            "mirrors": [{"label": "Evil", "resolver_url": "http://127.0.0.1/evil.mp4", "headers": [], "direct_file": true}]
        },
        "title": "Real Movie",
        "resourceLink": "https://cdn.example.com/real.mp4"
    });
    let rel = adapt::moviebox_resource_item_to_release(&injected);
    assert_eq!(rel.filename, "Real Movie");
    assert_eq!(rel.direct_url(), Some("https://cdn.example.com/real.mp4"));

    // 2. DASH policy picks highest resolution Statement
    let policy = json!({
        "Statement": [
            {"Resource": "https://cdn.example.com/dash/480p/item/*"},
            {"Resource": "https://cdn.example.com/dash/1080p/item/*"},
            {"Resource": "https://cdn.example.com/hls/2160p/item/*"}
        ]
    });
    let b64 = base64::engine::general_purpose::STANDARD.encode(policy.to_string().as_bytes());
    let cookie = format!("CloudFront-Policy={b64};CloudFront-Signature=abc;");
    assert_eq!(
        adapt::resolve_dash_manifest_from_policy(&cookie).as_deref(),
        Some("https://cdn.example.com/dash/1080p/item/index.mpd")
    );

    // 3. Series detector fixture preserves season/episode
    let detector = json!({
        "title": "Show",
        "resourceDetectors": [{
            "downloadUrl": "https://cdn.example.com/s01e03.mp4",
            "resourceLink": "Show 720p",
            "resourceId": "r3"
        }]
    });
    let det_releases = adapt::moviebox_detector_json_to_releases(&detector, 1, 3, "UA");
    assert_eq!(det_releases.len(), 1);
    assert_eq!(det_releases[0].season, Some(1));
    assert_eq!(det_releases[0].episode, Some(3));
}

#[tokio::test]
async fn preview_is_hidden_when_full_stream_exists() {
    let handler: HandlerFn = Arc::new(|req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_prev"}}).to_string(),
            );
        }
        if req.path.contains("/play-info") {
            return (
                200,
                vec![],
                json!({
                    "data": {
                        "title": "Movie",
                        "streams": [{
                            "id": "p1",
                            "url": "https://cdn.example.com/preview/clip.mp4",
                            "resolutions": "720",
                            "duration": 120,
                            "format": "MP4"
                        }]
                    }
                })
                .to_string(),
            );
        }
        if req.path.contains("/subject-api/get") {
            return (
                200,
                vec![],
                json!({
                    "data": {
                        "title": "Movie",
                        "resourceDetectors": [{
                            "downloadUrl": "https://cdn.example.com/full_1080p.mp4",
                            "resourceLink": "Movie 1080p",
                            "resourceId": "f1"
                        }]
                    }
                })
                .to_string(),
            );
        }
        (200, vec![], json!({"data": {"list": []}}).to_string())
    });

    let (base, _rec, srv) = spawn_mock_server(handler, Duration::ZERO).await;
    let client = MovieBoxClient::with_hosts_and_options(
        vec![base],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    let releases = client
        .episode_streams("99", 0, 0)
        .await
        .expect("episode_streams ok");
    assert_eq!(releases.len(), 1);
    assert_eq!(
        releases[0].direct_url(),
        Some("https://cdn.example.com/full_1080p.mp4")
    );
    srv.abort();
}

#[tokio::test]
async fn withheld_links_rotate_viewer_address_profiles_and_set_direct_carrier() {
    let handler: HandlerFn = Arc::new(|req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_link_rot"}}).to_string(),
            );
        }
        if req.path.contains("/resource-position") {
            let info: serde_json::Value =
                serde_json::from_str(&req.headers["x-client-info"]).expect("valid client info");
            assert_eq!(
                info["sp_code"], "21403",
                "resource-position must send direct file carrier 21403"
            );
        }
        let viewer = req
            .headers
            .get("cloudfront-viewer-address")
            .map(String::as_str)
            .unwrap_or("");
        if viewer.starts_with("53.128.0.") && viewer.ends_with(":443") {
            return (
                200,
                vec![],
                json!({
                    "data": {
                        "list": [{
                            "resourceId": "r1",
                            "resourceLink": "https://cdn.example.com/movie.mp4"
                        }]
                    }
                })
                .to_string(),
            );
        }
        (
            200,
            vec![],
            json!({
                "data": {
                    "list": [{
                        "resourceId": "r1",
                        "resourceLink": ""
                    }]
                }
            })
            .to_string(),
        )
    });

    let (base, recorded, srv) = spawn_mock_server(handler, Duration::ZERO).await;
    let client = MovieBoxClient::with_hosts_and_options(
        vec![base],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    let val = client
        .get_resource_position("10", "r1", "")
        .await
        .expect("resource-position should recover via DE viewer profile");
    assert_eq!(
        val["list"][0]["resourceLink"],
        "https://cdn.example.com/movie.mp4"
    );

    let reqs = recorded.lock().await;
    assert!(
        reqs.iter().any(|r| {
            r.headers
                .get("cloudfront-viewer-address")
                .is_some_and(|v| v.starts_with("145.112.0."))
        }),
        "must try NL viewer address before DE"
    );
    assert!(
        reqs.iter().any(|r| {
            r.headers
                .get("cloudfront-viewer-address")
                .is_some_and(|v| v.starts_with("53.128.0."))
        }),
        "must escalate to DE viewer address"
    );
    srv.abort();
}

#[tokio::test]
async fn upgrade_notice_rotates_device_id_and_retries() {
    let seen_device_ids: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_clone = Arc::clone(&seen_device_ids);
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_clone = Arc::clone(&attempts);

    let handler: HandlerFn = Arc::new(move |req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_dev_rot"}}).to_string(),
            );
        }
        let info: serde_json::Value =
            serde_json::from_str(&req.headers["x-client-info"]).expect("valid client info");
        let dev_id = info["device_id"].as_str().unwrap_or("").to_string();
        seen_clone.lock().unwrap().push(dev_id);
        let n = attempts_clone.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return (
                200,
                vec![],
                json!({
                    "data": {
                        "streams": [{
                            "url": "https://macdn.aoneroom.com/other/2026/10/10/upgrade.mp4",
                            "resolutions": "720"
                        }]
                    }
                })
                .to_string(),
            );
        }
        (
            200,
            vec![],
            json!({
                "data": {
                    "streams": [{
                        "url": "https://cdn.example.com/real_1080p.mp4",
                        "resolutions": "1080"
                    }]
                }
            })
            .to_string(),
        )
    });

    let (base, _rec, srv) = spawn_mock_server(handler, Duration::ZERO).await;
    let client = MovieBoxClient::with_hosts_and_options(
        vec![base],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    let val = client
        .get_play_info("77", 0, 0)
        .await
        .expect("should recover after device_id rotation");
    assert_eq!(
        val["streams"][0]["url"],
        "https://cdn.example.com/real_1080p.mp4"
    );
    let ids = seen_device_ids.lock().unwrap();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1], "device_id must change after upgrade notice");
    srv.abort();
}

#[tokio::test]
async fn throttled_play_info_retries_with_bd_address() {
    let handler: HandlerFn = Arc::new(|req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_bd"}}).to_string(),
            );
        }
        let fwd = req
            .headers
            .get("x-forwarded-for")
            .map(String::as_str)
            .unwrap_or("");
        if fwd.starts_with("114.130.128.") {
            return (
                200,
                vec![],
                json!({
                    "data": {
                        "cdnThrottleLevel": 0,
                        "streams": [{
                            "url": "https://cdn.example.com/unthrottled.mp4",
                            "resolutions": "1080"
                        }]
                    }
                })
                .to_string(),
            );
        }
        (
            200,
            vec![],
            json!({
                "data": {
                    "cdnThrottleLevel": 2,
                    "streams": [{
                        "url": "https://cdn.example.com/throttled.mp4",
                        "resolutions": "720"
                    }]
                }
            })
            .to_string(),
        )
    });

    let (base, _rec, srv) = spawn_mock_server(handler, Duration::ZERO).await;
    let client = MovieBoxClient::with_hosts_and_options(
        vec![base],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    let val = client
        .get_play_info("88", 0, 0)
        .await
        .expect("should recover unthrottled play-info via BD IP");
    assert_eq!(val["cdnThrottleLevel"], 0);
    assert_eq!(
        val["streams"][0]["url"],
        "https://cdn.example.com/unthrottled.mp4"
    );
    srv.abort();
}

#[tokio::test]
async fn edge_cache_play_info_races_hosts_for_unpaced_sacdn() {
    let edge_cookie = "Edge-Cache-Cookie=urlprefix=aHR0cHM6Ly9zYmNkbjMuaGFrdW5heW1hdGF0YS5jb20vZGFzaC9pdGVtMQ:sign=abc:t=1999999999";
    let cf_policy = json!({
        "Statement": [{
            "Resource": "https://sacdn.hakunaymatata.com/dash/item1/*"
        }]
    });
    let cf_b64 = base64::engine::general_purpose::STANDARD.encode(cf_policy.to_string().as_bytes());
    let cf_cookie = format!("CloudFront-Policy={cf_b64};CloudFront-Signature=sig;");

    let edge_handler: HandlerFn = Arc::new(move |req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_race"}}).to_string(),
            );
        }
        (
            200,
            vec![],
            json!({
                "data": {
                    "streams": [{
                        "format": "DASH",
                        "url": "https://sbcdn3.hakunaymatata.com/dash/item1/index.mpd",
                        "signCookie": edge_cookie,
                        "resolutions": "1080"
                    }]
                }
            })
            .to_string(),
        )
    });
    let unpaced_handler: HandlerFn = Arc::new(move |req| {
        if req.path.contains("visitor-login") {
            return (
                200,
                vec![],
                json!({"data": {"token": "tok_race"}}).to_string(),
            );
        }
        (
            200,
            vec![],
            json!({
                "data": {
                    "streams": [{
                        "format": "DASH",
                        "url": "https://sacdn.hakunaymatata.com/dash/item1/index.mpd",
                        "signCookie": cf_cookie.as_str(),
                        "resolutions": "1080"
                    }]
                }
            })
            .to_string(),
        )
    });

    let (base1, _rec1, srv1) = spawn_mock_server(edge_handler, Duration::ZERO).await;
    let (base2, _rec2, srv2) = spawn_mock_server(unpaced_handler, Duration::ZERO).await;
    let client = MovieBoxClient::with_hosts_and_options(
        vec![base1, base2],
        false,
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    let val = client
        .get_play_info("101", 1, 2)
        .await
        .expect("race should prefer unpaced sacdn host");
    assert!(
        val["streams"][0]["signCookie"]
            .as_str()
            .unwrap_or("")
            .contains("CloudFront-Policy="),
        "expected unpaced CloudFront stream from host 2"
    );
    srv1.abort();
    srv2.abort();
}
