//! Design palette and font configuration (Roboto with Segoe UI / system sans fallback).

use std::path::Path;
use std::sync::Arc;

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Visuals};

// Modern dark desktop palette (restrained slate surfaces, crisp contrast, subtle borders).
pub const BG_BLACK: Color32 = Color32::from_rgb(0x0B, 0x0C, 0x10);
pub const PANEL: Color32 = Color32::from_rgb(0x13, 0x15, 0x1B);
pub const PANEL_DARK: Color32 = Color32::from_rgb(0x0F, 0x11, 0x16);
pub const PILL_BG: Color32 = Color32::from_rgb(0x16, 0x18, 0x20);
pub const HINT_BG: Color32 = Color32::from_rgb(0x18, 0x1A, 0x22);
pub const CHIP: Color32 = Color32::from_rgb(0x1B, 0x1E, 0x27);
pub const TAB_ACTIVE: Color32 = Color32::from_rgb(0x25, 0x29, 0x36);
pub const LINE: Color32 = Color32::from_rgb(0x27, 0x2B, 0x37);
pub const LINE_HOVER: Color32 = Color32::from_rgb(0x46, 0x4C, 0x60);
pub const TEXT_WHITE: Color32 = Color32::from_rgb(0xF2, 0xF4, 0xF8);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x96, 0x9B, 0xAA);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x69, 0x6E, 0x7E);
pub const FOCUS_CYAN: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
pub const MENU_RED: Color32 = Color32::from_rgb(0xCC, 0x00, 0x1F);
pub const LIVE_RED: Color32 = Color32::from_rgb(0xE5, 0x09, 0x14);
pub const BADGE_BG: Color32 = Color32::from_rgba_premultiplied(0x11, 0x13, 0x18, 0xE0);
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
    visuals.extreme_bg_color = PANEL_DARK;
    visuals.override_text_color = Some(TEXT_WHITE);
    // Subtle desktop widget & scrollbar styling (no harsh white bars or loud red hover outlines).
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, LINE);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(0x34, 0x39, 0x48);
    visuals.widgets.inactive.weak_bg_fill = CHIP;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, LINE);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x4A, 0x51, 0x66);
    visuals.widgets.hovered.weak_bg_fill = TAB_ACTIVE;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, LINE_HOVER);
    visuals.widgets.active.bg_fill = Color32::from_rgb(0x5E, 0x66, 0x7E);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, TEXT_MUTED);
    ctx.set_visuals(visuals);

    // Thin, dark, non-overlapping desktop scrollbars globally.
    ctx.style_mut(|style| {
        let mut scroll = egui::style::ScrollStyle::solid();
        scroll.bar_width = 6.0;
        scroll.bar_inner_margin = 6.0;
        scroll.bar_outer_margin = 2.0;
        scroll.handle_min_length = 28.0;
        scroll.foreground_color = false;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.20;
        scroll.interact_background_opacity = 0.35;
        scroll.dormant_handle_opacity = 0.45;
        scroll.active_handle_opacity = 0.75;
        scroll.interact_handle_opacity = 0.95;
        style.spacing.scroll = scroll;
    });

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
