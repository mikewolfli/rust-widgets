// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! MediaPlayer widget.

use core::cell::Cell;
use core::fmt::Write as _;

use alloc::sync::Arc;
use rust_widgets::core::Point;
use rust_widgets::core::{Color, HorizontalAlignment, MediaClock, Rect};
use rust_widgets::event::{key_codes, Event, EventHandler};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{GenericSignal, Signal1};
use rust_widgets::widget::capability::coercion::{
    expect_bool, expect_f32, expect_string, expect_u8_saturating, expect_usize,
};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::companions::PlaylistPanel;
use rust_widgets::widget::metrics::{dimensions, effective_font};
use rust_widgets::widget::{BaseWidget, Draw, IconName, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// The inset a media player's own chrome keeps from its surface edges: 10.
///
/// One value for the two stacked labels and the transport rule, so all three share a leading
/// edge and a bottom margin instead of each spelling its own `10`/`6`/`8` offsets.
const MEDIA_PLAYER_PADDING: i32 = 10;

/// The largest dimension a [`MediaFrame`] accepts on either axis: 16384.
///
/// This mirrors the image-decoder cap (`src/image/decoder.rs`): a frame this large is already
/// far beyond any real surface, and the bound keeps width × height × 4 inside `usize` on
/// 32-bit targets.
pub const MAX_MEDIA_FRAME_DIMENSION: u32 = 16_384;

/// Lightweight media player stateful control.
/// A decoded video frame, ready to paint.
///
/// Pixels are RGBA8 in row-major order and are shared, so a decoder can hand the same buffer
/// to several players without copying it. `MediaPlayer` scales the frame into its picture area,
/// preserving the frame's aspect ratio.
#[derive(Clone, Debug)]
pub struct MediaFrame {
    pixels: Arc<Vec<u8>>,
    width: u32,
    height: u32,
}

impl MediaFrame {
    /// Wraps `pixels` as a `width`×`height` RGBA frame, or `None` when the buffer is too
    /// short or the declared size is impossible.
    ///
    /// A dimension above [`MAX_MEDIA_FRAME_DIMENSION`] is refused rather than trusted: the
    /// RGBA length is computed in `u64`, so a hostile header can neither overflow the check
    /// nor let an under-sized buffer through. This is the same 16384×16384 bound the image
    /// decoders enforce.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = Self::expected_len(width, height)?;
        if pixels.len() < expected {
            return None;
        }
        Some(Self { pixels: Arc::new(pixels), width, height })
    }

    /// Wraps an already shared buffer.
    ///
    /// Uses the same validation as [`MediaFrame::new`].
    pub fn from_shared(width: u32, height: u32, pixels: Arc<Vec<u8>>) -> Option<Self> {
        let expected = Self::expected_len(width, height)?;
        (pixels.len() >= expected).then_some(Self { pixels, width, height })
    }

    /// The RGBA byte length `width`×`height` implies, or `None` for a degenerate or
    /// oversized frame.
    ///
    /// The multiplication is checked in `u64` *before* the buffer is examined, so the guard
    /// cannot itself overflow on any `u32` input (the defect this pins).
    fn expected_len(width: u32, height: u32) -> Option<usize> {
        if width == 0 || height == 0 {
            return None;
        }
        if width > MAX_MEDIA_FRAME_DIMENSION || height > MAX_MEDIA_FRAME_DIMENSION {
            return None;
        }
        let bytes = u64::from(width).checked_mul(u64::from(height))?.checked_mul(4)?;
        usize::try_from(bytes).ok()
    }

    /// The frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The shared RGBA bytes.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// How a media player behaves when the media reaches its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepeatMode {
    /// Stop at the end (the default).
    #[default]
    Off,
    /// Replay the current track.
    One,
    /// Advance to the next playlist entry, wrapping at the end.
    All,
}

impl RepeatMode {
    /// The token this mode is published under.
    pub fn token(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::One => "one",
            Self::All => "all",
        }
    }

    /// Parses a published token; `None` for an unknown spelling.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "off" => Some(Self::Off),
            "one" => Some(Self::One),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// One subtitle cue: the half-open interval `[start_ms, end_ms)` and the text shown in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleCue {
    /// First position the cue is visible at.
    pub start_ms: u64,
    /// First position the cue is no longer visible at.
    pub end_ms: u64,
    /// The text painted while the cue is active.
    pub text: String,
}

impl SubtitleCue {
    /// Creates a cue, normalising an inverted interval to empty rather than negative.
    pub fn new(start_ms: u64, end_ms: u64, text: impl Into<String>) -> Self {
        Self { start_ms, end_ms: end_ms.max(start_ms), text: text.into() }
    }

    /// Whether `position_ms` falls inside the cue's half-open interval.
    pub fn contains(&self, position_ms: u64) -> bool {
        position_ms >= self.start_ms && position_ms < self.end_ms
    }
}

/// A media transport: source, clock, transport rule, volume, rate and optional picture.
///
/// The control owns the interaction and the display; decoding and process handling stay with
/// the host, which feeds frames through [`MediaPlayer::set_frame`].
pub struct MediaPlayer {
    base: BaseWidget,
    source: Option<String>,
    /// The master timeline (BLUE24 §12 U-2).
    ///
    /// # Why the position moved out of this struct
    ///
    /// This control used to hold `playing: bool` and `position_ms: u64` of its own, and advance the
    /// second with `tick` — which is exactly the same fact as a [`MediaClock`]'s state and position,
    /// written a second time. Two copies of one timeline is the defect principle #54 names: the day
    /// one of them gained a rate, a seek clamp or an end rule, the other would not. The clock is now
    /// the single home for the position and the state, and this control reads them through it.
    ///
    /// The public API is unchanged — `position_ms()`, `is_playing()`, `play()`, `pause()`, `seek_to()`
    /// all still answer as before — so a caller sees a refactor rather than a behaviour change.
    clock: MediaClock,
    /// The media's duration, in milliseconds.
    ///
    /// Kept as the control's own field rather than read from the clock because `duration_ms` is a
    /// **uint** in the capability contract (`duration_ms`), while the clock works in seconds. The
    /// clock mirrors it for its clamp; this is the value the property reports.
    duration_ms: u64,
    volume: u8,
    muted: bool,
    fullscreen: bool,
    /// The decoded frame to show, if any.
    frame: Option<MediaFrame>,
    /// Whether the progress handle is being dragged.
    scrubbing: bool,
    /// Whether the volume rail is being dragged.
    adjusting_volume: bool,
    /// Media queued after the current one.
    playlist: Vec<String>,
    /// The playlist entry currently loaded, when the source came from the playlist.
    playlist_index: Option<usize>,
    /// The chrome that lists [`Self::playlist`], when a host attached one (W7-08).
    ///
    /// The model is the player's; the panel mirrors it through [`Self::sync_playlist_panel`],
    /// exactly as `VideoPlayer` does.
    playlist_panel: Option<PlaylistPanel>,
    /// The chapter markers, as `(position_ms, title)`.
    chapters: Vec<(u64, String)>,
    /// How the player behaves when the media reaches its end.
    repeat_mode: RepeatMode,
    /// Whether the player is waiting for data; painted as a loading state.
    buffering: bool,
    /// The title line, derived from the source when the source is set.
    ///
    /// The title is `source.rsplit('/')`, which the paint ran on every frame for a string that
    /// only changes with the source (SP-P66).
    title_cache: String,
    /// The status line and the fields it was built from; rebuilt only when one of them moves.
    status_cache: String,
    /// `(playing, muted, volume, fullscreen, buffering)` behind `status_cache`.
    status_key: Option<(bool, bool, u8, bool, bool)>,
    /// The painted `position / duration` line, rebuilt only when its second boundary moves.
    ///
    /// The playing clock drives a repaint every frame while the readout has one-second
    /// resolution, so the same three allocations were repeated for a string that had not changed
    /// (SPX-X11). This mirrors `status_cache`.
    readout_cache: String,
    /// `(position_ms / 1000, duration_ms)` behind `readout_cache`.
    readout_key: Option<(u64, u64)>,
    /// The painted playback-rate label, rebuilt only when the rate changes.
    rate_text_cache: String,
    /// The `playback_rate` bits behind `rate_text_cache`.
    rate_text_key: Option<u32>,
    /// Emitted when the host should change the window's fullscreen state.
    pub fullscreen_requested: Signal1<bool>,
    /// Emitted when playback toggles.
    pub playback_changed: Signal1<bool>,
    /// Emitted when position changes.
    pub position_changed: Signal1<u64>,
    /// Emitted when volume changes.
    pub volume_changed: Signal1<u8>,
    /// Emitted when source changes.
    pub source_changed: Signal1<String>,
    /// Emitted exactly once when playback reaches the media's end.
    pub media_ended: GenericSignal,
    /// Emitted with the chapter index when a chapter marker is pressed.
    pub chapter_selected: Signal1<usize>,
    /// Whether the formatted `position / duration` readout is painted (SP-106).
    show_time_readout: bool,
    /// The seek position the pointer is previewing over the transport rule.
    seek_preview_ms: Option<u64>,
    /// Buffered ranges as `(start_ms, end_ms)`, painted on the transport rule (SP-106).
    buffer_ranges: Vec<(u64, u64)>,
    /// Subtitle cues, painted while the clock is inside one (SP-106). Sorted by `start_ms`, so
    /// the per-frame lookup can keep a cursor instead of scanning the whole track.
    subtitles: Vec<SubtitleCue>,
    /// Cached cue index for [`Self::subtitle_at`], so a forward-playing clock is O(1).
    subtitle_cursor: Cell<usize>,
    /// Prefix maxima of the cue end times, index-aligned with the sorted cue list.
    ///
    /// The walk-back in [`Self::subtitle_at`] must know whether *any* earlier cue can still reach
    /// the position. Checking only the cue under the probe stopped at the first short cue and
    /// missed an enclosing one (a `0..3000` cue behind a `1000..2000` cue); walking every cue
    /// back would make the per-frame lookup linear. The prefix maximum answers it in one compare.
    subtitle_max_end: Vec<u64>,
    /// Emitted with the seek position while the pointer hovers the transport rule, and with
    /// `None` when it leaves. Nothing is emitted with no subscribers (SP-106).
    pub seek_preview: Signal1<Option<u64>>,
}

impl MediaPlayer {
    /// Creates empty media player.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::VideoPlayer, geometry, "MediaPlayer"),
            source: None,
            clock: MediaClock::new(),
            duration_ms: 0,
            volume: 80,
            muted: false,
            fullscreen: false,
            frame: None,
            scrubbing: false,
            adjusting_volume: false,
            playlist: Vec::new(),
            playlist_index: None,
            playlist_panel: None,
            chapters: Vec::new(),
            repeat_mode: RepeatMode::Off,
            buffering: false,
            title_cache: String::from("No media"),
            status_cache: String::new(),
            status_key: None,
            readout_cache: String::new(),
            readout_key: None,
            rate_text_cache: String::new(),
            rate_text_key: None,
            fullscreen_requested: Signal1::new(),
            playback_changed: Signal1::new(),
            position_changed: Signal1::new(),
            volume_changed: Signal1::new(),
            source_changed: Signal1::new(),
            media_ended: GenericSignal::new(),
            chapter_selected: Signal1::new(),
            show_time_readout: false,
            seek_preview_ms: None,
            buffer_ranges: Vec::new(),
            subtitles: Vec::new(),
            subtitle_cursor: Cell::new(0),
            subtitle_max_end: Vec::new(),
            seek_preview: Signal1::new(),
        }
    }

    /// Whether the time readout is painted.
    pub fn show_time_readout(&self) -> bool {
        self.show_time_readout
    }

    /// Enables the `position / duration` readout. It is off by default, so the historical view
    /// is unchanged unless a caller asks for it.
    pub fn set_show_time_readout(&mut self, show: bool) {
        if self.show_time_readout == show {
            return;
        }
        self.show_time_readout = show;
        self.base.request_redraw();
    }

    /// The formatted `position / duration` readout, e.g. `1:05 / 2:05`.
    pub fn time_readout(&self) -> String {
        rust_widgets::compat::format!(
            "{} / {}",
            Self::format_time(self.position_ms()),
            Self::format_time(self.duration_ms)
        )
    }

    /// The `m:ss` or `h:mm:ss` label for a millisecond position.
    fn format_time(ms: u64) -> String {
        let seconds = ms / 1000;
        let hours = seconds / 3600;
        let minutes = (seconds / 60) % 60;
        let seconds = seconds % 60;
        if hours > 0 {
            rust_widgets::compat::format!("{hours}:{minutes:02}:{seconds:02}")
        } else {
            rust_widgets::compat::format!("{minutes}:{seconds:02}")
        }
    }

    /// The seek position the pointer is previewing, if any.
    pub fn seek_preview_ms(&self) -> Option<u64> {
        self.seek_preview_ms
    }

    /// Replaces the buffered ranges shown on the transport rule.
    pub fn set_buffer_ranges(&mut self, mut ranges: Vec<(u64, u64)>) {
        for range in &mut ranges {
            if range.1 < range.0 {
                core::mem::swap(&mut range.0, &mut range.1);
            }
        }
        if self.buffer_ranges == ranges {
            return;
        }
        self.buffer_ranges = ranges;
        self.base.request_redraw();
    }

    /// The buffered ranges as configured.
    pub fn buffer_ranges(&self) -> &[(u64, u64)] {
        &self.buffer_ranges
    }

    /// Replaces the subtitle cues. An empty list is the default and paints nothing.
    ///
    /// Cues are sorted by start time here, so the per-frame lookup can walk a cursor instead of
    /// scanning the track; [`Self::subtitles`] reports the sorted list.
    ///
    /// Overlapping cues are allowed, and overlap is resolved at lookup time rather than by
    /// trimming the track: where two cues cover the same position the one with the **latest
    /// start** wins, so a cue that refines the timing of one still on screen takes over. See
    /// [`Self::subtitle_at`].
    pub fn set_subtitles(&mut self, mut cues: Vec<SubtitleCue>) {
        cues.sort_by_key(|cue| cue.start_ms);
        if self.subtitles == cues {
            return;
        }
        self.subtitles = cues;
        self.subtitle_cursor.set(0);
        self.rebuild_subtitle_max_end();
        self.base.request_redraw();
    }

    /// Recomputes the end-time prefix maxima after the cue list changed.
    fn rebuild_subtitle_max_end(&mut self) {
        self.subtitle_max_end.clear();
        self.subtitle_max_end.reserve(self.subtitles.len());
        let mut max_end = 0;
        for cue in &self.subtitles {
            max_end = max_end.max(cue.end_ms);
            self.subtitle_max_end.push(max_end);
        }
    }

    /// The subtitle cues as configured, in start order.
    pub fn subtitles(&self) -> &[SubtitleCue] {
        &self.subtitles
    }

    /// The cue visible at `position_ms`.
    ///
    /// # Why this is not a linear scan
    ///
    /// `draw` calls this every frame, so a full `iter().find` made the cost grow with the length
    /// of the track. The cues are sorted by start, so a monotonically advancing clock keeps a
    /// cursor and answers in one comparison; a backwards seek binary-searches for the first cue
    /// that could contain the position. Overlapping cues resolve to the one with the latest start
    /// that covers the position, walking back over earlier cues whose end is still ahead of it.
    pub fn subtitle_at(&self, position_ms: u64) -> Option<&str> {
        if self.subtitles.is_empty() {
            return None;
        }
        let mut index = self.subtitle_cursor.get().min(self.subtitles.len() - 1);
        if self.subtitles[index].start_ms > position_ms {
            // The clock moved backwards: find the last cue whose start is at or before it.
            index =
                self.subtitles.partition_point(|cue| cue.start_ms <= position_ms).saturating_sub(1);
        } else {
            while index + 1 < self.subtitles.len()
                && self.subtitles[index + 1].start_ms <= position_ms
            {
                index += 1;
            }
        }
        self.subtitle_cursor.set(index);
        let mut probe = index + 1;
        while probe > 0 {
            probe -= 1;
            let cue = &self.subtitles[probe];
            if cue.contains(position_ms) {
                return Some(cue.text.as_str());
            }
            // No cue at or before this one reaches past the position, so none of them can cover
            // it. Testing the cue's own end instead pruned a still-covering enclosing cue.
            if self.subtitle_max_end.get(probe).is_none_or(|max| *max <= position_ms) {
                break;
            }
        }
        None
    }

    /// The cue covering the current clock position.
    pub fn active_subtitle(&self) -> Option<&str> {
        self.subtitle_at(self.position_ms())
    }

    /// Updates the seek preview, publishing it only when something is listening.
    ///
    /// A preview is a hint to the host, so an unwired player must not repaint on every pointer
    /// move over the rule: with no subscriber the state is still remembered (a later subscriber
    /// sees the current answer) but no signal and no frame are produced.
    fn update_seek_preview(&mut self, preview: Option<u64>) {
        if self.seek_preview_ms == preview {
            return;
        }
        self.seek_preview_ms = preview;
        if self.seek_preview.slot_count() > 0 {
            self.seek_preview.emit(preview);
            self.base.request_redraw();
        }
    }

    /// The seek position a pointer at `pos` addresses on the transport rule.
    fn position_from_point(&self, pos: Point) -> Option<u64> {
        let bar = self.progress_rect();
        if bar.width == 0 || self.duration_ms == 0 {
            return None;
        }
        let ratio = ((pos.x - bar.x) as f32 / bar.width as f32).clamp(0.0, 1.0);
        Some((f64::from(ratio) * self.duration_ms as f64).round() as u64)
    }

    /// The master timeline, so a caller can read the rate or ask for a frame verdict.
    pub fn clock(&self) -> &MediaClock {
        &self.clock
    }

    /// The master timeline, mutably — for the playback rate.
    pub fn clock_mut(&mut self) -> &mut MediaClock {
        &mut self.clock
    }

    /// Whether playback is running. Named for what the clock reports, so the two cannot disagree.
    fn is_playing_internal(&self) -> bool {
        self.clock.state() == rust_widgets::core::PlaybackState::Playing
    }

    /// Returns current media source.
    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    /// Sets media source and optional known duration.
    pub fn set_source(&mut self, source: impl Into<String>, duration_ms: u64) {
        let source = source.into();
        self.title_cache = source.rsplit('/').next().unwrap_or(source.as_str()).to_string();
        self.source = Some(source.clone());
        // The decoded picture belongs to the source it came from; a new source starts with no
        // frame rather than showing the previous media under the new title.
        self.frame = None;
        // The cursor names the entry that is loaded, so it follows a source set directly (and
        // becomes `None` for a source outside the list).
        self.playlist_index = self.playlist.iter().position(|item| *item == source);
        self.duration_ms = duration_ms;
        self.seek_preview_ms = None;
        self.clock.stop();
        self.clock.set_duration(duration_ms as f64 / 1000.0);
        self.source_changed.emit(source);
        self.playback_changed.emit(false);
        self.position_changed.emit(0);
        self.sync_playlist_panel();
        self.base.request_redraw();
    }

    /// Clears loaded source.
    pub fn clear_source(&mut self) {
        self.source = None;
        self.title_cache = String::from("No media");
        self.duration_ms = 0;
        self.seek_preview_ms = None;
        // The picture and the queue cursor were facts about the source; keeping them would show
        // the old frame over the "No media" title and let `next_track` resume from a media that
        // is no longer loaded.
        self.frame = None;
        self.playlist_index = None;
        self.clock.stop();
        self.clock.set_duration(0.0);
        self.playback_changed.emit(false);
        self.position_changed.emit(0);
        self.sync_playlist_panel();
        self.base.request_redraw();
    }

    /// Returns whether playback is active.
    pub fn is_playing(&self) -> bool {
        self.is_playing_internal()
    }

    /// Returns duration in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    /// Returns current playback position in milliseconds.
    ///
    /// Read through the clock rather than from a field of its own: one timeline, one answer.
    pub fn position_ms(&self) -> u64 {
        (self.clock.position() * 1000.0).round() as u64
    }

    /// Returns volume level [0, 100].
    pub fn volume(&self) -> u8 {
        self.volume
    }

    /// Returns muted state.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Returns fullscreen state.
    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// Starts playback if source exists.
    pub fn play(&mut self) -> bool {
        if self.source.is_none() {
            return false;
        }
        if !self.is_playing_internal() {
            // The clock rewinds a finished track, which is a position change the host mirrors.
            let was_ended = self.clock.state() == rust_widgets::core::PlaybackState::Ended;
            self.clock.play();
            if was_ended {
                let position = self.position_ms();
                self.position_changed.emit(position);
            }
            self.playback_changed.emit(true);
            self.base.request_redraw();
        }
        true
    }

    /// Pauses playback.
    pub fn pause(&mut self) {
        if self.is_playing_internal() {
            self.clock.pause();
            self.playback_changed.emit(false);
            self.base.request_redraw();
        }
    }

    /// Toggles play/pause.
    pub fn toggle_playback(&mut self) -> bool {
        if self.is_playing_internal() {
            self.pause();
            true
        } else {
            self.play()
        }
    }

    /// Seeks to absolute position.
    pub fn seek_to(&mut self, position_ms: u64) {
        let next = position_ms.min(self.duration_ms);
        if next != self.position_ms() {
            let was_playing = self.is_playing_internal();
            self.clock.seek(next as f64 / 1000.0);
            self.position_changed.emit(self.position_ms());
            // `MediaClock::seek` reports `Ended` when the position lands exactly on the
            // duration, so the playing fact changed and must be announced.
            if was_playing && !self.is_playing_internal() {
                self.playback_changed.emit(false);
            }
            self.base.request_redraw();
        }
    }

    /// Seeks by signed delta milliseconds.
    pub fn seek_by(&mut self, delta_ms: i64) {
        // `duration_ms` is a `u64`; casting it to `i64` turns a long source negative and makes
        // `clamp(0, ..)` panic on its `min <= max` assertion. Staying unsigned (with a signed add)
        // also keeps a large delta from overflowing.
        let current = self.position_ms();
        let next = current.saturating_add_signed(delta_ms).min(self.duration_ms);
        self.seek_to(next);
    }

    /// Sets volume [0, 100].
    pub fn set_volume(&mut self, volume: u8) {
        let next = volume.min(100);
        if next != self.volume {
            self.volume = next;
            self.volume_changed.emit(self.volume);
            self.base.request_redraw();
        }
    }

    /// Sets muted state.
    pub fn set_muted(&mut self, muted: bool) {
        if self.muted != muted {
            self.muted = muted;
            self.base.request_redraw();
        }
    }

    /// Toggles mute.
    pub fn toggle_mute(&mut self) {
        self.set_muted(!self.muted);
    }

    /// Sets fullscreen state.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        if self.fullscreen != fullscreen {
            self.fullscreen = fullscreen;
            self.fullscreen_requested.emit(fullscreen);
            self.base.request_redraw();
        }
    }

    /// Toggles fullscreen state.
    pub fn toggle_fullscreen(&mut self) {
        self.set_fullscreen(!self.fullscreen);
    }

    /// The playback rate multiplier.
    ///
    /// Read from the clock, which is the one home for the timeline: a host that reaches the rate
    /// through [`Self::clock_mut`] is reflected here immediately, where a cached copy made the
    /// accessor (and the painted `1.00x` label) disagree with the clock actually driving playback.
    pub fn playback_rate(&self) -> f32 {
        self.clock.rate() as f32
    }

    /// Sets the playback rate, clamped to `0.25..=4.0`.
    pub fn set_playback_rate(&mut self, rate: f32) {
        if !rate.is_finite() {
            return;
        }
        let rate = rate.clamp(0.25, 4.0);
        if (self.playback_rate() - rate).abs() < f32::EPSILON {
            return;
        }
        self.clock.set_rate(f64::from(rate));
        self.base.request_redraw();
    }

    /// How the player behaves when the media ends.
    pub fn repeat_mode(&self) -> RepeatMode {
        self.repeat_mode
    }

    /// Sets the end-of-media behaviour.
    pub fn set_repeat_mode(&mut self, mode: RepeatMode) {
        if self.repeat_mode == mode {
            return;
        }
        self.repeat_mode = mode;
        self.base.request_redraw();
    }

    /// Whether the player is displaying its loading state.
    ///
    /// Buffering is a state of the *host's* pipeline, so the player does not guess it: a host that
    /// started a fetch says so, and the transport rule and status line show it (SP-58).
    pub fn is_buffering(&self) -> bool {
        self.buffering
    }

    /// Shows or clears the loading state.
    pub fn set_buffering(&mut self, buffering: bool) {
        if self.buffering == buffering {
            return;
        }
        self.buffering = buffering;
        self.base.request_redraw();
    }

    /// Shows a decoded RGBA frame.
    pub fn set_frame(&mut self, frame: MediaFrame) {
        self.frame = Some(frame);
        self.base.request_redraw();
    }

    /// Removes the current frame, returning the player to its status-only view.
    pub fn clear_frame(&mut self) {
        if self.frame.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Returns the current frame.
    pub fn frame(&self) -> Option<&MediaFrame> {
        self.frame.as_ref()
    }

    /// Replaces the playlist.
    pub fn set_playlist(&mut self, playlist: Vec<String>) {
        self.playlist = playlist;
        // A source that names a playlist entry keeps its position, so a host that sets the
        // list after the source does not lose the "where am I" answer.
        self.playlist_index = self
            .source
            .as_ref()
            .and_then(|source| self.playlist.iter().position(|item| item == source));
        self.sync_playlist_panel();
        self.base.request_redraw();
    }

    /// Returns the playlist.
    pub fn playlist(&self) -> &[String] {
        &self.playlist
    }

    /// The playlist entry currently loaded, if the source came from the playlist.
    pub fn playlist_index(&self) -> Option<usize> {
        self.playlist_index.filter(|index| *index < self.playlist.len())
    }

    /// Loads playlist entry `index`.
    pub fn select_track(&mut self, index: usize) -> bool {
        let Some(source) = self.playlist.get(index).cloned() else {
            return false;
        };
        // A queue hop keeps the known timeline bound. Passing 0 told the clock "duration
        // unknown": every seek then clamped to zero and the track could never reach `Ended`, so
        // `media_ended` stopped firing (and `RepeatMode::All` stopped wrapping).
        let duration_ms = self.duration_ms;
        self.set_source(source, duration_ms);
        // `set_source` matched the source back to its first occurrence; a duplicate entry has to
        // take the position that was asked for.
        self.playlist_index = Some(index);
        self.sync_playlist_panel();
        true
    }

    /// Loads the next playlist entry.
    pub fn next_track(&mut self) -> bool {
        if self.playlist.is_empty() {
            return false;
        }
        let next = match self.playlist_index() {
            Some(index) => index + 1,
            None => 0,
        };
        self.select_track(next)
    }

    /// Loads the previous playlist entry.
    pub fn previous_track(&mut self) -> bool {
        let Some(index) = self.playlist_index() else {
            return false;
        };
        if index == 0 {
            return false;
        }
        self.select_track(index - 1)
    }

    /// Attaches a queue panel and fills it with the current model (W7-08).
    ///
    /// Returns whether a panel is attached afterwards; `false` detaches the current one. The four
    /// accessors are `VideoPlayer`'s names and shape, so a host can treat the two players alike.
    pub fn attach_playlist_panel(&mut self, panel: Option<PlaylistPanel>) -> bool {
        self.playlist_panel = panel;
        self.sync_playlist_panel();
        self.playlist_panel.is_some()
    }

    /// The attached queue panel, if any.
    pub fn playlist_panel(&self) -> Option<&PlaylistPanel> {
        self.playlist_panel.as_ref()
    }

    /// The attached queue panel for editing, if any.
    pub fn playlist_panel_mut(&mut self) -> Option<&mut PlaylistPanel> {
        self.playlist_panel.as_mut()
    }

    /// Pushes the model into the attached panel.
    ///
    /// Called from every playlist write, so the panel cannot show a queue the player is not
    /// playing from.
    fn sync_playlist_panel(&mut self) {
        let tracks = self.playlist.clone();
        let current = self.playlist_index();
        if let Some(panel) = self.playlist_panel.as_mut() {
            panel.set_tracks(tracks);
            panel.set_current_index(current);
        }
    }

    /// Sets the chapter markers.
    pub fn set_chapters(&mut self, chapters: Vec<(u64, String)>) {
        self.chapters = chapters;
        self.base.request_redraw();
    }

    /// Returns the chapter markers.
    pub fn chapters(&self) -> &[(u64, String)] {
        &self.chapters
    }

    /// The progress rule's rectangle.
    fn progress_rect(&self) -> Rect {
        let rect = self.geometry();
        let height = dimensions::VIDEO_SEEK_BAR_HEIGHT;
        Rect::new(
            rect.x + MEDIA_PLAYER_PADDING,
            rect.y + rect.height as i32 - height as i32 - MEDIA_PLAYER_PADDING,
            rect.width.saturating_sub((MEDIA_PLAYER_PADDING * 2) as u32),
            height,
        )
    }

    /// The volume rail's rectangle, to the right of the transport buttons.
    fn volume_rect(&self) -> Rect {
        let bar = self.progress_rect();
        // The rail starts 42 px into the rule, so its width is what remains after that offset.
        // `64.min(bar.width)` made the right edge exceed `bar.right()` for every rule narrower
        // than 106 px, painting the rail over the control's edge and its neighbour.
        let width = 64.min(bar.width.saturating_sub(42));
        // When the rule is shorter than the offset itself the rail has no width; placing it at
        // the rule's right edge keeps it inside the control instead of 42 px past it.
        let x = bar.x.saturating_add(42u32.min(bar.width) as i32);
        Rect::new(x, bar.y.saturating_sub(12), width, 6)
    }

    /// The play/pause button, leading the transport row above the progress rule.
    fn play_rect(&self) -> Rect {
        let bar = self.progress_rect();
        let side = 16.min(bar.width);
        Rect::new(bar.x, bar.y.saturating_sub(18), side, side)
    }

    /// The mute button, beside the play button.
    fn mute_rect(&self) -> Rect {
        let bar = self.progress_rect();
        let side = 16.min(bar.width.saturating_sub(20));
        Rect::new(bar.x.saturating_add(20), bar.y.saturating_sub(18), side, side)
    }

    /// The chapter marker under `pos`, with its index.
    fn chapter_at(&self, pos: Point) -> Option<usize> {
        let bar = self.progress_rect();
        // The marker is painted as a notch across the transport rule, so it is only hit there:
        // testing x alone made a press on the volume rail (or the title band) at the notch's
        // column select a chapter instead of the control that is actually drawn there.
        if self.duration_ms == 0 || bar.width == 0 || !bar.contains_point(pos) {
            return None;
        }
        self.chapters.iter().position(|(position, _)| {
            let ratio = (*position as f64 / self.duration_ms as f64).clamp(0.0, 1.0) as f32;
            let x = bar.x + (bar.width as f32 * ratio).round() as i32;
            (pos.x - x).abs() <= 4
        })
    }

    /// Seeks to the ratio under `pos` on the progress rule.
    fn seek_from_point(&mut self, pos: Point) {
        if let Some(position) = self.position_from_point(pos) {
            self.seek_to(position);
        }
    }

    /// Sets the volume from a position on the volume rail.
    fn volume_from_point(&mut self, pos: Point) {
        let rail = self.volume_rect();
        if rail.width == 0 {
            return;
        }
        let ratio = ((pos.x - rail.x) as f32 / rail.width as f32).clamp(0.0, 1.0);
        self.set_volume((ratio * 100.0).round() as u8);
        self.set_muted(false);
    }

    /// Advances playback by `delta_secs`, and reports whether a further frame is owed.
    ///
    /// The answer is *"another frame is owed"*, not *"still running"*: the media's end frame
    /// returns `true` as well, because the pause it observed still has to be painted. Reading this
    /// as "still running" inverts it on exactly the frame that matters.
    ///
    /// # Why this exists (BLUE24 §1: a mechanism with no consumer)
    ///
    /// This control had everything a player needs **except the advancing**: a
    /// `position_ms`, a `Self::progress_ratio`, a `position_changed` signal, a
    /// `play`/`pause`, and a progress rule in `draw` that reads the ratio. What it did
    /// not have was anything that *moved* `position_ms` while `playing` was true — so a
    /// started player painted a bar frozen at zero for ever, and the progress rule was
    /// dead code that happened to be reachable. This is the exact shape BLUE24 §0A.1
    /// measurement 1 recorded one layer up ("the tick has a caller, the caller has
    /// none"); here the position has a *reader* and no writer.
    ///
    /// # Why the delta is seconds and not milliseconds
    ///
    /// [`VideoPlayer`](crate::media_playback::video_player::VideoPlayer) — the
    /// sibling control in this family — already states playback time in seconds, because
    /// that is the unit a media clock is expressed in. Matching it means the two players
    /// cannot disagree about what a "tick" means, and the trait method converts once, at
    /// the boundary where the frame clock's unit (ms) is known. The alternative — an
    /// inherent millisecond tick and a seconds-based trait method — would put a
    /// conversion in the one place both players share, which is how the two drift.
    ///
    /// # Why it stops at the end rather than wrapping
    ///
    /// Reaching the end clears the playing state and emits `position_changed` with the final
    /// position, matching `VideoPlayer::tick`'s behaviour and the single playback-ended
    /// fact a host can act on. Wrapping would need a repeat mode, which this control does
    /// not have — inventing one here would be a second mechanism for a question the
    /// control has not been asked.
    ///
    /// # The arithmetic is the clock's, not this control's
    ///
    /// The advance used to be computed here — `position_ms + advance`, clamped against
    /// `duration_ms` — which is the same calculation [`MediaClock::tick`] performs on the same
    /// timeline this control now shares. Keeping one copy means the end rule, the rate and the clamp
    /// cannot come out different in the two places a caller can observe the position.
    pub fn tick(&mut self, delta_secs: f64) -> bool {
        if !self.is_playing_internal() || !delta_secs.is_finite() || delta_secs <= 0.0 {
            return false;
        }
        let before = self.clock.position();
        let after = self.clock.tick((delta_secs * 1000.0).round().max(0.0) as u32);
        if after != before {
            self.position_changed.emit(self.position_ms());
            self.base.request_redraw();
        }
        if self.clock.state() == rust_widgets::core::PlaybackState::Ended {
            // The end of the media: say so through the one signal that carries "playback state
            // changed". Returning `true` keeps the frame that observed the stop flowing, so the
            // pause is painted in the same frame it happened.
            self.playback_changed.emit(false);
            // A distinct end-of-media fact, so a host that wants to advance its playlist does
            // not have to infer "ended" from `playing == false` (a user pause has the same
            // value). Emitted on the same frame the clock reports `Ended`, once. It is emitted
            // for **every** repeat mode, so a host that wants to own the transition keeps
            // working when a repeat mode is also set (SP-57).
            self.media_ended.emit();
            match self.repeat_mode {
                RepeatMode::Off => {}
                RepeatMode::One => {
                    self.buffering = false;
                    self.seek_to(0);
                    self.play();
                }
                RepeatMode::All => {
                    self.buffering = false;
                    let next = self.playlist_index().map_or(0, |index| index + 1);
                    let wrapped = if next < self.playlist.len() { next } else { 0 };
                    if !self.playlist.is_empty() && self.select_track(wrapped) {
                        self.play();
                    }
                }
            }
            return true;
        }
        true
    }

    fn progress_ratio(&self) -> f32 {
        if self.duration_ms == 0 {
            return 0.0;
        }
        (self.position_ms() as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
    }
}

impl Widget for MediaPlayer {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("media_player")
    }
    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// The player has keyboard handling (space, arrows, mute and fullscreen), so the router must be
    /// able to focus it. Its kind is not in `wants_keyboard_focus`, hence the direct statement.
    fn is_focusable(&self) -> bool {
        true
    }

    fn size_hint(&self) -> rust_widgets::core::Size {
        rust_widgets::core::Size::new(320, 240)
    }

    /// The frame clock's entry point; see [`MediaPlayer::tick`] for the unit and the stop rule.
    fn tick(&mut self, delta_ms: u32) -> bool {
        MediaPlayer::tick(self, f64::from(delta_ms) / 1000.0)
    }

    /// A playing player is the one thing about it that changes without an event.
    ///
    /// This is what makes [`rust_widgets::drive_frame`] keep asking for frames: a paused player
    /// answers `false` and costs a still frame nothing (BLUE24 §1 criterion 2).
    fn is_animating(&self) -> bool {
        self.is_playing_internal()
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why this is explicit
    ///
    /// `connect_event` validates a name against the capability table and registers a hub slot; only
    /// `event_signal_dyn` joins that name to the signal the control actually **emits**. Without an
    /// arm a published name is valid and inert, which is the silent failure
    /// `tools/check_event_signal_dyn.sh` exists to make impossible: the arm set is compared against
    /// the capability's published names, so the two cannot drift.
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "playback_changed" => {
                Some(EventSignalRef::mapped("playback_changed", &self.playback_changed, |v| {
                    CapabilityValue::Bool(*v)
                }))
            }
            "position_changed" => {
                Some(EventSignalRef::mapped("position_changed", &self.position_changed, |v| {
                    CapabilityValue::UInt(*v)
                }))
            }
            "volume_changed" => {
                Some(EventSignalRef::mapped("volume_changed", &self.volume_changed, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "source_changed" => {
                Some(EventSignalRef::mapped("source_changed", &self.source_changed, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "fullscreen_requested" => Some(EventSignalRef::mapped(
                "fullscreen_requested",
                &self.fullscreen_requested,
                |v| rust_widgets::widget::capability::CapabilityValue::Bool(*v),
            )),
            "media_ended" => Some(EventSignalRef::unit("media_ended", &self.media_ended)),
            "chapter_selected" => {
                Some(EventSignalRef::mapped("chapter_selected", &self.chapter_selected, |v| {
                    rust_widgets::widget::capability::CapabilityValue::UInt(*v as u64)
                }))
            }
            "seek_preview" => {
                Some(EventSignalRef::mapped("seek_preview", &self.seek_preview, |v| {
                    // The declared shape is `OptionalScalar` of `UInt`, so a hovered position
                    // arrives as its millisecond count and "no preview" arrives as `Null`.
                    match v {
                        Some(position) => CapabilityValue::UInt(*position),
                        None => CapabilityValue::Null,
                    }
                }))
            }
            _ => None,
        }
    }
}

/// `MediaPlayer`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before. `MediaPlayer` reports
/// `WidgetKind::VideoPlayer`, the same media bucket `VideoPlayer` reports, so the
/// accessibility role says what the control is; dispatching on the concrete type here is
/// what keeps the two property contracts separate (W5-13).
impl WidgetProperties for MediaPlayer {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "source" => match self.source() {
                Some(source) => Ok(CapabilityValue::String(source.to_string())),
                None => Ok(CapabilityValue::Null),
            },
            "playing" => Ok(CapabilityValue::Bool(self.is_playing())),
            "duration_ms" => Ok(CapabilityValue::UInt(self.duration_ms())),
            "position_ms" => Ok(CapabilityValue::UInt(self.position_ms())),
            "volume" => Ok(CapabilityValue::UInt(self.volume() as u64)),
            "muted" => Ok(CapabilityValue::Bool(self.muted())),
            "fullscreen" => Ok(CapabilityValue::Bool(self.fullscreen())),
            "playlist_index" => match self.playlist_index() {
                Some(index) => Ok(CapabilityValue::UInt(index as u64)),
                None => Ok(CapabilityValue::Null),
            },
            "track_count" => Ok(CapabilityValue::UInt(self.playlist.len() as u64)),
            "playback_rate" => Ok(CapabilityValue::Float(self.playback_rate() as f64)),
            "repeat_mode" => Ok(CapabilityValue::String(self.repeat_mode().token().to_string())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "source" => match value {
                CapabilityValue::Null => {
                    self.clear_source();
                    Ok(())
                }
                other => {
                    let source = expect_string(other)?;
                    let duration = self.duration_ms();
                    self.set_source(source, duration);
                    Ok(())
                }
            },
            "playing" => {
                if expect_bool(value)? {
                    let _ = self.play();
                } else {
                    self.pause();
                }
                Ok(())
            }
            "duration_ms" => Err(CapabilityAccessError::ReadOnlyProperty),
            "position_ms" => {
                self.seek_to(expect_usize(value)? as u64);
                Ok(())
            }
            "volume" => {
                self.set_volume(expect_u8_saturating(value)?);
                Ok(())
            }
            "muted" => {
                self.set_muted(expect_bool(value)?);
                Ok(())
            }
            "fullscreen" => {
                self.set_fullscreen(expect_bool(value)?);
                Ok(())
            }
            "playlist_index" => match value {
                CapabilityValue::UInt(index) => {
                    let index =
                        usize::try_from(index).map_err(|_| CapabilityAccessError::OutOfRange)?;
                    if self.select_track(index) {
                        Ok(())
                    } else {
                        Err(CapabilityAccessError::OutOfRange)
                    }
                }
                CapabilityValue::Null => {
                    self.playlist_index = None;
                    Ok(())
                }
                _ => Err(CapabilityAccessError::TypeMismatch),
            },
            "track_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            "playback_rate" => {
                self.set_playback_rate(expect_f32(value)?);
                Ok(())
            }
            "repeat_mode" => {
                let token = expect_string(value)?;
                let mode =
                    RepeatMode::from_token(&token).ok_or(CapabilityAccessError::TypeMismatch)?;
                self.set_repeat_mode(mode);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "source",
            "playing",
            "duration_ms",
            "position_ms",
            "volume",
            "muted",
            "fullscreen",
            "playlist_index",
            "track_count",
            "playback_rate",
            "repeat_mode",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `media_player` publishes.
    ///
    /// `clear_source`, `play` and `pause` are payload-free transport actions that
    /// flip state the control already owns, so a bare invocation performs them.
    /// `play` reports whether it could start: with no source loaded it returns
    /// `false`, and reporting success for playback that did not begin is exactly the
    /// silent-success failure this contract exists to prevent, so that case is
    /// [`CapabilityAccessError::OutOfRange`] — the same "argument missing" answer the
    /// index-addressed commands elsewhere in the crate give. `seek_to` needs the
    /// target position and is answered through the property route for the same reason.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear_source" => {
                self.clear_source();
                Ok(())
            }
            "play" => {
                if self.play() {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            "pause" => {
                self.pause();
                Ok(())
            }
            "seek_to" | "set_source" | "set_volume" => Err(CapabilityAccessError::OutOfRange),
            "next_track" => {
                if self.next_track() {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            "previous_track" => {
                if self.previous_track() {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            _ => Err(CapabilityAccessError::UnknownCommand),
        }
    }
}

impl MediaPlayer {
    /// Resolves a primary press at `pos` against the transport buttons and the two rails.
    fn press_at(&mut self, pos: Point) {
        if self.play_rect().contains_point(pos) {
            let _ = self.toggle_playback();
            return;
        }
        if self.mute_rect().contains_point(pos) {
            self.toggle_mute();
            return;
        }
        if let Some(index) = self.chapter_at(pos) {
            if let Some((position, _)) = self.chapters.get(index) {
                let position = *position;
                self.seek_to(position);
                self.chapter_selected.emit(index);
            }
            return;
        }
        let volume_rail = self.volume_rect();
        if volume_rail.contains_point(pos) {
            self.adjusting_volume = true;
            self.volume_from_point(pos);
            return;
        }
        let bar_rect = self.progress_rect();
        if bar_rect.contains_point(pos) {
            self.scrubbing = true;
            self.seek_from_point(pos);
        }
    }

    /// Follows a pointer drag on the progress bar or the volume rail.
    fn drag_to(&mut self, pos: Point) {
        if self.scrubbing {
            self.seek_from_point(pos);
        } else if self.adjusting_volume {
            self.volume_from_point(pos);
        }
    }

    /// Ends the slider latches, committing the last pointer sample.
    fn end_drag(&mut self) {
        self.scrubbing = false;
        self.adjusting_volume = false;
    }
}

impl EventHandler for MediaPlayer {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }

        match event {
            Event::KeyPress { key, modifiers: _ } if self.base.focus_reason().is_some() => {
                match *key {
                    key_codes::SPACE => {
                        let _ = self.toggle_playback();
                    }
                    key_codes::LEFT => self.seek_by(-5000),
                    key_codes::RIGHT => self.seek_by(5000),
                    key_codes::UP => self.set_volume(self.volume.saturating_add(5).min(100)),
                    key_codes::DOWN => self.set_volume(self.volume.saturating_sub(5)),
                    77 | 109 => self.toggle_mute(),
                    70 | 102 => self.toggle_fullscreen(),
                    // Brackets step the rate by a quarter, the convention a media player uses.
                    91 | 219 => self.set_playback_rate(self.playback_rate() - 0.25),
                    93 | 221 => self.set_playback_rate(self.playback_rate() + 0.25),
                    // Unknown key; ignore
                    _ => {}
                }
            }
            Event::MousePress { pos, button: 1, .. } => self.press_at(*pos),
            Event::MouseMove { pos } => {
                if self.scrubbing || self.adjusting_volume {
                    self.drag_to(*pos);
                } else {
                    let preview = if self.progress_rect().contains_point(*pos) {
                        self.position_from_point(*pos)
                    } else {
                        None
                    };
                    self.update_seek_preview(preview);
                }
            }
            Event::MouseRelease { .. } => self.end_drag(),
            Event::MouseLeave { .. } => {
                self.end_drag();
                self.update_seek_preview(None);
            }
            // Focus can move mid-drag; without this the drag latches stayed set and the next
            // pointer move moved the timeline nobody was holding.
            Event::FocusLost => self.end_drag(),
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => self.press_at(*pos),
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => self.drag_to(*pos),
            #[cfg(feature = "touch")]
            Event::TouchEnd { pos, .. } => {
                self.drag_to(*pos);
                self.end_drag();
            }
            #[cfg(feature = "touch")]
            event if rust_widgets::event::translator::is_touch_cancel(event) => {
                self.end_drag();
                self.update_seek_preview(None);
            }
            // Other events are not relevant for this widget
            _ => {}
        }
    }
}

impl Draw for MediaPlayer {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        // # Why this control reads the theme at all, given the `video-surface` exemption
        //
        // The exemption in `tools/control_color_exemptions.txt` covers a **decoded frame** — the
        // picture a player shows. This control paints no picture: it paints a title line, a status
        // line and a transport rule, which is **chrome**. So the exemption does not apply to the six
        // literals that were here, and they are why `audit_appearance.py` counted this file among the
        // Draw files that read no style at all.
        //
        // Precedence mirrors every other panel in the crate: an explicit style, then the active
        // theme's roles, then the literal as the last resort for a build with no theme.
        let themed = rust_widgets::style::palette_shared().map(|colors| {
            (
                colors.surface_container,
                colors.outline_variant,
                colors.foreground,
                colors.secondary,
                colors.primary,
            )
        });
        let (surface, divider, ink, muted, accent) = themed.unwrap_or((
            Color::rgb(24, 28, 36),
            Color::rgb(72, 84, 102),
            Color::rgb(232, 237, 245),
            Color::rgb(190, 202, 220),
            Color::rgb(107, 171, 248),
        ));
        let style = self.base.style();
        let surface = style.background_color.unwrap_or(surface);
        let divider = style.border_color.unwrap_or(divider);
        let ink = style.text_color.unwrap_or(ink);

        context.face_with_gradient_corners(
            rect,
            surface,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        // Rounded to the face's radius: a square outline left the four corners unpainted.
        rust_widgets::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            divider,
            1,
        );

        // ── Picture ──
        //
        // Drawn over the status chrome, letterboxed inside the room between the two text lines
        // and the transport rule. A player with no frame keeps the status-only view it has
        // always had.
        if let Some(frame) = self.frame.as_ref() {
            let top = rect.y + MEDIA_PLAYER_PADDING + 36;
            let bottom = self.progress_rect().y - 6;
            if bottom > top {
                let area = Rect::new(
                    rect.x + MEDIA_PLAYER_PADDING,
                    top,
                    rect.width.saturating_sub((MEDIA_PLAYER_PADDING * 2) as u32),
                    (bottom - top) as u32,
                );
                let scale = (area.width as f32 / frame.width() as f32)
                    .min(area.height as f32 / frame.height() as f32);
                let width = (frame.width() as f32 * scale).round().max(1.0) as u32;
                let height = (frame.height() as f32 * scale).round().max(1.0) as u32;
                let x = area.x + (area.width as i32 - width as i32) / 2;
                let y = area.y + (area.height as i32 - height as i32) / 2;
                // The frame is letterboxed into the display area, so its own size is the source
                // extent, not the destination.
                context.draw_image_scaled(
                    x,
                    y,
                    width,
                    height,
                    frame.width(),
                    frame.height(),
                    frame.pixels(),
                );
            }
        }

        let title = self.title_cache.as_str();
        let state = if self.is_playing_internal() { "Playing" } else { "Paused" };
        let fs = if self.fullscreen { "Fullscreen" } else { "Window" };
        // The status line is rebuilt only when one of the fields it names moves. It was rebuilt
        // every frame — two `write!` calls and a `String` that never changed between them
        // (SP-P66).
        let status_key =
            (self.is_playing_internal(), self.muted, self.volume, self.fullscreen, self.buffering);
        if self.status_key != Some(status_key) {
            self.status_key = Some(status_key);
            self.status_cache.clear();
            let _ = write!(self.status_cache, "{state} | ");
            if self.muted {
                self.status_cache.push_str("Muted");
            } else {
                let _ = write!(self.status_cache, "Vol {}", self.volume);
            }
            let _ = write!(self.status_cache, " | {fs}");
            if self.buffering {
                self.status_cache.push_str(" | Buffering");
            }
        }
        let status = self.status_cache.as_str();

        // Both lines are fitted to the control's width. The title comes from a file name,
        // which has no length limit, and the status line is three joined words; neither was
        // bounded, so a long file name simply kept going past the player's right edge. Both
        // share the one padding constant with the transport rule below them.
        // The title and status lines take the **effective font** — the resolved theme/caller font —
        // so the theme body font and the user's text scale reach them (D09-STYLE-01).
        let font = effective_font(style);
        context.draw_text_fitted_ellipsis(
            Rect::new(
                rect.x + MEDIA_PLAYER_PADDING,
                rect.y + MEDIA_PLAYER_PADDING / 2,
                rect.width.saturating_sub((MEDIA_PLAYER_PADDING * 2) as u32),
                16,
            ),
            title,
            font,
            ink,
            HorizontalAlignment::Left,
        );
        context.draw_text_fitted_ellipsis(
            Rect::new(
                rect.x + MEDIA_PLAYER_PADDING,
                rect.y + MEDIA_PLAYER_PADDING / 2 + 18,
                rect.width.saturating_sub((MEDIA_PLAYER_PADDING * 2) as u32),
                16,
            ),
            status,
            font,
            muted,
            HorizontalAlignment::Left,
        );

        // The transport rule is pinned to the surface's bottom edge by the player's own
        // thickness rather than the literal `- 18`, which described one font size's layout:
        // the rule's offset from the bottom is its height plus the same 10 px margin the
        // labels above use, so the three stay in step when the surface changes size.
        let bar_height = dimensions::VIDEO_SEEK_BAR_HEIGHT;
        let bar_rect = Rect::new(
            rect.x + MEDIA_PLAYER_PADDING,
            rect.y + rect.height as i32 - bar_height as i32 - MEDIA_PLAYER_PADDING,
            rect.width.saturating_sub((MEDIA_PLAYER_PADDING * 2) as u32),
            bar_height,
        );
        // The track is a *derivative* of the surface rather than a fourth independent colour: it must
        // read as a recess in whatever the panel is, and stay there when the palette moves.
        context.fill_rect(bar_rect, surface.blend(&ink, 0.14));
        // Buffered ranges sit between the empty track and the played fill, so a reader can see
        // what is available without confusing it with what has been watched (SP-106).
        if self.duration_ms > 0 {
            let buffered = surface.blend(&ink, 0.28);
            for (start, end) in &self.buffer_ranges {
                let start = (*start).min(self.duration_ms);
                let end = (*end).min(self.duration_ms);
                if end <= start {
                    continue;
                }
                let x0 = bar_rect.x
                    + (bar_rect.width as f64 * start as f64 / self.duration_ms as f64) as i32;
                let x1 = bar_rect.x
                    + (bar_rect.width as f64 * end as f64 / self.duration_ms as f64) as i32;
                context.fill_rect(
                    Rect::new(x0, bar_rect.y, (x1 - x0).max(1) as u32, bar_rect.height),
                    buffered,
                );
            }
        }
        let fill_w = ((bar_rect.width as f32) * self.progress_ratio()) as u32;
        if fill_w > 0 {
            // The progress fill is a **value indicator**, so it is the accent — exactly as a
            // slider's fill and a progress bar's are — rather than a fixed blue.
            context.fill_rect(Rect::new(bar_rect.x, bar_rect.y, fill_w, bar_rect.height), accent);
        }
        // A seek preview is painted only while something is listening to the preview signal, so
        // an unwired player keeps its historical appearance (SP-106).
        if self.seek_preview.slot_count() > 0 {
            if let Some(position) = self.seek_preview_ms {
                let ratio = (position as f64 / self.duration_ms.max(1) as f64).clamp(0.0, 1.0);
                let x = bar_rect.x + (bar_rect.width as f64 * ratio) as i32;
                context.draw_line_stroke(
                    Point::new(x, bar_rect.y - 4),
                    Point::new(x, bar_rect.y + bar_rect.height as i32 + 4),
                    accent,
                    1,
                );
                let band = Rect::new((x - 24).max(bar_rect.x), bar_rect.y - 20, 48, 12);
                context.draw_text_fitted_ellipsis(
                    band,
                    &Self::format_time(position),
                    font,
                    accent,
                    HorizontalAlignment::Center,
                );
            }
        }
        // Chapter markers: a thin notch at each chapter's position, so the structure of the
        // media is readable from the transport rule without opening a menu.
        if self.duration_ms > 0 {
            for (position, _) in &self.chapters {
                let ratio = (*position as f64 / self.duration_ms as f64).clamp(0.0, 1.0) as f32;
                let x = bar_rect.x + (bar_rect.width as f32 * ratio).round() as i32;
                context.fill_rect(Rect::new(x, bar_rect.y, 1, bar_rect.height), ink);
            }
        }

        // The volume rail sits just above the transport rule, showing the level the pointer or
        // the arrow keys have chosen.
        let volume_rail = self.volume_rect();
        context.fill_rect(volume_rail, surface.blend(&ink, 0.14));
        let volume_w = if self.muted {
            0
        } else {
            ((volume_rail.width as f32) * (f32::from(self.volume) / 100.0)).round() as u32
        };
        if volume_w > 0 {
            context.fill_rect(
                Rect::new(volume_rail.x, volume_rail.y, volume_w, volume_rail.height),
                accent,
            );
        }
        // The time readout is opt-in so the historical view is unchanged. Right-aligned on the
        // row above the transport rule, away from the loading text on the left (SP-106).
        if self.show_time_readout {
            // Rebuilt only at a second boundary: `format_time` has one-second resolution, so the
            // text is identical for every frame inside one second (SPX-X11).
            let readout_key = (self.position_ms() / 1000, self.duration_ms);
            if self.readout_key != Some(readout_key) {
                self.readout_key = Some(readout_key);
                self.readout_cache.clear();
                let _ = write!(
                    self.readout_cache,
                    "{} / {}",
                    Self::format_time(self.position_ms()),
                    Self::format_time(self.duration_ms)
                );
            }
            let band = Rect::new(
                (bar_rect.x + bar_rect.width as i32 - 96).max(bar_rect.x),
                bar_rect.y - 22,
                96.min(bar_rect.width),
                16,
            );
            context.draw_text_fitted_ellipsis(
                band,
                &self.readout_cache,
                font,
                muted,
                HorizontalAlignment::Right,
            );
        }
        // An active subtitle is painted over the picture area, centred above the transport rule.
        if let Some(subtitle) = self.active_subtitle() {
            let band = Rect::new(bar_rect.x, bar_rect.y - 38, bar_rect.width, 16);
            context.draw_text_fitted_ellipsis(
                band,
                subtitle,
                font,
                ink,
                HorizontalAlignment::Center,
            );
        }
        // The rate is shown only when it is not real time, so the ordinary view stays uncluttered.
        // The label is derived from the clock at paint time, so it cannot go stale behind a write
        // through `clock_mut()`.
        let rate = self.playback_rate();
        if (rate - 1.0).abs() > f32::EPSILON {
            let rate_key = rate.to_bits();
            if self.rate_text_key != Some(rate_key) {
                self.rate_text_key = Some(rate_key);
                self.rate_text_cache.clear();
                let _ = write!(self.rate_text_cache, "{rate:.2}x");
            }
            context.draw_text(
                Point::new(volume_rail.x + volume_rail.width as i32 + 6, volume_rail.y - 2),
                &self.rate_text_cache,
                font,
                muted,
                HorizontalAlignment::Left,
            );
        }

        // A loading state the host has reported. It is drawn over the picture area and on the
        // transport rule, so "waiting for data" is distinguishable from "paused" (SP-58).
        if self.buffering {
            let area = Rect::new(bar_rect.x, bar_rect.y - 22, bar_rect.width, 16);
            context.draw_text_fitted_ellipsis(
                area,
                "Loading…",
                font,
                accent,
                HorizontalAlignment::Left,
            );
        }

        // ── Transport buttons ──
        //
        // Dedicated hit regions rather than "a press anywhere that is not a rail toggles
        // playback". The old rule made every stray click on the panel start or stop the media.
        let play = self.play_rect();
        if play.width > 0 {
            let icon = if self.is_playing_internal() { IconName::Pause } else { IconName::Play };
            rust_widgets::widget::draw_icon_centered(
                context,
                play,
                play.width.min(play.height),
                ink,
                icon,
            );
        }
        let mute = self.mute_rect();
        if mute.width > 0 {
            let icon = if self.muted { IconName::VolumeOff } else { IconName::VolumeUp };
            rust_widgets::widget::draw_icon_centered(
                context,
                mute,
                mute.width.min(mute.height),
                muted,
                icon,
            );
        }
        self.base.paint_hover_wash(context, rect);
        // Tab focus must be visible on the player as on every other control (W5-38).
        let radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, rect, radius);
        crate::veil_if_disabled(&self.base, context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A hostile frame size must be refused, not overflow the length check.
    ///
    /// `MediaFrame::new` used to multiply `width * height * 4` in `usize` *before*
    /// validating, so `new(1 << 31, 1 << 31, small_buffer)` panicked in debug and
    /// wrapped to zero in release, admitting a frame whose dimensions no buffer could
    /// satisfy. The constructor now rejects impossible sizes first.
    #[test]
    fn media_frame_rejects_zero_and_oversized_dimensions() {
        assert!(MediaFrame::new(0, 1, vec![0; 4]).is_none());
        assert!(MediaFrame::new(1, 0, vec![0; 4]).is_none());
        assert!(MediaFrame::from_shared(0, 0, Arc::new(vec![0; 4])).is_none());

        // Overflowing products and dimensions above the documented cap are both
        // refused without a panic or an allocation.
        assert!(MediaFrame::new(1 << 31, 1 << 31, vec![0; 4]).is_none());
        assert!(MediaFrame::new(u32::MAX, u32::MAX, vec![0; 4]).is_none());
        assert!(MediaFrame::new(MAX_MEDIA_FRAME_DIMENSION + 1, 1, vec![0; 4]).is_none());
        assert!(MediaFrame::from_shared(1 << 31, 1 << 31, Arc::new(vec![0; 4])).is_none());
    }

    #[test]
    fn media_frame_accepts_exact_and_larger_buffers() {
        let frame = MediaFrame::new(2, 2, vec![7; 2 * 2 * 4]).expect("exact buffer is valid");
        assert_eq!((frame.width(), frame.height()), (2, 2));
        assert_eq!(frame.pixels().len(), 16);

        let shared = Arc::new(vec![0; 3 * 4 + 8]);
        assert!(MediaFrame::from_shared(3, 1, shared).is_some());
        assert!(MediaFrame::new(3, 1, vec![0; 11]).is_none(), "a short buffer is refused");
    }

    /// The player reports the media kind, so its accessibility role is `media` rather than the
    /// engine's `external` bucket (W5-13).
    #[test]
    fn the_player_reports_the_media_kind() {
        let player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        assert_eq!(player.kind(), WidgetKind::VideoPlayer);
    }

    /// The rate is the clock's, so a write through `clock_mut` cannot leave it stale.
    ///
    /// `playback_rate` used to answer a cached `f32` that only `set_playback_rate` updated: a host
    /// that reached the rate through the documented `clock_mut()` accessor got a player whose
    /// accessor (and painted rate label) disagreed with the clock driving the timeline.
    #[test]
    fn the_rate_reads_the_clock_directly() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        assert!((player.playback_rate() - 1.0).abs() < f32::EPSILON);

        player.clock_mut().set_rate(2.0);
        assert!((player.playback_rate() - 2.0).abs() < f32::EPSILON, "a direct write is reflected");

        player.set_playback_rate(0.5);
        assert!((player.playback_rate() - 0.5).abs() < f32::EPSILON);
        assert!(
            (player.clock().rate() - 0.5).abs() < f64::EPSILON,
            "`set_playback_rate` drives the same clock"
        );
    }

    /// The panel's surface follows the appearance instead of a fixed dark blue.
    ///
    /// # The defect this pins
    ///
    /// Every colour in `draw` was a literal — a `rgb(24,28,36)` panel, a `rgb(72,84,102)` frame,
    /// two inks, a `rgb(62,73,90)` track and a `rgb(107,171,248)` progress fill. The control paints
    /// **chrome** (a title line, a status line and a transport rule), not a decoded frame, so the
    /// `video-surface` exemption does not cover any of them: a light build got a dark panel that no
    /// theme could reach, and the progress fill was a fixed blue rather than the accent.
    ///
    /// The sample point is on the panel **below the two label lines and left of the transport rule's
    /// start**, so the pixel it reads is the surface and nothing else.
    #[test]
    #[cfg(all(device_profile, feature = "desktop"))]
    fn the_panel_surface_follows_the_appearance() {
        let _guard = rust_widgets::style::theme_test_guard();
        rust_widgets::widget::census::install_preset_appearances();

        let surface_pixel = |appearance| -> (u8, u8, u8) {
            rust_widgets::theme::global_theme_manager().set_appearance(appearance);
            let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
            rust_widgets::theme::apply_theme_to_widget(&mut player);
            let svg = rust_widgets::widget::svg::render_widget_to_svg(
                &mut player,
                Rect::new(0, 0, 320, 200),
            );
            // The panel is the **first coloured** `<rect>`: the renderer emits its own backdrop first
            // (the same colour in both appearances), then the control paints its surface over it.
            // Taking the *last* match was tried and rejected by measurement — it lands on the
            // transport track, which is a derived colour in both renders and so made the assertion
            // pass with the panel restored to the literal.
            let mut fills: Vec<(u8, u8, u8)> = Vec::new();
            for element in svg.split("/>") {
                let Some(open) = element.find("<rect ") else {
                    continue;
                };
                let element = &element[open + "<rect ".len()..];
                let Some(from) = element.find("fill=\"rgba(") else {
                    continue;
                };
                let from = from + "fill=\"rgba(".len();
                let Some(to) = element[from..].find(')') else {
                    continue;
                };
                let mut parts = element[from..from + to].split(',');
                let r: u8 = parts.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                let g: u8 = parts.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                let b: u8 = parts.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                fills.push((r, g, b));
            }
            assert!(fills.len() > 1, "the player paints a surface over the backdrop");
            fills[1]
        };

        let dark = surface_pixel(rust_widgets::theme::AppearanceMode::Dark);
        let light = surface_pixel(rust_widgets::theme::AppearanceMode::Light);
        assert_ne!(dark, light, "the panel surface must follow the appearance; both were {dark:?}");
        assert_ne!(dark, (24, 28, 36), "the surface must not be the fixed dark blue");
    }

    #[test]
    fn source_set_resets_position_and_state() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("/tmp/video.mp4", 120_000);

        assert_eq!(player.source(), Some("/tmp/video.mp4"));
        assert_eq!(player.duration_ms(), 120_000);
        assert_eq!(player.position_ms(), 0);
        assert!(!player.is_playing());
    }

    #[test]
    fn narrow_progress_bar_does_not_divide_by_zero() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 10, 80));
        player.set_source("/tmp/video.mp4", 120_000);
        player.handle_event(&Event::MousePress { pos: Point::new(5, 62), button: 1, modifiers: 0 });
        assert_eq!(player.position_ms(), 0);
    }

    #[test]
    fn playback_and_seek_update_state() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("demo.mp3", 10_000);

        assert!(player.play());
        assert!(player.is_playing());

        player.seek_by(2500);
        assert_eq!(player.position_ms(), 2500);

        player.seek_by(-5000);
        assert_eq!(player.position_ms(), 0);

        player.pause();
        assert!(!player.is_playing());
    }

    /// A playing player advances with the frame clock, and a paused one does not.
    ///
    /// # The defect this pins
    ///
    /// Before `tick` existed, `play()` set `playing = true` and **nothing ever moved
    /// `position_ms`**: the control had a position field, a progress ratio and a progress
    /// rule in `draw`, all of them readable and none of them written. A started player
    /// painted a bar frozen at zero for ever. This asserts the writer exists.
    #[test]
    fn a_playing_player_advances_with_the_frame_clock() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("demo.mp3", 10_000);

        // Paused: a frame costs nothing, which is what keeps a still window free (BLUE24 §1
        // criterion 2).
        assert!(!player.tick(0.016), "a paused player does not advance");
        assert_eq!(player.position_ms(), 0);

        assert!(player.play());
        assert!(player.tick(0.5), "a playing player reports that it is still running");
        assert_eq!(player.position_ms(), 500, "half a second of media time passed");
        assert!(player.is_animating(), "and it answers the frame loop's question");

        // Pausing stops the clock at the position it reached, rather than resetting it.
        player.pause();
        assert!(!player.tick(0.5));
        assert_eq!(player.position_ms(), 500);
        assert!(!player.is_animating());
    }

    /// Reaching the end stops playback and clamps at the duration.
    ///
    /// The alternative readings are both wrong in ways a user would notice: wrapping needs
    /// a repeat mode this control does not have, and overshooting the duration would make
    /// [`MediaPlayer::progress_ratio`] exceed `1.0` on the frame the media ends.
    #[test]
    fn playback_stops_at_the_end_and_clamps() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("short.mp3", 1_000);
        assert!(player.play());

        // A single long frame overshoots; the position must clamp, not run past the end.
        assert!(player.tick(5.0), "the frame that observes the stop keeps flowing");
        assert_eq!(player.position_ms(), 1_000, "the position clamps at the duration");
        assert!(!player.is_playing(), "and playback has stopped");
        assert!((player.progress_ratio() - 1.0).abs() < 1e-6, "a finished player is full");
        assert!(!player.is_animating(), "so the frame loop can go back to sleep");

        // A degenerate frame (no media, or a non-finite delta) must not advance or panic.
        let mut idle = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        assert!(!idle.tick(0.016), "a player with no source does not advance");
        idle.set_source("x.mp3", 5_000);
        assert!(idle.play());
        assert!(!idle.tick(f64::NAN), "a non-finite delta advances nothing");
        assert_eq!(idle.position_ms(), 0, "rather than poisoning the position");
    }

    #[test]
    fn signals_emit_on_state_changes() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("demo.mp4", 20_000);

        let playback = Arc::new(Mutex::new(Vec::<bool>::new()));
        let playback_sink = playback.clone();
        player.playback_changed.connect(move |state| {
            if let Ok(mut guard) = playback_sink.lock() {
                guard.push(*state);
            }
        });

        let volume = Arc::new(Mutex::new(Vec::<u8>::new()));
        let volume_sink = volume.clone();
        player.volume_changed.connect(move |value| {
            if let Ok(mut guard) = volume_sink.lock() {
                guard.push(*value);
            }
        });

        let _ = player.play();
        player.set_volume(65);
        player.pause();

        let playback_events = playback.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(playback_events, vec![true, false]);

        let volume_events = volume.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(volume_events, vec![65]);
    }

    /// The playlist is navigable and the end of the media is its own signal.
    #[test]
    fn playlist_navigation_and_end_signal() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_playlist(vec!["a.mp3".to_string(), "b.mp3".to_string()]);
        assert_eq!(player.playlist_index(), None);
        assert!(player.next_track());
        assert_eq!(player.source(), Some("a.mp3"));
        assert_eq!(player.playlist_index(), Some(0));
        assert!(player.next_track());
        assert_eq!(player.source(), Some("b.mp3"));
        assert!(!player.next_track(), "past the last entry");
        assert!(player.previous_track());
        assert_eq!(player.playlist_index(), Some(0));

        // The end-of-media signal is distinct from a pause: `playback_changed` carries both.
        let ended = player.media_ended.clone();
        let count = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let sink = std::sync::Arc::clone(&count);
        ended.connect(move || *sink.lock().unwrap() += 1);
        player.set_source("short.mp3", 1_000);
        assert!(player.play());
        assert!(player.tick(5.0));
        assert_eq!(*count.lock().unwrap(), 1);
        assert!(player.event_signal_dyn("media_ended").is_some());
    }

    /// Chapter markers are clickable and report their index.
    #[test]
    fn a_chapter_marker_seeks_and_reports_its_index() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("movie.mp4", 100_000);
        player.set_chapters(vec![(50_000, "Middle".to_string())]);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
        let sink = std::sync::Arc::clone(&seen);
        player.chapter_selected.connect(move |index| sink.lock().unwrap().push(*index));

        let bar = player.progress_rect();
        let x = bar.x + bar.width as i32 / 2;
        player.handle_event(&Event::mouse_press(x, bar.y + 1, 1));
        assert_eq!(*seen.lock().unwrap(), vec![0]);
        assert_eq!(player.position_ms(), 50_000);
    }

    /// Touch presses activate the buttons and drag the progress rail like the mouse path.
    #[cfg(feature = "touch")]
    #[test]
    fn touch_presses_and_scrub_match_the_mouse_path() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("clip.mp4", 10_000);
        let play = player.play_rect();
        player.handle_event(&Event::TouchBegin {
            pos: Point::new(play.x + 2, play.y + 2),
            touch_id: 1,
        });
        assert!(player.is_playing(), "a touch on play starts playback");

        let bar = player.progress_rect();
        player.handle_event(&Event::TouchBegin {
            pos: Point::new(bar.x + 2, bar.y + 1),
            touch_id: 2,
        });
        assert!(player.scrubbing);
        player.handle_event(&Event::TouchMove {
            pos: Point::new(bar.x + bar.width as i32 / 2, bar.y + 1),
            touch_id: 2,
        });
        assert!(player.position_ms() >= 4_000, "the touch drag seeks the timeline");
        player.handle_event(&Event::TouchEnd {
            pos: Point::new(bar.x + bar.width as i32 / 2, bar.y + 1),
            touch_id: 2,
        });
        assert!(!player.scrubbing, "lift-off clears the scrub latch");
    }

    /// The mute button has a hit region of its own; a blank panel press no longer toggles play.
    #[test]
    fn the_mute_button_toggles_and_blank_clicks_do_not_play() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("clip.mp4", 10_000);
        let mute = player.mute_rect();
        player.handle_event(&Event::mouse_press(mute.x + 2, mute.y + 2, 1));
        assert!(player.muted());

        // A press on the empty panel (the centre of the title band) does nothing.
        assert!(!player.is_playing());
        player.handle_event(&Event::mouse_press(160, 8, 1));
        assert!(!player.is_playing(), "a stray click must not start playback");
    }

    #[test]
    fn new_creates_default_state() {
        let player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        assert_eq!(player.source(), None);
        assert!(!player.is_playing());
        assert_eq!(player.duration_ms(), 0);
        assert_eq!(player.position_ms(), 0);
        assert_eq!(player.volume(), 80);
        assert!(!player.muted());
        assert!(!player.fullscreen());
    }

    #[test]
    fn play_without_source_returns_false() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        assert!(!player.play());
        assert!(!player.is_playing());
    }

    #[test]
    fn toggle_playback_both_directions() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        player.set_source("clip.mp4", 30_000);

        // Toggle on
        assert!(player.toggle_playback());
        assert!(player.is_playing());

        // Toggle off
        assert!(player.toggle_playback());
        assert!(!player.is_playing());
    }

    #[test]
    fn clear_source_removes_source_and_resets_state() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        player.set_source("video.mp4", 60_000);
        player.seek_to(15_000);
        let _ = player.play();

        player.clear_source();
        assert_eq!(player.source(), None);
        assert_eq!(player.duration_ms(), 0);
        assert_eq!(player.position_ms(), 0);
        assert!(!player.is_playing());
    }

    #[test]
    fn volume_clamp_upper_bound() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        player.set_volume(200);
        assert_eq!(player.volume(), 100);
    }

    #[test]
    fn volume_guard_no_op() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        player.set_volume(80);
        // Second call with same value should not emit
        let emitted = Arc::new(Mutex::new(Vec::<u8>::new()));
        let sink = emitted.clone();
        player.volume_changed.connect(move |v| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*v);
            }
        });
        player.set_volume(80);
        let got = emitted.lock().ok().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(got.len(), 0);
    }

    #[test]
    fn mute_get_set_and_toggle() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        assert!(!player.muted());

        player.set_muted(true);
        assert!(player.muted());

        player.toggle_mute();
        assert!(!player.muted());

        // Guard: same value no-op
        player.set_muted(false);
        assert!(!player.muted());
    }

    #[test]
    fn seek_to_clamps_to_duration() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        player.set_source("track.mp3", 10_000);

        player.seek_to(20_000);
        assert_eq!(player.position_ms(), 10_000);
    }

    #[test]
    fn seek_by_handles_negative_overshoot() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        player.set_source("track.mp3", 10_000);
        player.seek_to(5_000);

        player.seek_by(-10_000);
        assert_eq!(player.position_ms(), 0);
    }

    #[test]
    fn fullscreen_guard_and_toggle() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        assert!(!player.fullscreen());

        player.set_fullscreen(true);
        assert!(player.fullscreen());

        // Guard: same value no-op
        player.set_fullscreen(true);
        assert!(player.fullscreen());

        player.toggle_fullscreen();
        assert!(!player.fullscreen());
    }

    #[test]
    fn clear_source_emits_playback_and_position_signals() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 800, 600));
        player.set_source("video.mp4", 30_000);

        let playback_events = Arc::new(Mutex::new(Vec::<bool>::new()));
        let ps = playback_events.clone();
        player.playback_changed.connect(move |s| {
            if let Ok(mut guard) = ps.lock() {
                guard.push(*s);
            }
        });
        let position_events = Arc::new(Mutex::new(Vec::<u64>::new()));
        let pos_s = position_events.clone();
        player.position_changed.connect(move |p| {
            if let Ok(mut guard) = pos_s.lock() {
                guard.push(*p);
            }
        });

        player.clear_source();

        // set_source emits (false, 0); clear_source also emits (false, 0)
        let pb = playback_events.lock().ok().map(|g| g.clone()).unwrap_or_default();
        assert!(pb.contains(&false));
        let pos = position_events.lock().ok().map(|g| g.clone()).unwrap_or_default();
        assert!(pos.contains(&0));
    }

    /// SP-106: the time readout formats the clock and is off by default.
    #[test]
    fn time_readout_formats_position_and_duration() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 240));
        assert!(!player.show_time_readout());
        player.set_source("clip.mp4", 125_000);
        player.seek_to(65_000);
        assert_eq!(player.time_readout(), "1:05 / 2:05");
        player.set_show_time_readout(true);
        assert!(player.show_time_readout());

        player.set_source("long.mp4", 3_725_000);
        player.seek_to(3_600_000);
        assert_eq!(player.time_readout(), "1:00:00 / 1:02:05");
    }

    /// SP-106: a pointer over the rule previews a seek position and leaves with `None`.
    #[test]
    fn seek_preview_reports_the_hovered_position() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 240));
        player.set_source("clip.mp4", 100_000);
        let previews = Arc::new(Mutex::new(Vec::<Option<u64>>::new()));
        let sink = previews.clone();
        player.seek_preview.connect(move |value| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*value);
            }
        });

        let bar = player.progress_rect();
        let y = bar.y + bar.height as i32 / 2;
        player.handle_event(&Event::mouse_move(bar.x + bar.width as i32 / 2, y));
        assert_eq!(player.seek_preview_ms(), Some(50_000));

        player.handle_event(&Event::MouseLeave { pos: Point::new(0, 0) });
        assert_eq!(player.seek_preview_ms(), None);
        let got = previews.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(got, vec![Some(50_000), None]);
    }

    /// SP-106: subtitle cues and buffered ranges are opt-in data, empty by default.
    #[test]
    fn subtitle_cues_and_buffer_ranges_are_opt_in() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 240));
        player.set_source("clip.mp4", 100_000);
        assert!(player.subtitles().is_empty());
        assert!(player.buffer_ranges().is_empty());

        player.set_subtitles(vec![
            SubtitleCue::new(10_000, 20_000, "first line"),
            SubtitleCue::new(20_000, 30_000, "second line"),
        ]);
        player.seek_to(15_000);
        assert_eq!(player.active_subtitle(), Some("first line"));
        player.seek_to(20_000);
        assert_eq!(player.active_subtitle(), Some("second line"), "the interval is half-open");
        player.seek_to(30_000);
        assert_eq!(player.active_subtitle(), None);

        // An inverted range is normalised rather than drawn backwards.
        player.set_buffer_ranges(vec![(30_000, 10_000), (40_000, 60_000)]);
        assert_eq!(player.buffer_ranges(), &[(10_000, 30_000), (40_000, 60_000)]);
    }

    /// An enclosing cue still covers a position after a nested cue has ended.
    ///
    /// The lookup walked back over earlier cues but stopped at the first one whose end was behind
    /// the position, so a short cue nested inside a longer one hid the longer one for the rest of
    /// its span.
    #[test]
    fn an_enclosing_cue_still_covers_after_a_nested_cue_ends() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 240));
        player.set_source("clip.mp4", 10_000);
        player.set_subtitles(vec![
            SubtitleCue::new(0, 3_000, "outer"),
            SubtitleCue::new(1_000, 2_000, "inner"),
        ]);

        player.seek_to(1_500);
        assert_eq!(player.active_subtitle(), Some("inner"), "the latest start wins");
        player.seek_to(2_500);
        assert_eq!(player.active_subtitle(), Some("outer"), "the enclosing cue still covers it");
        player.seek_to(3_000);
        assert_eq!(player.active_subtitle(), None, "the interval is half-open");
    }

    /// The chapter notch is only hit on the transport rule it is painted on.
    #[test]
    fn a_press_on_the_volume_rail_does_not_select_a_chapter() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("movie.mp4", 100_000);
        player.set_chapters(vec![(20_000, "Intro".to_string())]);
        let selected = Arc::new(Mutex::new(Vec::<usize>::new()));
        let sink = Arc::clone(&selected);
        player.chapter_selected.connect(move |index: Arc<usize>| sink.lock().unwrap().push(*index));

        let bar = player.progress_rect();
        let chapter_x = bar.x + (bar.width as f64 * 0.2) as i32;
        let rail = player.volume_rect();
        let pos = Point::new(chapter_x, rail.y + 2);
        assert!(rail.contains_point(pos), "the fixture must overlap the volume rail");

        player.handle_event(&Event::mouse_press(pos.x, pos.y, 1));
        assert!(selected.lock().unwrap().is_empty(), "the rail is not a chapter marker");
        assert_eq!(player.position_ms(), 0, "a rail press does not seek");
        assert!(player.volume() < 80, "it sets the volume instead");
    }

    /// A focus change mid-scrub must drop the drag latch.
    #[test]
    fn losing_focus_drops_the_scrub_latch() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("clip.mp4", 100_000);
        let bar = player.progress_rect();
        player.handle_event(&Event::mouse_press(bar.x + 10, bar.y + 1, 1));
        let pressed_at = player.position_ms();
        player.handle_event(&Event::FocusLost);
        player.handle_event(&Event::mouse_move(bar.x + bar.width as i32 - 2, bar.y + 1));
        assert_eq!(player.position_ms(), pressed_at, "a move after focus loss must not scrub");
    }

    /// Landing on the duration ends the clock, so the playing fact must be announced.
    #[test]
    fn seeking_to_the_end_announces_that_playback_stopped() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("clip.mp4", 10_000);
        let seen = Arc::new(Mutex::new(Vec::<bool>::new()));
        let sink = Arc::clone(&seen);
        player
            .playback_changed
            .connect(move |playing: Arc<bool>| sink.lock().unwrap().push(*playing));

        assert!(player.play());
        player.seek_to(10_000);
        assert!(!player.is_playing(), "landing on the duration ends the clock");
        assert_eq!(*seen.lock().unwrap(), vec![true, false], "the stop is announced");
    }

    /// A cleared source must not leave its picture or its queue cursor behind.
    #[test]
    fn clearing_the_source_removes_the_picture_and_the_queue_cursor() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_playlist(vec!["a.mp4".to_string(), "b.mp4".to_string()]);
        assert!(player.select_track(1));
        assert_eq!(player.playlist_index(), Some(1));
        player.set_frame(MediaFrame::new(2, 2, vec![7u8; 16]).expect("a 2x2 frame is valid"));
        assert!(player.frame().is_some());

        player.clear_source();
        assert!(player.frame().is_none(), "the old picture must not outlive its source");
        assert_eq!(player.playlist_index(), None, "nor may the queue cursor");
    }

    /// A source written directly names the playlist entry it is, exactly as `VideoPlayer` does.
    #[test]
    fn a_source_written_directly_moves_the_queue_cursor() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_playlist(vec!["a.mp4".to_string(), "b.mp4".to_string()]);
        player.set_source("b.mp4", 1_000);
        assert_eq!(player.playlist_index(), Some(1));
        player.set_source("outside.mp4", 1_000);
        assert_eq!(player.playlist_index(), None, "a source outside the list has no cursor");
    }

    /// The per-frame cue lookup keeps a cursor, and it must still sort, handle long tracks and
    /// find earlier cues after a backwards seek.
    #[test]
    fn subtitle_lookup_handles_a_long_track_and_backwards_seeks() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 240));
        player.set_source("clip.mp4", 1_000_000);
        let cues: Vec<SubtitleCue> = (0..500u64)
            .map(|index| {
                let start = index * 2_000;
                SubtitleCue::new(start, start + 1_000, format!("cue {index}"))
            })
            .collect();
        // Installed in reverse to prove the setter sorts them for the cursor.
        player.set_subtitles(cues.into_iter().rev().collect());
        assert_eq!(player.subtitles()[0].start_ms, 0, "the list is stored in start order");

        for index in [0usize, 10, 100, 499] {
            let position = index as u64 * 2_000 + 500;
            let expected = format!("cue {index}");
            assert_eq!(
                player.subtitle_at(position).map(str::to_string),
                Some(expected),
                "the cursor finds cue {index}"
            );
        }
        // A backwards seek must find an earlier cue rather than staying on the cursor.
        player.seek_to(500);
        assert_eq!(player.active_subtitle(), Some("cue 0"));
        assert!(player.subtitle_at(1_500).is_none(), "the gap between cues holds no cue");

        // Replacing the list resets the cursor, so a shorter track cannot index past its end.
        player.set_subtitles(vec![SubtitleCue::new(0, 1_000, "replacement")]);
        assert_eq!(player.active_subtitle(), Some("replacement"));

        // Overlaps resolve to the covering cue with the latest start, which the cursor reaches
        // by walking forward and then back.
        player.set_subtitles(vec![
            SubtitleCue::new(0, 3_000, "outer"),
            SubtitleCue::new(1_000, 2_000, "inner"),
        ]);
        assert_eq!(player.subtitle_at(1_500), Some("inner"));
        assert_eq!(player.subtitle_at(500), Some("outer"));
    }

    /// A queue hop keeps the known timeline bound.
    #[test]
    fn a_queue_hop_keeps_the_timeline_bound() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_playlist(vec!["a.mp3".to_string(), "b.mp3".to_string()]);
        player.set_source("a.mp3", 10_000);

        assert!(player.next_track());
        assert_eq!(player.duration_ms(), 10_000, "the queue must not erase the known duration");
        player.seek_to(5_000);
        assert_eq!(player.position_ms(), 5_000, "a seek inside the track still lands");
    }

    /// Replaying a finished track announces the rewind the clock performs.
    #[test]
    fn replaying_after_the_end_announces_the_rewind() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        player.set_source("short.mp3", 1_000);
        assert!(player.play());
        assert!(player.tick(5.0), "the track runs past its end");

        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u64>::new()));
        let sink = seen.clone();
        player.position_changed.connect(move |position: Arc<u64>| {
            sink.lock().unwrap().push(*position);
        });

        assert!(player.play());
        assert_eq!(player.position_ms(), 0, "a finished clock restarts at zero");
        assert_eq!(*seen.lock().unwrap(), vec![0], "and the rewind is a position change");
    }

    /// W7-08: the attached queue panel mirrors the player's model on every write.
    #[test]
    fn an_attached_playlist_panel_follows_the_playlist_model() {
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 240));
        player.set_playlist(vec![String::from("a.mp3"), String::from("b.mp3")]);
        let panel = PlaylistPanel::new(Rect::new(0, 0, 160, 120));
        assert!(player.attach_playlist_panel(Some(panel)));
        let attached = player.playlist_panel().expect("a panel is attached");
        assert_eq!(attached.tracks(), &[String::from("a.mp3"), String::from("b.mp3")]);
        assert_eq!(attached.current_index(), None);

        assert!(player.select_track(1));
        let attached = player.playlist_panel().expect("a panel is attached");
        assert_eq!(attached.current_index(), Some(1), "the cursor follows the loaded track");

        assert!(!player.attach_playlist_panel(None), "detaching reports that no panel is attached");
        assert!(player.playlist_panel().is_none());
    }

    /// A narrow player keeps its volume rail inside the progress rule.
    ///
    /// The rail starts 42 px into the rule but its width was `min(64, bar.width)`, so its right
    /// edge exceeded the rule for anything narrower than 106 px and painted over the neighbour.
    #[test]
    fn a_narrow_player_keeps_its_volume_rail_inside_the_rule() {
        for width in [40u32, 80, 90, 160, 320] {
            let player = MediaPlayer::new(Rect::new(0, 0, width, 200));
            let rule = player.progress_rect();
            let rail = player.volume_rect();
            assert!(
                rail.right() <= rule.right(),
                "width {width}: rail {rail:?} must stay inside rule {rule:?}"
            );
        }
    }

    /// The rate and repeat mode are part of the capability contract, not methods only.
    #[test]
    fn capability_exposes_playback_rate_and_repeat_mode() {
        use rust_widgets::widget::capability::WidgetProperties;
        let mut player = MediaPlayer::new(Rect::new(0, 0, 320, 200));
        assert!(player.property_names().contains(&"playback_rate"));
        assert!(player.property_names().contains(&"repeat_mode"));
        assert_eq!(player.get("playback_rate"), Ok(CapabilityValue::Float(1.0)));
        assert_eq!(player.get("repeat_mode"), Ok(CapabilityValue::String("off".to_string())));

        player.set("playback_rate", CapabilityValue::Float(2.0)).expect("rate is writable");
        assert!((player.playback_rate() - 2.0).abs() < f32::EPSILON);
        player
            .set("repeat_mode", CapabilityValue::String("all".to_string()))
            .expect("repeat_mode is writable");
        assert_eq!(player.repeat_mode(), RepeatMode::All);
        assert_eq!(player.get("repeat_mode"), Ok(CapabilityValue::String("all".to_string())));
        assert_eq!(
            player.set("repeat_mode", CapabilityValue::String("sideways".to_string())),
            Err(CapabilityAccessError::TypeMismatch)
        );
    }
}
