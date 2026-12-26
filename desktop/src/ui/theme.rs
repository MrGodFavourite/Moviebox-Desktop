//! Design palette and font configuration (Roboto with Segoe UI / system sans fallback).

use std::path::Path;
use std::sync::Arc;

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Visuals};

// Exact palette from MovieBox-Tv & design specification.
pub const BG_BLACK: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
pub const PANEL: Color32 = Color32::from_rgb(0x14, 0x14, 0x18);
pub const PANEL_DARK: Color32 = Color32::from_rgb(0x12, 0x12, 0x16);
pub const PILL_BG: Color32 = Color32::from_rgb(0x17, 0x17, 0x1B);
pub const HINT_BG: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1F);
pub const CHIP: Color32 = Color32::from_rgb(0x1C, 0x1C, 0x21);
pub const TAB_ACTIVE: Color32 = Color32::from_rgb(0x2C, 0x2C, 0x33);
pub const LINE: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x31);
pub const TEXT_WHITE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x9A, 0x9A, 0xA3);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x6E, 0x6E, 0x78);
pub const FOCUS_CYAN: Color32 = Color32::from_rgb(0x22, 0xD3, 0xEE);
pub const MENU_RED: Color32 = Color32::from_rgb(0xCC, 0x00, 0x1F);
pub const LIVE_RED: Color32 = Color32::from_rgb(0xE5, 0x09, 0x14);
pub const BADGE_BG: Color32 = Color32::from_rgba_premultiplied(0x17, 0x17, 0x1B, 0xD8);
pub const PROGRESS_TRACK: Color32 = Color32::from_rgba_premultiplied(0x66, 0x66, 0x66, 0x66);
pub const PROGRESS_FILL: Color32 = Color32::from_rgb(0xE5, 0xE5, 0xE5);

pub const FONT_BOLD: &str = "roboto_bold";
pub const FONT_MEDIUM: &str = "roboto_medium";

pub fn font_regular(size: f32) -> FontId {
    FontId::new(size.max(8.0), FontFamily::Proportional)
}

pub fn font_medium(size: f32) -> FontId {
    FontId::new(size.max(8.0), FontFamily::Name(Arc::from(FONT_MEDIUM)))
}

pub fn font_bold(size: f32) -> FontId {
    FontId::new(size.max(8.0), FontFamily::Name(Arc::from(FONT_BOLD)))
}

pub fn install_theme(ctx: &Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG_BLACK;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = BG_BLACK;
    visuals.override_text_color = Some(TEXT_WHITE);
    // Clear hover and keyboard-focus feedback for mouse and keyboard users.
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(2.0_f32, LIVE_RED);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(2.0_f32, TEXT_WHITE);
    visuals.widgets.hovered.weak_bg_fill = TAB_ACTIVE;
    ctx.set_visuals(visuals);

    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "roboto_regular".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Roboto-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "roboto_medium".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Roboto-Medium.ttf"
        ))),
    );
    fonts.font_data.insert(
        "roboto_bold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Roboto-Bold.ttf"
        ))),
    );

    // Optional system fallback fonts for non-Latin scripts (Devanagari, CJK, Arabic, etc.)
    // and Segoe UI fallback.
    let mut fallback_keys = Vec::new();
    for (idx, path) in system_fallback_font_paths().into_iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let key = format!("sys_fallback_{idx}");
            fonts
                .font_data
                .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
            fallback_keys.push(key);
        }
    }

    let mut regular_chain = vec!["roboto_regular".to_owned()];
    regular_chain.extend(fallback_keys.iter().cloned());
    if let Some(existing) = fonts.families.get(&FontFamily::Proportional) {
        regular_chain.extend(existing.iter().cloned());
    }
    fonts
        .families
        .insert(FontFamily::Proportional, regular_chain.clone());

    let mut medium_chain = vec!["roboto_medium".to_owned()];
    medium_chain.extend(regular_chain.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name(Arc::from(FONT_MEDIUM)), medium_chain);

    let mut bold_chain = vec!["roboto_bold".to_owned()];
    bold_chain.extend(regular_chain);
    fonts
        .families
        .insert(FontFamily::Name(Arc::from(FONT_BOLD)), bold_chain);

    ctx.set_fonts(fonts);
}

fn system_fallback_font_paths() -> Vec<&'static Path> {
    #[cfg(target_os = "windows")]
    let candidates: &[&str] = &[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\Nirmala.ttf",
        r"C:\Windows\Fonts\malgun.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
    ];

    #[cfg(not(target_os = "windows"))]
    let candidates: &[&str] = &[
        // Debian / Ubuntu / Linux Mint
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        // Fedora / RHEL
        "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/google-noto/NotoSansDevanagari-Regular.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        // Arch / Manjaro
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansDevanagari-Regular.ttf",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];

    candidates
        .iter()
        .map(Path::new)
        .filter(|p| p.is_file())
        .collect()
}
