//! Background image fetcher and decoder with bounded memory (LRU) and disk caches,
//! strict TLS verification, and exponential retry backoff.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::imageops::FilterType;
use lru::LruCache;
use sha2::{Digest, Sha256};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::Semaphore;

const MAX_MEMORY_TEXTURES: usize = 160;
const MAX_DISK_CACHE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
const MAX_CONCURRENT_FETCHES: usize = 6;
const MAX_RETRIES: u8 = 3;
const MAX_DECODE_WIDTH: u32 = 420;
const MAX_DECODE_HEIGHT: u32 = 600;

struct DecodedImage {
    url: String,
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

enum LoadResult {
    Ready(DecodedImage),
    Failed { url: String },
}

struct FailureState {
    attempts: u8,
    retry_after: Instant,
}

pub struct ImageCache {
    runtime: Arc<Runtime>,
    client: reqwest::Client,
    disk_dir: PathBuf,
    semaphore: Arc<Semaphore>,
    tx: UnboundedSender<LoadResult>,
    rx: UnboundedReceiver<LoadResult>,
    textures: LruCache<String, TextureHandle>,
    in_flight: HashSet<String>,
    failures: HashMap<String, FailureState>,
}

impl ImageCache {
    pub fn new(runtime: Arc<Runtime>) -> Self {
        let disk_dir = moviebox_tui::config::cache_dir().join("desktop_images");
        let _ = std::fs::create_dir_all(&disk_dir);

        // Prune oversized disk cache off the UI thread at startup.
        let prune_dir = disk_dir.clone();
        runtime.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || prune_disk_cache(&prune_dir)).await;
        });

        let client = reqwest::Client::builder()
            .dns_resolver(Arc::new(moviebox_tui::net::FallbackResolver::new()))
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(8))
            .user_agent("Mozilla/5.0 (X11; Linux x86_64) MovieBoxDesktop/2.0")
            .build()
            .unwrap_or_else(|_| moviebox_tui::net::shared_http_client());

        let (tx, rx) = unbounded_channel();
        let cap = NonZeroUsize::new(MAX_MEMORY_TEXTURES).unwrap_or(NonZeroUsize::MIN);

        Self {
            runtime,
            client,
            disk_dir,
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_FETCHES)),
            tx,
            rx,
            textures: LruCache::new(cap),
            in_flight: HashSet::new(),
            failures: HashMap::new(),
        }
    }

    /// Uploads any newly decoded images into egui GPU textures.
    pub fn poll(&mut self, ctx: &Context) -> bool {
        let mut updated = false;
        while let Ok(res) = self.rx.try_recv() {
            match res {
                LoadResult::Ready(img) => {
                    self.in_flight.remove(&img.url);
                    self.failures.remove(&img.url);
                    let color =
                        ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                    let handle =
                        ctx.load_texture(format!("img:{}", img.url), color, TextureOptions::LINEAR);
                    self.textures.put(img.url, handle);
                    updated = true;
                }
                LoadResult::Failed { url } => {
                    self.in_flight.remove(&url);
                    let entry = self.failures.entry(url).or_insert(FailureState {
                        attempts: 0,
                        retry_after: Instant::now(),
                    });
                    entry.attempts = entry.attempts.saturating_add(1);
                    let backoff_secs = 2u64.saturating_pow(u32::from(entry.attempts.min(5)));
                    entry.retry_after = Instant::now() + Duration::from_secs(backoff_secs);
                    if entry.attempts < MAX_RETRIES {
                        ctx.request_repaint_after(Duration::from_secs(backoff_secs));
                    }
                }
            }
        }
        updated
    }

    /// Returns a cached texture handle or schedules a background fetch/decode.
    pub fn get_or_request(&mut self, ctx: &Context, url: &str) -> Option<TextureHandle> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(tex) = self.textures.get(trimmed) {
            return Some(tex.clone());
        }
        if self.in_flight.contains(trimmed) {
            return None;
        }
        if let Some(fail) = self.failures.get(trimmed) {
            if fail.attempts >= MAX_RETRIES || Instant::now() < fail.retry_after {
                return None;
            }
        }

        self.in_flight.insert(trimmed.to_string());
        let url_owned = trimmed.to_string();
        let disk_path = cache_file_path(&self.disk_dir, trimmed);
        let client = self.client.clone();
        let sem = Arc::clone(&self.semaphore);
        let tx = self.tx.clone();
        let repaint_ctx = ctx.clone();

        self.runtime.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                let _ = tx.send(LoadResult::Failed { url: url_owned });
                return;
            };

            let bytes = match read_or_fetch_image(&client, &url_owned, &disk_path).await {
                Some(b) => b,
                None => {
                    let _ = tx.send(LoadResult::Failed { url: url_owned });
                    return;
                }
            };

            let decoded = tokio::task::spawn_blocking(move || decode_and_resize(&bytes)).await;
            match decoded {
                Ok(Some((width, height, rgba))) => {
                    let _ = tx.send(LoadResult::Ready(DecodedImage {
                        url: url_owned,
                        width,
                        height,
                        rgba,
                    }));
                    repaint_ctx.request_repaint();
                }
                _ => {
                    let _ = tokio::fs::remove_file(&disk_path).await;
                    let _ = tx.send(LoadResult::Failed { url: url_owned });
                }
            }
        });

        None
    }
}

fn cache_file_path(dir: &Path, url: &str) -> PathBuf {
    let digest = Sha256::digest(url.as_bytes());
    let mut name = String::with_capacity(68);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut name, "{b:02x}");
    }
    name.push_str(".img");
    dir.join(name)
}

async fn read_or_fetch_image(
    client: &reqwest::Client,
    url: &str,
    disk_path: &Path,
) -> Option<Vec<u8>> {
    // Local file path support (e.g. pre-cached files).
    if !url.starts_with("http://") && !url.starts_with("https://") {
        let local = Path::new(url);
        if local.is_file() {
            return tokio::fs::read(local).await.ok();
        }
        return None;
    }

    if let Ok(bytes) = tokio::fs::read(disk_path).await {
        if !bytes.is_empty() && bytes.len() <= MAX_IMAGE_BYTES {
            return Some(bytes);
        }
    }

    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_IMAGE_BYTES {
            return None;
        }
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let vec = bytes.to_vec();

    // Persist to disk cache atomically on best-effort basis.
    let path_clone = disk_path.to_path_buf();
    let vec_clone = vec.clone();
    let _ = tokio::task::spawn_blocking(move || {
        if let Some(parent) = path_clone.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = moviebox_tui::cache::atomic_write_file(&path_clone, &vec_clone);
    })
    .await;

    Some(vec)
}

fn decode_and_resize(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let resized = if img.width() > MAX_DECODE_WIDTH || img.height() > MAX_DECODE_HEIGHT {
        img.resize(MAX_DECODE_WIDTH, MAX_DECODE_HEIGHT, FilterType::Triangle)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((w as usize, h as usize, rgba.into_raw()))
}

fn prune_disk_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let size = meta.len();
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total = total.saturating_add(size);
        files.push((path, size, modified));
    }

    if total <= MAX_DISK_CACHE_BYTES {
        return;
    }

    // Evict oldest files first until below 80% of cap.
    files.sort_by_key(|(_, _, mtime)| *mtime);
    let target = (MAX_DISK_CACHE_BYTES * 4) / 5;
    for (path, size, _) in files {
        if total <= target {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}
