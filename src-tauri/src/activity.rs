use std::thread::Thread;
use std::time::{Duration, Instant};

const SCREEN_SAMPLE_MAX_AGE: Duration = Duration::from_secs(10);
const PLUGIN_SOURCE_PREFIX: &str = "plugin.";

pub const SOURCE_INPUT: &str = "input";
pub const SOURCE_MEDIA: &str = "media";
pub const SOURCE_SCREEN: &str = "screen";
pub const SOURCE_FULLSCREEN: &str = "host.fullscreen";
pub const MIN_ACTIVE_SECONDS: u32 = 15;
pub const FULLSCREEN_GATE_MIN_SECONDS: u32 = 15;
pub const NOW_INPUT_ACTIVE_WINDOW: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivitySource {
    pub source: String,
    pub active: bool,
}

impl ActivitySource {
    fn is_plugin(&self) -> bool {
        self.source.starts_with(PLUGIN_SOURCE_PREFIX)
    }
}

pub fn has_active_plugin_source(sources: &[ActivitySource]) -> bool {
    sources
        .iter()
        .any(|source| source.active && source.is_plugin())
}

pub fn minute_is_active(active_seconds: u32) -> bool {
    active_seconds >= MIN_ACTIVE_SECONDS
}

pub fn input_is_active_now(last_active_sample_at: Option<Instant>, now: Instant) -> bool {
    last_active_sample_at
        .is_some_and(|sampled_at| now.saturating_duration_since(sampled_at) <= NOW_INPUT_ACTIVE_WINDOW)
}

pub fn fullscreen_gate_applies(fullscreen_seconds: u32) -> bool {
    fullscreen_seconds >= FULLSCREEN_GATE_MIN_SECONDS
}

/// A known screen state replaces input/media detection. Fullscreen breaks always win.
#[cfg(test)]
pub fn resolve_active(input: bool, media: bool, screen: Option<bool>, fullscreen: bool) -> bool {
    resolve_active_with_sources(input, media, screen, &[], fullscreen)
}

/// Plugin sources are positive evidence: one active device wins over local rest.
pub fn resolve_active_with_sources(
    input: bool,
    media: bool,
    screen: Option<bool>,
    sources: &[ActivitySource],
    fullscreen: bool,
) -> bool {
    if fullscreen {
        return false;
    }
    if has_active_plugin_source(sources) {
        return true;
    }
    screen.unwrap_or(input || media)
}

/// Minute API: local input needs the same 15-second threshold as settle.
pub fn resolve_minute_active(
    active_seconds: u32,
    media: bool,
    screen: Option<bool>,
    sources: &[ActivitySource],
    fullscreen: bool,
) -> bool {
    resolve_active_with_sources(
        minute_is_active(active_seconds),
        media,
        screen,
        sources,
        fullscreen,
    )
}

/// Current API: this computer is being used right now (minute-level plugin
/// sources are intentionally excluded; use `resolve_minute_active` for them).
pub fn resolve_now_active(
    input_active_now: bool,
    media: bool,
    screen: Option<bool>,
    fullscreen: bool,
) -> bool {
    resolve_active_with_sources(input_active_now, media, screen, &[], fullscreen)
}

/// Fuse a settled minute from its persisted source rows.
pub fn resolve_from_sources(sources: &[ActivitySource]) -> bool {
    let fullscreen = sources
        .iter()
        .any(|source| source.source == SOURCE_FULLSCREEN && source.active);
    let input = sources
        .iter()
        .any(|source| source.source == SOURCE_INPUT && source.active);
    let media = sources
        .iter()
        .any(|source| source.source == SOURCE_MEDIA && source.active);
    let screen = sources
        .iter()
        .find(|source| source.source == SOURCE_SCREEN)
        .map(|source| source.active);
    resolve_active_with_sources(input, media, screen, sources, fullscreen)
}

/// A plugin observation belongs to the minute that ends at the next boundary,
/// matching the timestamp used by the minute settle loop.
pub fn record_timestamp_for_observation(at: i64) -> i64 {
    (at.div_euclid(60) + 1) * 60
}

pub fn current_record_timestamp() -> i64 {
    record_timestamp_for_observation(chrono::Local::now().timestamp())
}

pub fn validate_plugin_source(source: &str) -> Result<(), String> {
    let source = source.trim();
    if source.is_empty() || source.len() > 32 {
        return Err("activity source must be 1-32 characters".into());
    }
    if !source
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("activity source may only contain letters, digits, '.', '-' and '_'".into());
    }
    Ok(())
}

/// Either known rest signal wins; activity requires both signals to be known.
#[cfg(any(target_os = "linux", target_os = "windows", test))]
pub fn screen_active(screen_on: Option<bool>, locked: Option<bool>) -> Option<bool> {
    match (screen_on, locked) {
        (Some(false), _) | (_, Some(true)) => Some(false),
        (Some(true), Some(false)) => Some(true),
        _ => None,
    }
}

#[derive(Default)]
pub struct ScreenState {
    pub enabled: bool,
    revision: u64,
    sample: Option<(Instant, bool)>,
    sampler: Option<Thread>,
}

impl ScreenState {
    pub fn set_enabled(&mut self, enabled: bool) -> u64 {
        self.enabled = enabled;
        self.revision = self.revision.wrapping_add(1);
        self.sample = None;
        if let Some(sampler) = &self.sampler {
            sampler.unpark();
        }
        self.revision
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub(crate) fn attach_sampler(&mut self, sampler: Thread) {
        self.sampler = Some(sampler);
    }

    pub fn update(&mut self, revision: u64, started: Instant, active: Option<bool>) {
        // A slow read from before a toggle must not overwrite the new mode's state.
        if revision == self.revision {
            if let Some(active) = active {
                self.sample = Some((started, active));
            }
        }
    }

    pub fn detected(&self) -> Option<bool> {
        self.sample
            .filter(|(at, _)| at.elapsed() < SCREEN_SAMPLE_MAX_AGE)
            .map(|(_, on)| on)
    }

    pub fn active(&self) -> Option<bool> {
        if self.enabled {
            self.detected()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_or_display_off_means_rest_even_when_the_other_signal_is_unknown() {
        for (on, locked, expected) in [
            (Some(true), Some(false), Some(true)),
            (Some(true), Some(true), Some(false)),
            (Some(false), Some(false), Some(false)),
            (Some(false), Some(true), Some(false)),
            (Some(false), None, Some(false)),
            (None, Some(true), Some(false)),
            (Some(true), None, None),
            (None, Some(false), None),
            (None, None, None),
        ] {
            let screen = screen_active(on, locked);
            assert_eq!(screen, expected, "on={on:?}, locked={locked:?}");
            if expected == Some(false) {
                assert!(!resolve_active(true, true, screen, false));
            }
        }
    }

    #[test]
    fn lock_unlock_and_display_changes_update_activity_without_input() {
        let mut screen = ScreenState::default();
        let revision = screen.set_enabled(true);
        for (on, locked, expected) in [
            (true, false, true),
            (true, true, false),
            (false, true, false),
            (true, true, false),
            (true, false, true),
            (false, false, false),
        ] {
            screen.update(revision, Instant::now(), screen_active(Some(on), Some(locked)));
            assert_eq!(screen.active(), Some(expected));
            assert_eq!(resolve_active(false, false, screen.active(), false), expected);
        }
    }

    #[test]
    fn screen_mode_replaces_input_and_media_but_preserves_fullscreen_breaks() {
        for input in [false, true] {
            for media in [false, true] {
                assert!(resolve_active(input, media, Some(true), false));
                assert!(!resolve_active(input, media, Some(false), false));
                assert!(!resolve_active(input, media, Some(true), true));
                assert_eq!(resolve_active(input, media, None, false), input || media);
                assert!(!resolve_active(input, media, None, true));
            }
        }
    }

    #[test]
    fn plugin_activity_wins_over_local_rest_but_not_fullscreen() {
        let sources = vec![
            ActivitySource {
                source: SOURCE_SCREEN.into(),
                active: false,
            },
            ActivitySource {
                source: "plugin.phone".into(),
                active: true,
            },
        ];
        assert!(resolve_from_sources(&sources));
        assert!(!resolve_active_with_sources(
            false,
            false,
            Some(false),
            &sources,
            true
        ));
        let gated = vec![
            ActivitySource {
                source: SOURCE_FULLSCREEN.into(),
                active: true,
            },
            ActivitySource {
                source: "plugin.phone".into(),
                active: true,
            },
        ];
        assert!(!resolve_from_sources(&gated));
    }

    #[test]
    fn plugin_rest_does_not_override_local_activity() {
        let sources = vec![
            ActivitySource {
                source: SOURCE_INPUT.into(),
                active: true,
            },
            ActivitySource {
                source: "plugin.phone".into(),
                active: false,
            },
        ];
        assert!(resolve_from_sources(&sources));
    }

    #[test]
    fn observation_minutes_follow_settle_timestamps() {
        assert_eq!(record_timestamp_for_observation(60), 120);
        assert_eq!(record_timestamp_for_observation(119), 120);
        assert_eq!(record_timestamp_for_observation(120), 180);
    }

    #[test]
    fn plugin_sources_are_small_safe_tokens() {
        assert!(validate_plugin_source("phone").is_ok());
        assert!(validate_plugin_source("tablet.bedroom").is_ok());
        assert!(validate_plugin_source("").is_err());
        assert!(validate_plugin_source("phone room").is_err());
        assert!(validate_plugin_source(&"x".repeat(33)).is_err());
    }

    #[test]
    fn minute_needs_fifteen_active_seconds() {
        assert!(!minute_is_active(14));
        assert!(minute_is_active(15));
        assert!(minute_is_active(16));
    }

    #[test]
    fn now_input_is_active_only_while_the_last_sample_is_recent() {
        let now = Instant::now();
        assert!(!input_is_active_now(None, now));
        assert!(input_is_active_now(Some(now), now));
        assert!(input_is_active_now(
            Some(now - Duration::from_secs(3)),
            now
        ));
        assert!(!input_is_active_now(
            Some(now - Duration::from_secs(3) - Duration::from_millis(1)),
            now
        ));
    }

    #[test]
    fn minute_resolution_uses_fifteen_seconds_and_plugin_sources() {
        assert!(!resolve_minute_active(14, false, None, &[], false));
        assert!(resolve_minute_active(15, false, None, &[], false));
        assert!(!resolve_minute_active(60, true, None, &[], true));

        let plugin = vec![ActivitySource {
            source: "plugin.phone".into(),
            active: true,
        }];
        assert!(resolve_minute_active(0, false, None, &plugin, false));
        assert!(!resolve_minute_active(15, false, None, &plugin, true));
    }

    #[test]
    fn now_resolution_uses_immediate_signals_and_fullscreen_gate() {
        assert!(!resolve_now_active(false, false, None, false));
        assert!(resolve_now_active(true, false, None, false));
        assert!(resolve_now_active(false, true, None, false));
        assert!(resolve_now_active(false, false, Some(true), false));
        assert!(!resolve_now_active(true, true, Some(false), false));
        assert!(!resolve_now_active(true, true, Some(true), true));
    }

    #[test]
    fn fullscreen_gate_needs_fifteen_seconds() {
        assert!(!fullscreen_gate_applies(14));
        assert!(fullscreen_gate_applies(15));
        assert!(fullscreen_gate_applies(60));
    }

    #[test]
    fn failed_probes_keep_the_last_sample_until_it_is_stale() {
        let mut screen = ScreenState::default();
        screen.update(0, Instant::now(), Some(true));
        assert_eq!(screen.active(), None);
        let revision = screen.set_enabled(true);
        assert_eq!(screen.active(), None);
        screen.update(revision, Instant::now(), Some(false));
        assert_eq!(screen.active(), Some(false));
        screen.update(revision, Instant::now(), None);
        assert_eq!(screen.active(), Some(false));
        screen.update(revision, Instant::now() - SCREEN_SAMPLE_MAX_AGE, Some(true));
        assert_eq!(screen.active(), None);
    }

    #[test]
    fn toggling_discards_in_flight_reads_and_cached_state() {
        let mut screen = ScreenState::default();
        let old = screen.set_enabled(true);
        screen.update(old, Instant::now(), Some(true));
        screen.set_enabled(false);
        let current = screen.set_enabled(true);
        screen.update(old, Instant::now(), Some(false));
        assert_eq!(screen.active(), None);
        screen.update(current, Instant::now(), Some(true));
        assert_eq!(screen.active(), Some(true));
    }
}
