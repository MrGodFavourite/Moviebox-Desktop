//! In-app Live TV player.
//!
//! With the `embedded-player` Cargo feature this wraps libmpv and renders video straight into
//! eframe's OpenGL context. Without the feature a no-op stub with the same API is compiled, so
//! the rest of the app needs no `cfg` noise and simply never starts an embedded session
//! (`EmbeddedPlayer::create` returns `Err`, and Live TV keeps using the external player).

/// Something that happened in the player since the last `poll`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(feature = "embedded-player"), allow(dead_code))]
pub enum PlayerEvent {
    /// First frames are playing.
    Playing,
    /// The stream died (`Some(reason)`), or ended although live TV should never end (`None`).
    Dropped(Option<String>),
}

/// How long playback may sit in "buffering" before we call the stream dead and re-resolve.
#[allow(dead_code)]
pub const STALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(25);

#[cfg(feature = "embedded-player")]
pub use real::EmbeddedPlayer;
#[cfg(not(feature = "embedded-player"))]
pub use stub::EmbeddedPlayer;

#[cfg(not(feature = "embedded-player"))]
mod stub {
    use super::PlayerEvent;

    pub struct EmbeddedPlayer;

    #[allow(dead_code)]
    impl EmbeddedPlayer {
        pub fn create(
            _get_proc_address: Option<&dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void>,
            _ctx: &egui::Context,
        ) -> Result<Self, String> {
            Err("built without the `embedded-player` feature".to_string())
        }
        pub fn load(&mut self, _url: &str) {}
        pub fn stop(&mut self) {}
        pub fn poll(&mut self) -> Vec<PlayerEvent> {
            Vec::new()
        }
        pub fn toggle_pause(&mut self) {}
        pub fn toggle_mute(&mut self) {}
        pub fn set_volume(&mut self, _v: i64) {}
        pub fn volume(&self) -> i64 {
            100
        }
        pub fn is_paused(&self) -> bool {
            false
        }
        pub fn is_muted(&self) -> bool {
            false
        }
        pub fn is_buffering(&self) -> bool {
            false
        }
        pub fn video_height(&self) -> i64 {
            0
        }
        pub fn paint(&self, _ui: &egui::Ui) {}
    }
}

#[cfg(feature = "embedded-player")]
mod real {
    use std::ffi::{CStr, c_void};
    use std::mem::ManuallyDrop;
    use std::sync::Arc;
    use std::time::Instant;

    use eframe::egui_glow;
    use libmpv2::events::Event;
    use libmpv2::render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType};
    use libmpv2::{Format, Mpv};

    use super::{PlayerEvent, STALL_LIMIT};

    /// `mpv_end_file_reason` values we care about (see libmpv `client.h`).
    const END_EOF: u32 = 0;

    const OBS_PAUSE: u64 = 1;
    const OBS_MUTE: u64 = 2;
    const OBS_VOLUME: u64 = 3;
    const OBS_CACHE_WAIT: u64 = 4;
    const OBS_HEIGHT: u64 = 5;

    /// Wrapper so the GL proc-address lookup (valid only while creating the render context)
    /// can travel through libmpv's `'static` generic context parameter.
    struct GlLoader(&'static dyn Fn(&CStr) -> *const c_void);

    fn gl_get_proc_address(loader: &GlLoader, name: &str) -> *mut c_void {
        match std::ffi::CString::new(name) {
            Ok(c) => (loader.0)(&c) as *mut c_void,
            Err(_) => std::ptr::null_mut(),
        }
    }

    /// Both handles are intentionally leaked on shutdown: freeing the render context needs the GL
    /// context current and `mpv_destroy` blocks while a render context still exists, and the
    /// process is exiting anyway.
    struct Inner {
        render: ManuallyDrop<RenderContext<'static>>,
        mpv: ManuallyDrop<Mpv>,
    }

    // SAFETY: Every method that touches `Inner` runs on the UI thread (egui's `update` and paint
    // callbacks both run there). The `Send + Sync` bounds only exist so the value can be captured
    // by egui's paint-callback closure.
    unsafe impl Send for Inner {}
    unsafe impl Sync for Inner {}

    pub struct EmbeddedPlayer {
        inner: Arc<Inner>,
        paused: bool,
        muted: bool,
        volume: i64,
        buffering_since: Option<Instant>,
        video_height: i64,
        playing_reported: bool,
        loaded: bool,
    }

    impl EmbeddedPlayer {
        /// Must be called on the UI thread while eframe's GL context is current
        /// (i.e. from the `CreationContext` closure).
        pub fn create(
            get_proc_address: Option<&dyn Fn(&CStr) -> *const c_void>,
            ctx: &egui::Context,
        ) -> Result<Self, String> {
            let get_proc = get_proc_address
                .ok_or_else(|| "no OpenGL (glow) context available".to_string())?;

            let mpv = Mpv::with_initializer(|init| {
                let log_path = std::env::temp_dir().join("moviebox-mpv.log");
                init.set_property("log-file", log_path.to_string_lossy().as_ref())?;
                init.set_property("vo", "libmpv")?;
                init.set_property("idle", "yes")?;
                init.set_property("terminal", "no")?;
                init.set_property("osc", "no")?;
                init.set_property("input-default-bindings", "no")?;
                init.set_property("input-vo-keyboard", "no")?;
                init.set_property("ytdl", "no")?;
                init.set_property("hwdec", "auto-safe")?;
                init.set_property("framedrop", "vo")?;
                init.set_property("alang", "hi,hin,en,eng")?;
                // Same live tuning the external player gets (engine/player.rs).
                init.set_property("demuxer-lavf-probesize", 2_097_152i64)?;
                init.set_property("demuxer-lavf-analyzeduration", 5.0f64)?;
                init.set_property(
                    "demuxer-lavf-o",
                    "allowed_extensions=ALL,extension_picky=0,fflags=+discardcorrupt",
                )?;
                init.set_property("network-timeout", 25.0f64)?;
                init.set_property("cache", "yes")?;
                init.set_property("cache-secs", 30.0f64)?;
                init.set_property("demuxer-readahead-secs", 20.0f64)?;
                init.set_property("demuxer-max-bytes", "48MiB")?;
                init.set_property("force-seekable", "no")?;
                init.set_property(
                    "stream-lavf-o",
                    "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5",
                )?;
                Ok(())
            })
            .map_err(|e| format!("libmpv init failed: {e}"))?;

            let mut mpv = mpv;
            let wake_ctx = ctx.clone();
            mpv.set_wakeup_callback(move || wake_ctx.request_repaint());
            for (name, fmt, id) in [
                ("pause", Format::Flag, OBS_PAUSE),
                ("mute", Format::Flag, OBS_MUTE),
                ("volume", Format::Int64, OBS_VOLUME),
                ("paused-for-cache", Format::Flag, OBS_CACHE_WAIT),
                ("height", Format::Int64, OBS_HEIGHT),
            ] {
                let _ = mpv.observe_property(name, fmt, id);
            }

            // SAFETY: the loader is only invoked while `create_render_context` runs below, which
            // is within this function call, so the borrowed closure is still alive.
            let loader = GlLoader(unsafe {
                std::mem::transmute::<
                    &dyn Fn(&CStr) -> *const c_void,
                    &'static dyn Fn(&CStr) -> *const c_void,
                >(get_proc)
            });

            let mut render = mpv
                .create_render_context(vec![
                    RenderParam::ApiType(RenderParamApiType::OpenGl),
                    RenderParam::InitParams(OpenGLInitParams {
                        get_proc_address: gl_get_proc_address,
                        ctx: loader,
                    }),
                ])
                .map_err(|e| format!("libmpv render context failed: {e}"))?;
            let redraw_ctx = ctx.clone();
            render.set_update_callback(move || redraw_ctx.request_repaint());

            // SAFETY: `RenderContext` only stores a raw pointer; its lifetime is a PhantomData
            // marker. `Inner` owns the `Mpv` it came from and neither is ever dropped.
            let render: RenderContext<'static> = unsafe { std::mem::transmute(render) };

            Ok(Self {
                inner: Arc::new(Inner {
                    render: ManuallyDrop::new(render),
                    mpv: ManuallyDrop::new(mpv),
                }),
                paused: false,
                muted: false,
                volume: 100,
                buffering_since: None,
                video_height: 0,
                playing_reported: false,
                loaded: false,
            })
        }

        pub fn load(&mut self, url: &str) {
            self.paused = false;
            self.buffering_since = Some(Instant::now());
            self.video_height = 0;
            self.playing_reported = false;
            self.loaded = true;
            let _ = self.inner.mpv.set_property("pause", false);
            if let Err(e) = self.inner.mpv.command("loadfile", &[url, "replace"]) {
                log::warn!("embedded player loadfile failed: {e}");
            }
        }

        pub fn stop(&mut self) {
            self.loaded = false;
            self.buffering_since = None;
            let _ = self.inner.mpv.command("stop", &[]);
        }

        /// Drains libmpv events and tracks the state shown in the UI. Call once per frame.
        pub fn poll(&mut self) -> Vec<PlayerEvent> {
            let mut out = Vec::new();
            loop {
                match self.inner.mpv.wait_event(0.0) {
                    None => break,
                    Some(Err(e)) => {
                        // An end-file event that carried an error.
                        if self.loaded {
                            self.loaded = false;
                            out.push(PlayerEvent::Dropped(Some(e.to_string())));
                        }
                    }
                    Some(Ok(Event::EndFile(reason))) => {
                        // Only a natural end counts; STOP/QUIT/REDIRECT come from our own commands.
                        if self.loaded && reason as u32 == END_EOF {
                            self.loaded = false;
                            out.push(PlayerEvent::Dropped(None));
                        }
                    }
                    Some(Ok(Event::PlaybackRestart)) => {
                        if self.loaded && !self.playing_reported {
                            self.playing_reported = true;
                            self.buffering_since = None;
                            out.push(PlayerEvent::Playing);
                        }
                    }
                    Some(Ok(Event::PropertyChange {
                        change, reply_userdata, ..
                    })) => {
                        use libmpv2::events::PropertyData as P;
                        match (reply_userdata, change) {
                            (OBS_PAUSE, P::Flag(v)) => self.paused = v,
                            (OBS_MUTE, P::Flag(v)) => self.muted = v,
                            (OBS_VOLUME, P::Int64(v)) => self.volume = v,
                            (OBS_HEIGHT, P::Int64(v)) => self.video_height = v,
                            (OBS_CACHE_WAIT, P::Flag(waiting)) => {
                                if waiting {
                                    self.buffering_since.get_or_insert_with(Instant::now);
                                } else {
                                    self.buffering_since = None;
                                }
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(_)) => {}
                }
            }
            // A stream that never recovers from buffering is as dead as one that errored.
            if self.loaded
                && self
                    .buffering_since
                    .is_some_and(|t| t.elapsed() >= STALL_LIMIT)
            {
                self.loaded = false;
                self.buffering_since = None;
                let _ = self.inner.mpv.command("stop", &[]);
                out.push(PlayerEvent::Dropped(Some("stream stalled".to_string())));
            }
            out
        }

        pub fn toggle_pause(&mut self) {
            let _ = self.inner.mpv.set_property("pause", !self.paused);
        }

        pub fn toggle_mute(&mut self) {
            let _ = self.inner.mpv.set_property("mute", !self.muted);
        }

        pub fn set_volume(&mut self, v: i64) {
            let _ = self.inner.mpv.set_property("volume", v.clamp(0, 130));
        }

        pub fn volume(&self) -> i64 {
            self.volume
        }
        pub fn is_paused(&self) -> bool {
            self.paused
        }
        pub fn is_muted(&self) -> bool {
            self.muted
        }
        pub fn is_buffering(&self) -> bool {
            self.loaded && self.buffering_since.is_some()
        }
        pub fn video_height(&self) -> i64 {
            self.video_height
        }

        /// Queues a paint callback that draws the current video frame over the whole window.
        /// Add egui overlays *after* calling this so they end up on top.
        pub fn paint(&self, ui: &egui::Ui) {
            let inner = Arc::clone(&self.inner);
            let rect = ui.max_rect();
            let callback = egui_glow::CallbackFn::new(move |info, painter| {
                let [w, h] = info.screen_size_px;
                let fbo = painter
                    .intermediate_fbo()
                    .map(|f| f.0.get() as i32)
                    .unwrap_or(0);
                if let Err(e) = inner.render.render::<GlLoader>(fbo, w as i32, h as i32, true) {
                    log::debug!("mpv render error: {e}");
                }
            });
            ui.painter().add(egui::PaintCallback {
                rect,
                callback: Arc::new(callback),
            });
        }
    }
}
