//! Design palette, tonal surface tokens, corner radii, and font configuration
//! (Roboto with system sans fallback and monospace tabular numerals).

use std::path::Path;
use std::sync::Arc;

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Visuals,
};

// --- Layered Slate Surface Tokens ---
pub const SURFACE: Color32 = Color32::from_rgb(0x08, 0x09, 0x0D);
pub const SURFACE_CONTAINER_LOWEST: Color32 = Color32::from_rgb(0x04, 0x05, 0x07);
pub const SURFACE_CONTAINER_LOW: Color32 = Color32::from_rgb(0x0E, 0x10, 0x16);
pub const SURFACE_CONTAINER: Color32 = Color32::from_rgb(0x15, 0x18, 0x20);
pub const SURFACE_CONTAINER_HIGH: Color32 = Color32::from_rgb(0x1F, 0x23, 0x2E);
pub const SURFACE_CONTAINER_HIGHEST: Color32 = Color32::from_rgb(0x2C, 0x32, 0x40);

// --- Text & Outline Roles ---
pub const ON_SURFACE: Color32 = Color32::from_rgb(0xF2, 0xF1, 0xEE);
pub const ON_SURFACE_VARIANT: Color32 = Color32::from_rgb(0xB9, 0xBD, 0xC9);
pub const OUTLINE: Color32 = Color32::from_rgb(0x7F, 0x86, 0x99);
pub const OUTLINE_VARIANT: Color32 = Color32::from_rgb(0x22, 0x27, 0x32);

// --- Restrained Accents ---
/// Primary (focus, active nav, primary CTA).
pub const PRIMARY: Color32 = Color32::from_rgb(0xF0, 0xB6, 0x5A);
pub const PRIMARY_BRIGHT: Color32 = Color32::from_rgb(0xFF, 0xD0, 0x8A);
pub const ON_PRIMARY: Color32 = Color32::from_rgb(0x17, 0x11, 0x0A);

/// Secondary (Live TV badge & active channel border only).
pub const SECONDARY: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x5E);
pub const ON_SECONDARY_CONTAINER: Color32 = Color32::from_rgb(0xFF, 0xF1, 0xEF);

/// Tertiary (ratings & 4K/HDR badges).
pub const TERTIARY: Color32 = Color32::from_rgb(0xFF, 0xD0, 0x8A);
pub const TERTIARY_AMBER: Color32 = Color32::from_rgb(0xE8, 0xA2, 0x3D);

// --- Backwards-Compatible Palette Aliases ---
pub const BG_BLACK: Color32 = SURFACE;
pub const PANEL: Color32 = SURFACE_CONTAINER;
pub const PANEL_DARK: Color32 = SURFACE_CONTAINER_LOW;
pub const PILL_BG: Color32 = SURFACE_CONTAINER;
pub const HINT_BG: Color32 = SURFACE_CONTAINER_LOW;
pub const CHIP: Color32 = SURFACE_CONTAINER;
pub const TAB_ACTIVE: Color32 = SURFACE_CONTAINER_HIGH;
pub const LINE: Color32 = OUTLINE_VARIANT;
pub const LINE_HOVER: Color32 = OUTLINE;
pub const TEXT_WHITE: Color32 = ON_SURFACE;
pub const TEXT_MUTED: Color32 = ON_SURFACE_VARIANT;
pub const TEXT_DIM: Color32 = OUTLINE;
pub const FOCUS_CYAN: Color32 = PRIMARY_BRIGHT;
pub const MENU_RED: Color32 = SECONDARY;
pub const LIVE_RED: Color32 = SECONDARY;
pub const ROW_STRIPE: Color32 = Color32::from_rgb(0x14, 0x18, 0x22);
pub const BADGE_BG: Color32 = Color32::from_rgba_premultiplied(0x0C, 0x0E, 0x14, 0xE6);
pub const PROGRESS_TRACK: Color32 = SURFACE_CONTAINER_HIGHEST;
pub const PROGRESS_FILL: Color32 = PRIMARY_BRIGHT;

// --- Corner Radii Tokens (logical desktop px) ---
pub const RADIUS_BADGE: f32 = 6.0;
pub const RADIUS_CONTROL: f32 = 10.0;
pub const RADIUS_CARD: f32 = 14.0;
pub const RADIUS_PILL: f32 = 255.0;

pub fn corner_radius(px: f32) -> CornerRadius {
    CornerRadius::same(px.round().clamp(0.0, 255.0) as u8)
}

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

pub fn font_mono(size: f32) -> FontId {
    FontId::new(size.max(8.0), FontFamily::Monospace)
}

pub fn install_theme(ctx: &Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SURFACE_CONTAINER;
    visuals.extreme_bg_color = SURFACE_CONTAINER_LOWEST;
    visuals.override_text_color = Some(ON_SURFACE);

    // Crisp 1px ghost borders and restrained slate hover states.
    visuals.widgets.noninteractive.bg_fill = SURFACE_CONTAINER_LOW;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, OUTLINE_VARIANT);
    visuals.widgets.inactive.bg_fill = SURFACE_CONTAINER;
    visuals.widgets.inactive.weak_bg_fill = SURFACE_CONTAINER;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, OUTLINE_VARIANT);
    visuals.widgets.hovered.bg_fill = SURFACE_CONTAINER_HIGH;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_CONTAINER_HIGH;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, OUTLINE);
    visuals.widgets.active.bg_fill = SURFACE_CONTAINER_HIGHEST;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, PRIMARY);
    // Unmultiplied: the premultiplied form made selected text glow.
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0xF0, 0xB6, 0x5A, 0x48);
    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.corner_radius = corner_radius(RADIUS_CONTROL);
    }
    visuals.selection.stroke = Stroke::new(1.0_f32, PRIMARY);
    // Soft depth for menus, popups and windows.
    let shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    visuals.window_shadow = shadow;
    visuals.popup_shadow = shadow;
    visuals.window_stroke = Stroke::new(1.0_f32, OUTLINE_VARIANT);
    visuals.window_corner_radius = corner_radius(RADIUS_CARD);
    visuals.menu_corner_radius = corner_radius(RADIUS_CARD);
    visuals.slider_trailing_fill = true;
    ctx.set_visuals(visuals);

    // Thin, dark, non-overlapping desktop scrollbars globally.
    ctx.style_mut(|style| {
        let mut scroll = egui::style::ScrollStyle::solid();
        scroll.bar_width = 6.0;
        scroll.bar_inner_margin = 4.0;
        scroll.bar_outer_margin = 2.0;
        scroll.handle_min_length = 28.0;
        scroll.foreground_color = false;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.18;
        scroll.interact_background_opacity = 0.30;
        scroll.dormant_handle_opacity = 0.40;
        scroll.active_handle_opacity = 0.72;
        scroll.interact_handle_opacity = 0.92;
        style.spacing.scroll = scroll;
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        for (role, font) in [
            (egui::TextStyle::Heading, font_bold(22.0)),
            (egui::TextStyle::Body, font_regular(14.0)),
            (egui::TextStyle::Button, font_medium(13.5)),
            (egui::TextStyle::Small, font_regular(11.5)),
        ] {
            style.text_styles.insert(role, font);
        }
        style.animation_time = 0.14;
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
