use crate::providers::moviebox::crypto::{
    DEFAULT_LANG, DIRECT_FILE_CARRIER, LEGACY_LIST_VERSION_CODE, SignedHeaderOptions,
    WITHHELD_FORWARDED_FOR,
};
use super::helpers::{is_legacy_resource_list_path, is_resource_position_path};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const FALLBACK_REGIONS: &[&str] = &["US", "SG", "GB"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RequestProfile {
    Classic,
    Extended,
    RegionFallback,
    Withheld,
    ViewerAddress,
    ThrottleRetryBd,
}

impl RequestProfile {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Extended => "Extended",
            Self::RegionFallback => "region-fallback",
            Self::Withheld => "withheld",
            Self::ViewerAddress => "viewer-address",
            Self::ThrottleRetryBd => "throttle-retry-BD",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(super) enum LinkProfile {
    #[default]
    AddressWithheld,
    ViewerNl,
    ViewerDe,
    ViewerEs,
}

impl LinkProfile {
    pub(super) const ALL: [Self; 4] = [
        Self::AddressWithheld,
        Self::ViewerNl,
        Self::ViewerDe,
        Self::ViewerEs,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::AddressWithheld => "address-withheld",
            Self::ViewerNl => "viewer-NL",
            Self::ViewerDe => "viewer-DE",
            Self::ViewerEs => "viewer-ES",
        }
    }

    pub(super) fn viewer_address(self, host_octet: u8) -> Option<String> {
        let network = match self {
            Self::AddressWithheld => return None,
            Self::ViewerNl => "145.112.0",
            Self::ViewerDe => "53.128.0",
            Self::ViewerEs => "83.48.0",
        };
        Some(format!("{network}.{host_octet}:443"))
    }
}

#[derive(Debug, Clone)]
pub(super) struct RequestHeaderOverrides {
    pub(super) profile: RequestProfile,
    pub(super) forwarded_for: String,
    pub(super) viewer_address: Option<String>,
    pub(super) withhold_carrier: bool,
    pub(super) carrier_override: Option<&'static str>,
    pub(super) version_code_override: Option<u32>,
    pub(super) region: String,
    pub(super) send_region_header: bool,
    pub(super) extended_headers: bool,
}

impl RequestHeaderOverrides {
    pub(super) fn baseline(
        path_and_query: &str,
        spoofed_ip: &str,
        region: &str,
        extended_compat: bool,
    ) -> Self {
        Self {
            profile: if extended_compat {
                RequestProfile::Extended
            } else {
                RequestProfile::Classic
            },
            forwarded_for: spoofed_ip.to_string(),
            viewer_address: None,
            withhold_carrier: false,
            carrier_override: is_resource_position_path(path_and_query)
                .then_some(DIRECT_FILE_CARRIER),
            version_code_override: is_legacy_resource_list_path(path_and_query)
                .then_some(LEGACY_LIST_VERSION_CODE),
            region: region.to_string(),
            send_region_header: extended_compat,
            extended_headers: extended_compat,
        }
    }

    pub(super) fn region_fallback(
        path_and_query: &str,
        spoofed_ip: &str,
        region: &str,
        extended_compat: bool,
    ) -> Self {
        Self {
            profile: RequestProfile::RegionFallback,
            forwarded_for: spoofed_ip.to_string(),
            viewer_address: None,
            withhold_carrier: false,
            carrier_override: is_resource_position_path(path_and_query)
                .then_some(DIRECT_FILE_CARRIER),
            version_code_override: is_legacy_resource_list_path(path_and_query)
                .then_some(LEGACY_LIST_VERSION_CODE),
            region: region.to_string(),
            send_region_header: true,
            extended_headers: extended_compat,
        }
    }

    pub(super) fn with_link_profile(
        path_and_query: &str,
        region: &str,
        extended_compat: bool,
        link_profile: LinkProfile,
        host_octet: u8,
    ) -> Self {
        let is_res_pos = is_resource_position_path(path_and_query);
        Self {
            profile: match link_profile {
                LinkProfile::AddressWithheld => RequestProfile::Withheld,
                _ => RequestProfile::ViewerAddress,
            },
            forwarded_for: WITHHELD_FORWARDED_FOR.to_string(),
            viewer_address: link_profile.viewer_address(host_octet),
            withhold_carrier: !is_res_pos,
            carrier_override: is_res_pos.then_some(DIRECT_FILE_CARRIER),
            version_code_override: is_legacy_resource_list_path(path_and_query)
                .then_some(LEGACY_LIST_VERSION_CODE),
            region: region.to_string(),
            send_region_header: extended_compat,
            extended_headers: extended_compat,
        }
    }

    pub(super) fn throttle_retry_bd(
        region: &str,
        extended_compat: bool,
        bd_ip: &str,
        link_profile: LinkProfile,
        host_octet: u8,
    ) -> Self {
        Self {
            profile: RequestProfile::ThrottleRetryBd,
            forwarded_for: bd_ip.to_string(),
            viewer_address: link_profile.viewer_address(host_octet),
            withhold_carrier: true,
            carrier_override: None,
            version_code_override: None,
            region: region.to_string(),
            send_region_header: extended_compat,
            extended_headers: extended_compat,
        }
    }

    pub(super) fn as_signed_options(&self) -> SignedHeaderOptions<'_> {
        SignedHeaderOptions {
            forwarded_for: &self.forwarded_for,
            viewer_address: self.viewer_address.as_deref(),
            withhold_carrier: self.withhold_carrier,
            carrier_override: self.carrier_override,
            version_code_override: self.version_code_override,
            region: &self.region,
            lang: DEFAULT_LANG,
            send_region_header: self.send_region_header,
            extended_headers: self.extended_headers,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct EscalationState {
    region_fallback_idx: Option<usize>,
    expires_at: Option<Instant>,
    preferred_link_profile: LinkProfile,
    link_profile_cooldowns: HashMap<LinkProfile, Instant>,
}

impl EscalationState {
    fn clear_if_expired(&mut self, now: Instant) {
        if self.expires_at.is_some_and(|exp| now >= exp) {
            self.region_fallback_idx = None;
            self.expires_at = None;
        }
    }

    pub(super) fn reset(&mut self) {
        self.region_fallback_idx = None;
        self.expires_at = None;
        self.preferred_link_profile = LinkProfile::AddressWithheld;
        self.link_profile_cooldowns.clear();
    }

    pub(super) fn next_fallback_region(
        &mut self,
        current_region: &str,
        now: Instant,
        ttl: Duration,
    ) -> Option<&'static str> {
        self.clear_if_expired(now);
        let start = match self.region_fallback_idx {
            Some(idx) => idx + 1,
            None => 0,
        };
        for idx in start..FALLBACK_REGIONS.len() {
            let candidate = FALLBACK_REGIONS[idx];
            if !candidate.eq_ignore_ascii_case(current_region) {
                self.region_fallback_idx = Some(idx);
                self.expires_at = Some(now + ttl);
                return Some(candidate);
            }
        }
        None
    }

    pub(super) fn active_fallback_region(&mut self, now: Instant) -> Option<&'static str> {
        self.clear_if_expired(now);
        self.region_fallback_idx
            .and_then(|idx| FALLBACK_REGIONS.get(idx).copied())
    }

    pub(super) fn preferred_link_profile(&self) -> LinkProfile {
        self.preferred_link_profile
    }

    pub(super) fn link_profile_attempt_order(&self, now: Instant) -> Vec<LinkProfile> {
        let first = self.preferred_link_profile;
        let mut order = Vec::with_capacity(LinkProfile::ALL.len());
        order.push(first);
        for profile in LinkProfile::ALL {
            if profile != first
                && self
                    .link_profile_cooldowns
                    .get(&profile)
                    .is_none_or(|&until| now >= until)
            {
                order.push(profile);
            }
        }
        order
    }

    pub(super) fn record_link_profile_success(
        &mut self,
        issuing: LinkProfile,
        withheld: &[LinkProfile],
        now: Instant,
        cooldown: Duration,
    ) {
        let retry_at = now + cooldown;
        for &profile in withheld {
            self.link_profile_cooldowns.insert(profile, retry_at);
        }
        self.link_profile_cooldowns.remove(&issuing);
        self.preferred_link_profile = issuing;
    }

    pub(super) fn record_links_withheld_everywhere(
        &mut self,
        withheld: &[LinkProfile],
        now: Instant,
        cooldown: Duration,
    ) {
        let retry_at = now + cooldown;
        let first = self.preferred_link_profile;
        for &profile in withheld {
            if profile != first {
                self.link_profile_cooldowns.insert(profile, retry_at);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct SelfTestStep {
    pub name: &'static str,
    pub passed: bool,
    pub elapsed_ms: u128,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct SelfTestReport {
    pub mode: &'static str,
    pub region: String,
    pub steps: Vec<SelfTestStep>,
}

impl SelfTestReport {
    pub fn all_passed(&self) -> bool {
        self.steps.iter().all(|s| s.passed)
    }

    pub fn format_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "MovieBox Self-Test (mode: {}, region: {})\n",
            self.mode, self.region
        ));
        for step in &self.steps {
            let status = if step.passed { "PASS" } else { "FAIL" };
            out.push_str(&format!(
                "[{}] {} ({} ms) - {}\n",
                status, step.name, step.elapsed_ms, step.detail
            ));
        }
        out.push_str(&format!(
            "Overall: {}\n",
            if self.all_passed() { "PASS" } else { "FAIL" }
        ));
        out
    }
}
