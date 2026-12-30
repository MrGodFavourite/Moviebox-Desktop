use ratatui::{
    style::{Modifier, Style},
    text::Span,
};

use crate::providers::models::ProviderKind;
use crate::tui::theme::Theme;

pub fn resolution_label(resolution: i64) -> &'static str {
    match resolution {
        -1 => "Multi",
        2160 | 4320 => "4K",
        1080 => "1080p",
        720 => "720p",
        540 => "540p",
        480 | 576 => "480p",
        360 => "360p",
        _ if resolution > 0 => "HD",
        0 => "?",
        _ => "SD",
    }
}

pub fn resolution_badge_spans<'a>(
    resolution: i64,
    theme: &'a Theme,
    basic_terminal: bool,
    modal_active: bool,
    is_selected: bool,
) -> Vec<Span<'a>> {
    if modal_active {
        if basic_terminal {
            let label = match resolution {
                -1 => "[Multi]",
                2160 | 4320 => "[4K]",
                1080 => "[1080p]",
                720 => "[720p]",
                480 | 540 | 576 => "[480p]",
                360 => "[360p]",
                _ if resolution > 0 => "[HD]",
                0 => "[?]",
                _ => "[SD]",
            };
            return vec![
                Span::styled(format!("{:<7}", label), theme.muted),
                Span::raw(" "),
            ];
        }

        let label = match resolution {
            -1 => " Multi ",
            2160 | 4320 => "  4K   ",
            1080 => " 1080p ",
            720 => " 720p  ",
            480 | 540 | 576 => " 480p  ",
            360 => " 360p  ",
            _ if resolution > 0 => "  HD   ",
            0 => "   ?   ",
            _ => "  SD   ",
        };
        let badge_bg = theme.surface0_color();
        let contrast_fg = theme.muted.fg.unwrap_or(theme.base);
        return vec![
            Span::styled(label, Style::default().bg(badge_bg).fg(contrast_fg)),
            Span::raw(" "),
        ];
    }

    if basic_terminal {
        let (label, style) = match resolution {
            -1 => ("[Multi]", theme.lavender.add_modifier(Modifier::BOLD)),
            2160 | 4320 => ("[4K]", theme.rating.add_modifier(Modifier::BOLD)),
            1080 => ("[1080p]", theme.highlight.add_modifier(Modifier::BOLD)),
            720 => ("[720p]", theme.teal.add_modifier(Modifier::BOLD)),
            480 | 540 | 576 => ("[480p]", theme.text_dim.add_modifier(Modifier::BOLD)),
            360 => ("[360p]", theme.text_dim.add_modifier(Modifier::BOLD)),
            _ if resolution > 0 => ("[HD]", theme.text.add_modifier(Modifier::BOLD)),
            0 => ("[?]", theme.text_dim),
            _ => ("[SD]", theme.text_dim),
        };
        return vec![Span::styled(format!("{:<7}", label), style), Span::raw(" ")];
    }

    let is_light = theme.is_light;
    let selected_fg = theme.crust_color();
    let (badge_bg, contrast_fg, label) = match resolution {
        -1 => {
            let accent_color = theme.lavender.fg.unwrap_or(theme.base);
            if is_selected {
                (accent_color, selected_fg, " Multi ")
            } else if is_light {
                (theme.surface2_color(), accent_color, " Multi ")
            } else {
                (theme.surface1_color(), accent_color, " Multi ")
            }
        }
        2160 | 4320 => {
            let pill_bg = ratatui::style::Color::Rgb(8, 145, 178);
            let pill_fg = ratatui::style::Color::Rgb(255, 255, 255);
            if is_selected {
                (ratatui::style::Color::Rgb(6, 182, 212), selected_fg, "  4K   ")
            } else if is_light {
                (theme.surface2_color(), pill_bg, "  4K   ")
            } else {
                (pill_bg, pill_fg, "  4K   ")
            }
        }
        1080 => {
            let pill_bg = ratatui::style::Color::Rgb(14, 116, 144);
            let pill_fg = ratatui::style::Color::Rgb(255, 255, 255);
            if is_selected {
                (ratatui::style::Color::Rgb(56, 189, 248), selected_fg, " 1080p ")
            } else if is_light {
                (theme.surface2_color(), pill_bg, " 1080p ")
            } else {
                (pill_bg, pill_fg, " 1080p ")
            }
        }
        720 => {
            let pill_bg = ratatui::style::Color::Rgb(21, 94, 117);
            let pill_fg = ratatui::style::Color::Rgb(224, 242, 254);
            if is_selected {
                (theme.teal.fg.unwrap_or(theme.base), selected_fg, " 720p  ")
            } else if is_light {
                (theme.surface2_color(), pill_bg, " 720p  ")
            } else {
                (pill_bg, pill_fg, " 720p  ")
            }
        }
        480 | 540 | 576 => (
            theme.surface2_color(),
            theme.text.fg.unwrap_or(theme.base),
            " 480p  ",
        ),
        360 => (
            theme.surface2_color(),
            theme.text.fg.unwrap_or(theme.base),
            " 360p  ",
        ),
        _ if resolution > 0 => (
            theme.surface2_color(),
            theme.text.fg.unwrap_or(theme.base),
            "  HD   ",
        ),
        _ => (
            theme.surface2_color(),
            theme.text_dim.fg.unwrap_or(theme.base),
            "  SD   ",
        ),
    };
    vec![
        Span::styled(
            label,
            Style::default()
                .bg(badge_bg)
                .fg(contrast_fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ]
}

pub fn provider_origin_tag(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::MovieBox => "[MovieBox]",
        ProviderKind::FourKHdHub => "[4KHD]",
        ProviderKind::BdixCircleFtp => "[CircleFTP]",
        ProviderKind::BdixDhakaFlix => "[DhakaFlix]",
        ProviderKind::Addons => "[Addon]",
        ProviderKind::Dramachi => "[Dramachi]",
        ProviderKind::MxPlayer => "[MX]",
        ProviderKind::AniFam => "[AniFam]",
    }
}

pub fn provider_badge_span<'a>(
    provider: ProviderKind,
    theme: &'a Theme,
    basic_terminal: bool,
    modal_active: bool,
) -> Span<'a> {
    let tag = provider_origin_tag(provider);
    if modal_active {
        Span::styled(tag, theme.muted)
    } else if basic_terminal {
        Span::styled(tag, theme.text_dim)
    } else {
        let style = match provider {
            ProviderKind::MovieBox => theme.lavender,
            ProviderKind::FourKHdHub => theme.rating,
            ProviderKind::BdixCircleFtp => theme.teal,
            ProviderKind::BdixDhakaFlix => theme.sapphire,
            ProviderKind::Addons => theme.accent,
            ProviderKind::Dramachi => theme.rosewater,
            ProviderKind::MxPlayer => theme.rosewater,
            ProviderKind::AniFam => theme.teal,
        };
        Span::styled(tag, style)
    }
}

pub fn extract_resolution(title: &str, quality: Option<&str>) -> Option<i64> {
    if let Some(q) = quality {
        let q_lower = q.trim().to_ascii_lowercase();
        if q_lower.contains("2160") || q_lower.contains("4k") || q_lower.contains("uhd") {
            return Some(2160);
        } else if q_lower.contains("1080") || q_lower.contains("fhd") {
            return Some(1080);
        } else if q_lower.contains("720") || q_lower.contains("hd") {
            return Some(720);
        } else if q_lower.contains("540") {
            return Some(540);
        } else if q_lower.contains("480") || q_lower.contains("sd") {
            return Some(480);
        } else if q_lower.contains("576") {
            return Some(576);
        } else if q_lower.contains("360") {
            return Some(360);
        }
    }

    let title_lower = title.to_ascii_lowercase();
    if title_lower.contains("2160p")
        || title_lower.contains("2160")
        || title_lower.contains("4k")
        || title_lower.contains("uhd")
    {
        Some(2160)
    } else if title_lower.contains("1080p")
        || title_lower.contains("1080")
        || title_lower.contains("fhd")
    {
        Some(1080)
    } else if title_lower.contains("720p") || title_lower.contains("720") {
        Some(720)
    } else if title_lower.contains("480p") || title_lower.contains("480") {
        Some(480)
    } else if title_lower.contains("576p") || title_lower.contains("576") {
        Some(576)
    } else if title_lower.contains("360p") || title_lower.contains("360") {
        Some(360)
    } else {
        None
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaTags {
    pub hdr: Option<&'static str>,
    pub audio: Option<&'static str>,
    pub codec: Option<&'static str>,
    pub source: Option<&'static str>,
}

pub fn extract_media_tags(title: &str, codec_name: &str) -> MediaTags {
    let lower_title = title.to_ascii_lowercase();
    let lower_codec = codec_name.to_ascii_lowercase();

    let hdr = if lower_title.contains("hdr10+") || lower_title.contains("hdr10plus") {
        Some("HDR10+")
    } else if lower_title.contains("dovi")
        || lower_title.contains("dolby vision")
        || lower_title.contains("dolbyvision")
        || lower_title.contains(".dv.")
        || lower_title.contains(" dv ")
        || lower_title.contains("-dv")
    {
        Some("DV")
    } else if lower_title.contains("hdr") {
        Some("HDR")
    } else {
        None
    };

    let audio = if lower_title.contains("atmos") {
        Some("ATMOS")
    } else if lower_title.contains("7.1") {
        Some("7.1")
    } else if lower_title.contains("5.1")
        || lower_title.contains("ddp5.1")
        || lower_title.contains("dd5.1")
        || lower_title.contains("ac3")
    {
        Some("5.1")
    } else {
        None
    };

    let codec = if lower_codec.contains("hevc")
        || lower_codec.contains("x265")
        || lower_codec.contains("h265")
        || lower_title.contains("hevc")
        || lower_title.contains("x265")
        || lower_title.contains("h.265")
        || lower_title.contains("h265")
    {
        Some("HEVC")
    } else if lower_codec.contains("av1") || lower_title.contains("av1") {
        Some("AV1")
    } else if lower_codec.contains("h264")
        || lower_codec.contains("x264")
        || lower_codec.contains("avc")
        || lower_title.contains("x264")
        || lower_title.contains("h.264")
        || lower_title.contains("h264")
        || lower_title.contains("avc")
    {
        Some("H.264")
    } else {
        None
    };

    let base_source: Option<&'static str> = if lower_title.contains("remux") {
        Some("REMUX")
    } else if lower_title.contains("bluray")
        || lower_title.contains("blu-ray")
        || lower_title.contains("bdrip")
        || lower_title.contains("brrip")
    {
        Some("BluRay")
    } else if lower_title.contains("web-dl")
        || lower_title.contains("web_dl")
        || lower_title.contains("webdl")
        || lower_title.contains("web dl")
        || lower_title.contains(".web.")
        || lower_title.contains(" web ")
    {
        Some("WEB-DL")
    } else if lower_title.contains("webrip") || lower_title.contains("web-rip") {
        Some("WEBRip")
    } else if lower_title.contains("hdrip") {
        Some("HDRip")
    } else if lower_title.contains("hdtv") {
        Some("HDTV")
    } else if lower_title.contains("dvdrip") {
        Some("DVDRip")
    } else if lower_title.contains("hdcam")
        || lower_title.contains("camrip")
        || lower_title.contains(".cam.")
        || lower_title.contains("telesync")
        || lower_title.contains("hdts")
    {
        Some("CAM")
    } else {
        None
    };
    let source: Option<&'static str> = if lower_title.contains("imax") {
        match base_source {
            Some("WEB-DL") => Some("WEB-DL IMAX"),
            Some("WEBRip") => Some("WEBRip IMAX"),
            Some("BluRay") => Some("BluRay IMAX"),
            Some("REMUX") => Some("REMUX IMAX"),
            _ => Some("IMAX"),
        }
    } else {
        base_source
    };

    MediaTags {
        hdr,
        audio,
        codec,
        source,
    }
}

pub fn render_media_tag_spans<'a>(
    tags: &MediaTags,
    theme: &'a Theme,
    basic_terminal: bool,
    modal_active: bool,
) -> Vec<Span<'a>> {
    let mut tag_items = Vec::new();

    if let Some(hdr) = tags.hdr {
        let style = if modal_active {
            theme.muted
        } else {
            theme.rating.add_modifier(Modifier::BOLD)
        };
        tag_items.push(Span::styled(hdr, style));
    }

    if let Some(audio) = tags.audio {
        let style = if modal_active {
            theme.muted
        } else {
            theme.sapphire.add_modifier(Modifier::BOLD)
        };
        tag_items.push(Span::styled(audio, style));
    }

    if let Some(codec) = tags.codec {
        let style = if modal_active {
            theme.muted
        } else {
            theme.teal.add_modifier(Modifier::BOLD)
        };
        tag_items.push(Span::styled(codec, style));
    }

    if let Some(source) = tags.source {
        let style = if modal_active {
            theme.muted
        } else {
            theme.lavender.add_modifier(Modifier::BOLD)
        };
        tag_items.push(Span::styled(source, style));
    }

    if tag_items.is_empty() {
        return Vec::new();
    }

    let mut spans = Vec::new();
    let sep = if basic_terminal { " - " } else { " · " };
    let sep_style = if modal_active {
        theme.muted
    } else {
        theme.text_dim
    };

    for (i, tag_span) in tag_items.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(sep, sep_style));
        }
        spans.push(tag_span);
    }
    spans.push(Span::raw("  "));

    spans
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NuvioBadgeSet {
    pub cached: bool,
    pub resolution: i64,
    pub hdr: Option<&'static str>,
    pub audio: Option<&'static str>,
    pub channels: Option<&'static str>,
    pub codec: Option<&'static str>,
    pub bit_depth: Option<&'static str>,
    pub source: Option<&'static str>,
    pub warning: Option<&'static str>,
    pub size: Option<String>,
    pub language: Option<String>,
}

pub fn extract_nuvio_badges(release: &crate::providers::models::Release) -> NuvioBadgeSet {
    let source_label = release.source_label();
    let codec_hint = release.codec.as_deref().unwrap_or("");
    let combined = format!("{} {} {}", release.filename, source_label, codec_hint);
    let lower = combined.to_ascii_lowercase();

    let cached = combined.contains('⚡')
        || lower.contains("cached")
        || lower.contains("instant")
        || lower.contains("[rd+]")
        || lower.contains("[tb+]")
        || lower.contains("[ad+]")
        || lower.contains("[pm+]")
        || lower.contains("[ed+]")
        || lower.contains("rd+")
        || lower.contains("tb+")
        || lower.contains("ad+")
        || lower.contains("pm+");

    let base_tags = extract_media_tags(&combined, codec_hint);

    let hdr = if lower.contains("dolby vision")
        || lower.contains("dolbyvision")
        || lower.contains("dovi")
        || lower.contains("dv+hdr")
        || lower.contains("hdr+dv")
        || lower.contains(".dv.")
        || lower.contains(" dv ")
        || lower.contains("-dv")
        || lower.contains("|dv")
    {
        if lower.contains("hdr10+") || lower.contains("hdr10plus") {
            Some("DV·HDR10+")
        } else if lower.contains("hdr") {
            Some("DV·HDR")
        } else {
            Some("DV")
        }
    } else if lower.contains("hdr10+") || lower.contains("hdr10plus") {
        Some("HDR10+")
    } else if lower.contains("hdr10") {
        Some("HDR10")
    } else if lower.contains("hlg") {
        Some("HLG")
    } else {
        base_tags.hdr
    };

    let audio = if lower.contains("atmos") {
        Some("ATMOS")
    } else if lower.contains("truehd") || lower.contains("true-hd") {
        Some("TrueHD")
    } else if lower.contains("dts-hd") || lower.contains("dtshd") || lower.contains("dts:x") || lower.contains("dtsx") {
        Some("DTS-HD")
    } else if lower.contains("dts") {
        Some("DTS")
    } else if lower.contains("ddp") || lower.contains("dd+") || lower.contains("eac3") || lower.contains("e-ac-3") {
        Some("DD+")
    } else if lower.contains("ac3") || lower.contains("dd5.1") {
        Some("DD")
    } else if lower.contains("aac") {
        Some("AAC")
    } else {
        None
    };

    let channels = if lower.contains("7.1") {
        Some("7.1")
    } else if lower.contains("5.1") || lower.contains("ddp5.1") || lower.contains("dd5.1") {
        Some("5.1")
    } else if lower.contains("2.0") {
        Some("2.0")
    } else {
        None
    };

    let bit_depth = if lower.contains("12bit") || lower.contains("12-bit") {
        Some("12bit")
    } else if lower.contains("10bit") || lower.contains("10-bit") {
        Some("10bit")
    } else {
        None
    };

    let warning = if lower.contains("hdcam") || lower.contains("camrip") || lower.contains(".cam.") {
        Some("CAM")
    } else if lower.contains("telesync") || lower.contains("hdts") || lower.contains(".ts.") {
        Some("TS")
    } else {
        None
    };

    let source = if warning.is_some() {
        None
    } else {
        base_tags.source
    };

    let size = release
        .size_bytes
        .filter(|&b| b > 0)
        .map(|b| crate::tui::text::format_file_size(b as f64));

    let language = release
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| crate::providers::fourkhdhub::parser::detect_language(&release.filename));

    NuvioBadgeSet {
        cached,
        resolution: release.resolution_i64(),
        hdr,
        audio,
        channels,
        codec: base_tags.codec,
        bit_depth,
        source,
        warning,
        size,
        language,
    }
}

fn nuvio_pill<'a>(
    label: String,
    accent: ratatui::style::Color,
    filled: bool,
    theme: &'a Theme,
    basic_terminal: bool,
    modal_active: bool,
) -> Vec<Span<'a>> {
    if modal_active {
        let text = if basic_terminal {
            format!("[{label}]")
        } else {
            format!(" {label} ")
        };
        return vec![
            Span::styled(
                text,
                Style::default()
                    .bg(theme.surface0_color())
                    .fg(theme.muted.fg.unwrap_or(theme.base)),
            ),
            Span::raw(" "),
        ];
    }
    if basic_terminal {
        return vec![
            Span::styled(
                format!("[{label}]"),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ];
    }
    let style = if filled {
        Style::default()
            .bg(accent)
            .fg(theme.crust_color())
            .add_modifier(Modifier::BOLD)
    } else {
        let bg = if theme.is_light {
            theme.surface2_color()
        } else {
            theme.surface1_color()
        };
        Style::default()
            .bg(bg)
            .fg(accent)
            .add_modifier(Modifier::BOLD)
    };
    vec![Span::styled(format!(" {label} "), style), Span::raw(" ")]
}

/// Renders a Nuvio-style row of color-coded media badge pills for a stream.
pub fn render_nuvio_badge_bar<'a>(
    badges: &NuvioBadgeSet,
    theme: &'a Theme,
    basic_terminal: bool,
    modal_active: bool,
) -> Vec<Span<'a>> {
    let mut spans = Vec::new();
    let gold = theme.rating.fg.unwrap_or(theme.base);
    let green = theme.success.fg.unwrap_or(theme.base);
    let blue = theme.sapphire.fg.unwrap_or(theme.base);
    let teal = theme.teal.fg.unwrap_or(theme.base);
    let lavender = theme.lavender.fg.unwrap_or(theme.base);
    let rose = theme.rosewater.fg.unwrap_or(theme.base);
    let red = theme.error.fg.unwrap_or(theme.base);
    let neutral = theme.text.fg.unwrap_or(theme.base);

    if badges.cached {
        let lbl = if basic_terminal {
            "CACHED".to_string()
        } else {
            "⚡ CACHED".to_string()
        };
        spans.extend(nuvio_pill(lbl, green, true, theme, basic_terminal, modal_active));
    }

    if let Some(warn) = badges.warning {
        spans.extend(nuvio_pill(
            warn.to_string(),
            red,
            true,
            theme,
            basic_terminal,
            modal_active,
        ));
    }

    let res_label = resolution_label(badges.resolution);
    if res_label != "?" {
        let (res_color, filled) = match badges.resolution {
            2160 | 4320 => (gold, true),
            1080 => (blue, false),
            720 => (teal, false),
            -1 => (lavender, false),
            _ => (neutral, false),
        };
        spans.extend(nuvio_pill(
            res_label.to_string(),
            res_color,
            filled,
            theme,
            basic_terminal,
            modal_active,
        ));
    }

    if let Some(hdr) = badges.hdr {
        spans.extend(nuvio_pill(
            hdr.to_string(),
            gold,
            false,
            theme,
            basic_terminal,
            modal_active,
        ));
    }

    if let Some(audio) = badges.audio {
        let is_premium = audio == "ATMOS" || audio == "TrueHD";
        spans.extend(nuvio_pill(
            audio.to_string(),
            if is_premium { gold } else { blue },
            false,
            theme,
            basic_terminal,
            modal_active,
        ));
    }

    if let Some(ch) = badges.channels {
        spans.extend(nuvio_pill(
            ch.to_string(),
            blue,
            false,
            theme,
            basic_terminal,
            modal_active,
        ));
    }

    if let Some(source) = badges.source {
        let is_remux = source.contains("REMUX");
        spans.extend(nuvio_pill(
            source.to_string(),
            if is_remux { gold } else { lavender },
            is_remux,
            theme,
            basic_terminal,
            modal_active,
        ));
    }

    if let Some(codec) = badges.codec {
        let label = match badges.bit_depth {
            Some(bits) => format!("{codec} {bits}"),
            None => codec.to_string(),
        };
        spans.extend(nuvio_pill(label, teal, false, theme, basic_terminal, modal_active));
    }

    if let Some(size) = &badges.size {
        spans.extend(nuvio_pill(
            size.clone(),
            neutral,
            false,
            theme,
            basic_terminal,
            modal_active,
        ));
    }

    if let Some(lang) = &badges.language {
        spans.extend(nuvio_pill(
            lang.clone(),
            rose,
            false,
            theme,
            basic_terminal,
            modal_active,
        ));
    }

    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_media_tags() {
        let tags = extract_media_tags(
            "Dune.Part.Two.2024.2160p.UHD.BluRay.x265.Atmos.TrueHD.7.1.DV.HDR",
            "hevc",
        );
        assert_eq!(tags.hdr, Some("DV"));
        assert_eq!(tags.audio, Some("ATMOS"));
        assert_eq!(tags.codec, Some("HEVC"));
        assert_eq!(tags.source, Some("BluRay"));

        let tags_web = extract_media_tags(
            "Movie.Title.2023.1080p.HDR10Plus.WEB-DL.DDP5.1.H.264",
            "H264",
        );
        assert_eq!(tags_web.hdr, Some("HDR10+"));
        assert_eq!(tags_web.audio, Some("5.1"));
        assert_eq!(tags_web.codec, Some("H.264"));
        assert_eq!(tags_web.source, Some("WEB-DL"));
    }

    #[test]
    fn test_extract_media_tags_imax_and_web_types() {
        let imax = extract_media_tags("Movie.2024.IMAX.1080p.WEB-DL.DDP5.1.x265", "");
        assert_eq!(imax.source, Some("WEB-DL IMAX"));
        let webrip = extract_media_tags("Movie.2024.1080p.WEBRip.x264", "");
        assert_eq!(webrip.source, Some("WEBRip"));
        let plain = extract_media_tags("Movie 2024 1080p", "");
        assert_eq!(plain.source, None);
    }

    #[test]
    fn test_resolution_badge_spans() {
        let theme = Theme::default();
        let spans_4k = resolution_badge_spans(2160, &theme, false, false, false);
        assert_eq!(spans_4k[0].content, "  4K   ");

        let spans_1080 = resolution_badge_spans(1080, &theme, false, false, false);
        assert_eq!(spans_1080[0].content, " 1080p ");

        let spans_720 = resolution_badge_spans(720, &theme, false, false, false);
        assert_eq!(spans_720[0].content, " 720p  ");

        let spans_sd = resolution_badge_spans(480, &theme, false, false, false);
        assert_eq!(spans_sd[0].content, " 480p  ");

        let spans_multi = resolution_badge_spans(-1, &theme, false, false, false);
        assert_eq!(spans_multi[0].content, " Multi ");

        let basic_4k = resolution_badge_spans(2160, &theme, true, false, false);
        assert_eq!(basic_4k[0].content.trim(), "[4K]");
        let basic_multi = resolution_badge_spans(-1, &theme, true, false, false);
        assert_eq!(basic_multi[0].content.trim(), "[Multi]");

        let muted_multi = resolution_badge_spans(-1, &theme, false, true, false);
        assert_eq!(muted_multi[0].style.fg, theme.muted.fg);
        let muted_basic = resolution_badge_spans(-1, &theme, true, true, false);
        assert_eq!(muted_basic[0].style.fg, theme.muted.fg);
    }

    #[test]
    fn test_all_themes_badge_readability() {
        for theme_name in crate::tui::theme::AVAILABLE_THEMES {
            let kind = crate::tui::theme::ThemeKind::parse(theme_name);
            let theme = crate::tui::theme::Theme::from_kind(kind);
            for res in [-1, 2160, 1080, 720, 480] {
                let unselected = resolution_badge_spans(res, &theme, false, false, false);
                let selected = resolution_badge_spans(res, &theme, false, false, true);
                assert!(unselected[0].style.bg.is_some());
                assert!(unselected[0].style.fg.is_some());
                assert!(selected[0].style.bg.is_some());
                assert!(selected[0].style.fg.is_some());
                assert_ne!(
                    unselected[0].style.bg, unselected[0].style.fg,
                    "Theme {theme_name} res {res} has identical fg and bg!"
                );
                assert_ne!(
                    selected[0].style.bg, selected[0].style.fg,
                    "Theme {theme_name} selected res {res} has identical fg and bg!"
                );
            }
        }
    }

    #[test]
    fn test_resolution_label() {
        assert_eq!(resolution_label(-1), "Multi");
        assert_eq!(resolution_label(4320), "4K");
        assert_eq!(resolution_label(2160), "4K");
        assert_eq!(resolution_label(1080), "1080p");
        assert_eq!(resolution_label(720), "720p");
        assert_eq!(resolution_label(480), "480p");
        assert_eq!(resolution_label(576), "480p");
        assert_eq!(resolution_label(360), "360p");
        assert_eq!(resolution_label(0), "?");
    }
    #[test]
    fn test_render_media_tag_spans() {
        let theme = Theme::default();
        let tags = MediaTags {
            hdr: Some("HDR"),
            audio: Some("5.1"),
            codec: Some("HEVC"),
            source: Some("WEB-DL"),
        };
        let spans = render_media_tag_spans(&tags, &theme, false, false);
        assert_eq!(spans.len(), 8);
        assert_eq!(spans[0].style.fg, theme.rating.fg);
        let muted_spans = render_media_tag_spans(&tags, &theme, false, true);
        for span in muted_spans.iter().take(7) {
            assert_eq!(span.style.fg, theme.muted.fg);
            assert!(!span.style.add_modifier.contains(Modifier::BOLD));
        }
        let basic_spans = render_media_tag_spans(&tags, &theme, true, false);
        assert_eq!(basic_spans[0].content, "HDR");
    }
    #[test]
    fn test_provider_origin_tag() {
        assert_eq!(provider_origin_tag(ProviderKind::MovieBox), "[MovieBox]");
        assert_eq!(provider_origin_tag(ProviderKind::FourKHdHub), "[4KHD]");
        assert_eq!(
            provider_origin_tag(ProviderKind::BdixCircleFtp),
            "[CircleFTP]"
        );
        assert_eq!(
            provider_origin_tag(ProviderKind::BdixDhakaFlix),
            "[DhakaFlix]"
        );
        assert_eq!(provider_origin_tag(ProviderKind::Addons), "[Addon]");
        assert_eq!(provider_origin_tag(ProviderKind::Dramachi), "[Dramachi]");
    }

    #[test]
    fn test_extract_resolution() {
        assert_eq!(extract_resolution("Movie 1080p BluRay", None), Some(1080));
        assert_eq!(extract_resolution("Movie 4K UHD", None), Some(2160));
        assert_eq!(extract_resolution("Movie 720p WEB", None), Some(720));
        assert_eq!(extract_resolution("Movie", Some("2160p")), Some(2160));
        assert_eq!(extract_resolution("Plain Title", None), None);
    }
}
