// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Byte-index helpers and text-fitting primitives shared by the controls.
//!
//! The byte-index helpers answer "where may a caret stand?". The elision and wrap
//! helpers answer "how does a string fit a box?" without every control inventing its
//! own budget arithmetic. Both families return byte ranges, because every slice in
//! this crate is in bytes; the character budget is converted exactly once here.
//!
//! # The two fitting questions
//!
//! | Question | Helpers |
//! |---|---|
//! | "shorten to at most N characters" | `elide`, `elide_end`, `elide_middle`, `elide_start` |
//! | "shorten to at most N pixels" | `elide_to_width` |
//! | "split into lines of at most N characters" | `wrap_char_ranges` |
//! | "split into lines of at most N pixels, at word breaks" | `wrap_to_width` |
//!
//! Each family has a character-budget and a width-budget form because the two are
//! needed in different places: a pre-layout size hint has no renderer to measure with,
//! while a paint path does. A control that reimplements either form locally is the
//! duplication these entry points exist to absorb.

use core::ops::Range;
#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;

use crate::compat::{Cow, String, Vec};
use crate::core::{Font, Rect};

/// The single-character ellipsis used by the shared elision helpers.
const ELLIPSIS: &str = "\u{2026}";

/// The inputs a wrapped line-range table is a pure function of.
///
/// Shared by the controls that wrap a static caption (`Banner`, `CheckBox`, `RadioButton`), so
/// the key's completeness is stated once: the text enters as a revision (its setter is the only
/// writer), and the width, the whole face and the device scale are the facts the measurement
/// sees. A key that omitted the DPI kept line ranges from another monitor forever.
#[derive(Debug, Clone, PartialEq)]
pub struct WrapCacheKey {
    /// The text revision the ranges were computed for.
    pub revision: u32,
    /// The width the text is wrapped into, in pixels.
    pub text_width: u32,
    /// The face, compared whole (family, size, weight, italic, tracking).
    pub font: Font,
    /// The DPI the measurement ran at, as bits so the key compares exactly.
    pub dpi_bits: u32,
}

/// Reusable buffers for the per-character ranges and advances of one line.
///
/// The visual caret helpers run once per painted field; allocating two fresh vectors per
/// call was avoidable churn on every RTL field frame. A re-entrant call falls back to local
/// buffers when the borrow is busy.
type RangesAndAdvances = (Vec<(usize, usize)>, Vec<f32>);

thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static PER_CHAR_SCRATCH: core::cell::RefCell<RangesAndAdvances> =
        core::cell::RefCell::new((Vec::new(), Vec::new()));
}

/// Runs `f` with the per-character byte ranges and measured advances of `text`.
///
/// One character per cluster is the ruler every single-line field already uses for its
/// logical prefix advance (`estimate_text_width` per `char`), so a control that adopts the
/// visual helpers below keeps the same boundary the pointer hit test would pick.
fn with_per_char_ranges_and_advances<R>(
    text: &str,
    font: &Font,
    f: impl FnOnce(&[(usize, usize)], &[f32]) -> R,
) -> R {
    let mut f = Some(f);
    let mut done: Option<R> = None;
    let _ = PER_CHAR_SCRATCH.try_with(|cell| {
        if let Ok(mut scratch) = cell.try_borrow_mut() {
            let (ranges, advances) = &mut *scratch;
            ranges.clear();
            advances.clear();
            let count = text.chars().count();
            ranges.reserve(count.saturating_sub(ranges.capacity()));
            advances.reserve(count.saturating_sub(advances.capacity()));
            let mut buffer = [0u8; 4];
            for (start, ch) in text.char_indices() {
                let end = start + ch.len_utf8();
                ranges.push((start, end));
                advances.push(crate::widget::metrics::estimate_text_width(
                    ch.encode_utf8(&mut buffer),
                    font,
                    1.0,
                ) as f32);
            }
            if let Some(f) = f.take() {
                done = Some(f(ranges, advances));
            }
        }
    });
    if let Some(result) = done {
        return result;
    }
    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(text.chars().count());
    let mut advances: Vec<f32> = Vec::with_capacity(text.chars().count());
    let mut buffer = [0u8; 4];
    for (start, ch) in text.char_indices() {
        let end = start + ch.len_utf8();
        ranges.push((start, end));
        advances.push(crate::widget::metrics::estimate_text_width(
            ch.encode_utf8(&mut buffer),
            font,
            1.0,
        ) as f32);
    }
    match f {
        Some(f) => f(&ranges, &advances),
        None => unreachable!(),
    }
}

/// The **visual** advance of the caret at `byte`, or `None` when the line is all-LTR.
///
/// A single-line field that places its caret at "the width of the logical prefix" is correct
/// only while the renderer paints in logical order. In a right-to-left run the visual order is
/// reversed, so logical offset 0 belongs at the right end (UX6-02, W7-18). Callers pass the same
/// face the paint path draws with; the all-LTR answer is `None` so the cached logical prefix
/// stays the steady state and costs nothing.
pub fn visual_caret_advance(text: &str, font: &Font, byte: usize) -> Option<i32> {
    if !crate::render::text::bidi::has_rtl_char(text) {
        return None;
    }
    with_per_char_ranges_and_advances(text, font, |ranges, advances| {
        if ranges.is_empty() {
            return None;
        }
        let levels = crate::render::text::line::line_bidi_levels(text, ranges, font, 1.0);
        crate::render::text::bidi::caret_visual_advance_from_levels(
            levels.as_ref(),
            ranges,
            advances,
            byte,
        )
        .map(|x| x.round() as i32)
    })
}

/// The logical byte offset nearest the visual position `x`, or `None` for an all-LTR line.
///
/// The inverse of [`visual_caret_advance`], for a pointer hit test: clicking the right end of an
/// RTL run names the logical start, which is what the caret must then be set to.
pub fn visual_byte_at(text: &str, font: &Font, x: i32) -> Option<usize> {
    if !crate::render::text::bidi::has_rtl_char(text) {
        return None;
    }
    with_per_char_ranges_and_advances(text, font, |ranges, advances| {
        if ranges.is_empty() {
            return None;
        }
        let levels = crate::render::text::line::line_bidi_levels(text, ranges, font, 1.0);
        let boundary = crate::render::text::bidi::caret_boundary_from_visual_advance(
            levels.as_ref(),
            ranges,
            advances,
            x as f32,
        )?;
        Some(ranges.get(boundary).map_or(text.len(), |&(start, _)| start))
    })
}

/// Case-insensitive substring test, allocating nothing for an ASCII needle.
///
/// `needle` must already be lower-cased (callers fold the query once per filter pass, not
/// once per candidate). For an ASCII needle the comparison is byte-wise over `str::as_bytes`
/// and allocates nothing — the controls that filter lists per keystroke used to call
/// `candidate.to_lowercase().contains(&lower)`, which allocated one `String` per candidate per
/// frame while a filter was active. Non-ASCII needles keep the owned path, because folding
/// Unicode case is not a byte-wise operation.
#[cfg(widgets_unstripped)]
pub(crate) fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if !needle.is_ascii() {
        return haystack.to_lowercase().contains(needle);
    }
    let needle = needle.as_bytes();
    let haystack = haystack.as_bytes();
    needle.len() <= haystack.len()
        && haystack.windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle))
}

/// Case-insensitive prefix test, allocating nothing for an ASCII needle.
///
/// Same contract as [`contains_ignore_ascii_case`]: `needle` is already lower-cased, and a
/// non-ASCII needle takes the owned path. The command palette ranks a prefix match above a
/// substring match, and it used to build a lowered copy of every candidate to answer this.
#[cfg(full_widgets)]
pub(crate) fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if !needle.is_ascii() {
        return haystack.to_lowercase().starts_with(needle);
    }
    let needle = needle.as_bytes();
    match haystack.as_bytes().get(..needle.len()) {
        Some(prefix) => prefix.eq_ignore_ascii_case(needle),
        None => false,
    }
}

/// Rounds `index` down to the nearest UTF-8 character boundary in `text`.
///
/// # Why this is hand-written
///
/// `str::floor_char_boundary` is not stable at this crate's MSRV (1.87), so the
/// six text controls that need it each carried their own copy. One copy lives here
/// instead; the implementations were byte-identical, which is the whole argument
/// for sharing them.
///
/// # Guarantee
///
/// The returned index is always `<= index`, always `<= text.len()`, and always
/// points at a character boundary — so `&text[..floor_char_boundary(text, i)]` is
/// total for every `i`. An `index` past the end returns `text.len()`, which is
/// itself a boundary, so a cursor positioned after the last byte cannot panic.
pub fn floor_char_boundary(text: &str, index: usize) -> usize {
    let len = text.len();
    if index >= len {
        return len;
    }
    let bytes = text.as_bytes();
    let mut boundary = index;
    // UTF-8 continuation bytes match the `10xxxxxx` bit pattern; walk back over
    // them to land on the leading byte of the character the index fell inside.
    while boundary > 0 && bytes[boundary] & 0xC0 == 0x80 {
        boundary -= 1;
    }
    boundary
}

/// The byte index of the `count`-th character in `text`, or `text.len()` when it has fewer.
///
/// # Why a character count is not a byte offset
///
/// `max_length` on a text field counts **characters** — that is what a user typing sees, and what the
/// `counter` reports — while every slice in this crate is in bytes. `text[..max]` therefore panics on
/// any multi-byte input, and `text.len() <= max` is the wrong test: a five-character CJK value is
/// fifteen bytes and was being rejected as "over a limit of five". This is the one conversion between
/// those two frames, so no control has to spell it out.
pub fn byte_index_of_char(text: &str, count: usize) -> usize {
    match text.char_indices().nth(count) {
        Some((index, _)) => index,
        None => text.len(),
    }
}

/// The class a character belongs to for word selection.
///
/// `0` is whitespace, `1` is a word character (alphanumeric or `_`) and `2` is everything else,
/// so punctuation is its own run and a double-click on a separator selects that separator rather
/// than the adjacent word. Shared so every text control's double-click agrees on what a word is
/// (UX6-09); `LineEdit` had the only copy.
pub fn char_class(ch: char) -> u8 {
    if ch.is_whitespace() {
        0
    } else if ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

/// The byte range of the word around `index`, for a double-click selection.
///
/// A word is a run of characters of one class (see [`char_class`]); a press on whitespace or
/// punctuation selects that run itself, which is what keeps a double-click on a gap or a
/// separator from silently doing nothing.
///
/// # Why this is shared
///
/// `LineEdit` implemented double-click-to-select on its own while five sibling text controls
/// (`SearchBox`, `SearchBar`, `AutoCompleteEdit`, `Mention`, `ChipInput`) had no double-click arm
/// at all, so the same gesture did nothing in half the family (UX6-09). One rule, one copy.
pub fn word_range_at(text: &str, index: usize) -> (usize, usize) {
    let index = floor_char_boundary(text, index.min(text.len()));
    // The character the press landed on; at the end of the value the class is taken from the
    // character before it, so a double-click on the trailing edge selects the last word.
    let sampled =
        text[index..].chars().next().or_else(|| text[..index].chars().next_back()).unwrap_or(' ');
    let class = char_class(sampled);
    let same_class = |ch: char| char_class(ch) == class;
    let mut start = index;
    for (i, ch) in text[..index].char_indices().rev() {
        if !same_class(ch) {
            break;
        }
        start = i;
    }
    let mut end = index;
    for (i, ch) in text[index..].char_indices() {
        if !same_class(ch) {
            break;
        }
        end = index + i + ch.len_utf8();
    }
    // A press on the boundary between two words selects the word, not the empty run.
    if start == end {
        if let Some((i, ch)) = text[..index].char_indices().next_back() {
            return (i, i + ch.len_utf8());
        }
    }
    (start, end)
}

/// The byte offset of the character boundary **before** `offset`.
///
/// # Why this is shared
///
/// `LineEdit`, `TextArea`, `TextEdit` and `MentionEdit` each carried a copy, and the copies had
/// drifted: three read a caret out of a field, one took an offset, and one stepped back a *byte* and
/// floored instead of scanning the prefix (WDGT-11). Taking the offset as a parameter is what lets
/// one implementation serve all of them, including a control that holds more than one caret.
///
/// Stepping back one byte and flooring is the same answer as walking the prefix for its last
/// boundary — the byte before a boundary is always inside the previous character, or is that
/// character's own first byte — and it does not read the prefix.
pub fn previous_char_boundary(text: &str, offset: usize) -> usize {
    let boundary = floor_char_boundary(text, offset);
    if boundary == 0 {
        return 0;
    }
    floor_char_boundary(text, boundary - 1)
}

/// The byte offset of the character boundary **after** `offset`.
///
/// At or past the end this returns `text.len()`, so a caret can never step out of the value.
pub fn next_char_boundary(text: &str, offset: usize) -> usize {
    let boundary = floor_char_boundary(text, offset);
    match text[boundary..].chars().next() {
        Some(ch) => boundary + ch.len_utf8(),
        None => text.len(),
    }
}

/// The splice an IME surrounding-text deletion performed on a byte-addressed text model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SurroundingDelete {
    /// Byte offset in the pre-edit text where the replaced region began.
    pub(crate) offset: usize,
    /// The replaced region: the deleted characters plus the kept selection.
    pub(crate) removed: String,
    /// The kept selection, reinserted at `offset` (empty when nothing was selected).
    pub(crate) inserted: String,
}

/// Applies an IME surrounding-text deletion to a byte-addressed text model.
///
/// `before` and `after` count UTF-8 bytes immediately outside the selection (the collapsed caret
/// when nothing is selected), the shape Wayland's `delete_surrounding_text` defines: the
/// selection itself is excluded and stays selected over the same characters, shifted to where the
/// deleted bytes were. Both counts are trimmed to whole characters, so a request that would cut a
/// code point removes only the complete characters inside the requested byte span.
///
/// Returns the single splice that describes the edit (the kept selection is *removed and reinserted*
/// at the new offset, so one undo step restores the whole operation) and updates `cursor` and
/// `selection_anchor` with the positions the same characters now have. Returns `None` when nothing
/// was deleted, leaving the model untouched.
pub(crate) fn delete_surrounding_text(
    text: &mut String,
    cursor: &mut usize,
    selection_anchor: &mut Option<usize>,
    before: usize,
    after: usize,
) -> Option<SurroundingDelete> {
    let old_len = text.len();
    let caret = floor_char_boundary(text, (*cursor).min(old_len));
    let selection = selection_anchor.map(|anchor| floor_char_boundary(text, anchor.min(old_len)));
    let (selection_start, selection_end) = match selection {
        Some(anchor) if anchor <= caret => (anchor, caret),
        Some(anchor) => (caret, anchor),
        None => (caret, caret),
    };
    let mut start = selection_start;
    let mut remaining = before;
    while remaining > 0 {
        let previous = previous_char_boundary(text, start);
        if previous == start {
            break;
        }
        let length = start - previous;
        if length > remaining {
            break;
        }
        start = previous;
        remaining -= length;
    }
    let mut end = selection_end;
    let mut remaining = after;
    while remaining > 0 {
        let next = next_char_boundary(text, end);
        if next == end {
            break;
        }
        let length = next - end;
        if length > remaining {
            break;
        }
        end = next;
        remaining -= length;
    }
    if start == end {
        return None;
    }
    let removed = String::from(&text[start..end]);
    let inserted = String::from(&text[selection_start..selection_end]);
    text.replace_range(start..end, &inserted);
    let kept = inserted.len();
    let delta = removed.len() - kept;
    *cursor =
        map_surrounding_position(caret, start, selection_start, selection_end, end, kept, delta);
    *selection_anchor = selection.map(|position| {
        map_surrounding_position(position, start, selection_start, selection_end, end, kept, delta)
    });
    Some(SurroundingDelete { offset: start, removed, inserted })
}

/// Maps a pre-edit byte offset onto the text after [`delete_surrounding_text`].
fn map_surrounding_position(
    position: usize,
    start: usize,
    selection_start: usize,
    selection_end: usize,
    end: usize,
    kept: usize,
    delta: usize,
) -> usize {
    if position <= start {
        position
    } else if position < selection_start {
        start
    } else if position <= selection_end {
        start + (position - selection_start)
    } else if position < end {
        start + kept
    } else {
        position - delta
    }
}

/// Shortens `text` to at most `max_chars` **characters**, ending it with `…`.
///
/// # Why this is shared
///
/// Controls used to truncate with `format!("{}...", &text[..byte_boundary])`, which
/// counted bytes and reserved three glyphs for a three-byte ASCII ellipsis. The
/// character budget is the one a reader sees, and `…` is one glyph, so the shared
/// answer keeps one more real character in every truncated label.
///
/// A string that already fits is returned **borrowed**, so the common case allocates
/// nothing. `max_chars <= 1` keeps no label text and returns the ellipsis alone; a
/// budget of zero therefore yields one glyph rather than an empty box, which is the
/// same floor the previous `"..."` rule used.
///
/// # Guarantee
///
/// The returned text contains at most `max_chars.max(1)` characters and is always a
/// valid UTF-8 slice of `text` plus the ellipsis; a multi-byte character is never
/// split.
pub fn elide_end(text: &str, max_chars: usize) -> Cow<'_, str> {
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return Cow::Borrowed(text);
    }
    if max_chars <= 1 {
        return Cow::Borrowed(ELLIPSIS);
    }
    let keep = max_chars - 1;
    let mut out = String::with_capacity(text.len().min(max_chars.saturating_mul(4)));
    out.extend(text.chars().take(keep));
    out.push('\u{2026}');
    Cow::Owned(out)
}

/// [`elide_end`] writing into a caller-owned buffer, for a per-frame paint path.
///
/// A paint that redraws an over-long label every frame otherwise allocates a new
/// `String` each time. The buffer is cleared and refilled, so its capacity is
/// reused; the result has the same shape and guarantees as [`elide_end`].
///
/// Returns `true` when the text was elided, `false` when it already fitted (the
/// buffer then holds the input verbatim).
pub fn elide_end_into(text: &str, max_chars: usize, out: &mut String) -> bool {
    out.clear();
    let char_count = text.chars().count();
    if char_count <= max_chars {
        out.push_str(text);
        return false;
    }
    if max_chars <= 1 {
        out.push_str(ELLIPSIS);
        return true;
    }
    out.extend(text.chars().take(max_chars - 1));
    out.push('\u{2026}');
    true
}

/// Shortens `text` to at most `max_chars` **characters**, eliding the middle.
///
/// Paths and URLs keep their identifying head **and** tail, which end-elision throws
/// away (`/Users/…/widget.rs` instead of `/Users/mikewolfli/Desk…`). The head receives
/// the extra character when the budget is odd, so the split is deterministic.
///
/// Same borrow rule and floor as [`elide_end`]: fitting text is borrowed, and a budget
/// of one or less yields the ellipsis alone.
pub fn elide_middle(text: &str, max_chars: usize) -> Cow<'_, str> {
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return Cow::Borrowed(text);
    }
    if max_chars <= 1 {
        return Cow::Borrowed(ELLIPSIS);
    }
    let keep = max_chars - 1;
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let head_end = byte_index_of_char(text, head);
    let tail_start = byte_index_of_char(text, char_count - tail);
    let mut out = String::with_capacity(text.len().min(max_chars.saturating_mul(4)));
    out.push_str(&text[..head_end]);
    out.push('\u{2026}');
    out.push_str(&text[tail_start..]);
    Cow::Owned(out)
}

impl ElideMode {
    /// Whether this mode ever removes characters.
    ///
    /// A control uses it to skip the fitting work entirely for a mode that keeps the
    /// whole string, which is also the cheapest way to make elision opt-in.
    pub const fn removes_text(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Which end of a string is cut when it must fit a character budget.
///
/// The variants name the end that is **replaced by the ellipsis**, which is the
/// question a control actually asks: a file name keeps its base and cuts the tail
/// ([`ElideMode::End`]), a path keeps both ends ([`ElideMode::Middle`]), and a
/// left-truncated numeric field keeps its least-significant digits
/// ([`ElideMode::Start`]). [`ElideMode::None`] is the opt-out and returns the input
/// untouched, which is the default behaviour of a control that has not opted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ElideMode {
    /// Cut the tail: `"Report 2026"` → `"Report…"`.
    #[default]
    End,
    /// Cut the centre: `"/Users/me/…/widget.rs"`.
    Middle,
    /// Cut the head: `"…widget.rs"`.
    Start,
    /// Do not elide; the input is returned unchanged.
    None,
}

/// Shortens `text` to at most `max_chars` **characters** using `mode`.
///
/// Dispatches to the single-end primitives, so a control that exposes an elide mode
/// as a property (a tab strip, a legend, a breadcrumb) does not carry its own `match`
/// over those variants — the one place the modes are enumerated is
/// [`ElideMode`] itself. Every arm follows the same contract as [`elide_end`]: fitting
/// text is borrowed, and a budget of one or less yields the ellipsis alone (except for
/// [`ElideMode::None`], which never shortens).
pub fn elide(text: &str, max_chars: usize, mode: ElideMode) -> Cow<'_, str> {
    match mode {
        ElideMode::End => elide_end(text, max_chars),
        ElideMode::Middle => elide_middle(text, max_chars),
        ElideMode::Start => elide_start(text, max_chars),
        ElideMode::None => Cow::Borrowed(text),
    }
}

/// Shortens `text` to at most `max_chars` **characters**, eliding the leading end.
///
/// The counterpart of [`elide_end`] for a value whose **tail** is the identifying part:
/// a file name in a narrow column, a scroll position, a left-truncated numeric field.
/// Same borrow rule and floor as [`elide_end`]: fitting text is borrowed, and a budget
/// of one or less yields the ellipsis alone.
pub fn elide_start(text: &str, max_chars: usize) -> Cow<'_, str> {
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return Cow::Borrowed(text);
    }
    if max_chars <= 1 {
        return Cow::Borrowed(ELLIPSIS);
    }
    let keep = max_chars - 1;
    let start = byte_index_of_char(text, char_count - keep);
    let mut out = String::with_capacity(text.len().min(max_chars.saturating_mul(4)));
    out.push('\u{2026}');
    out.push_str(&text[start..]);
    Cow::Owned(out)
}

/// A cursor over `text`'s character boundaries that moves incrementally.
///
/// The width-fitting searches probe a different character count on every step. Recomputing a byte
/// index with `text.char_indices().nth(count)` made every probe walk the string from its start, so
/// one elision cost O(n log n) character steps. This cursor keeps the last `(count, byte index)`
/// and advances or retreats only by the difference, producing the same indices in the same order.
struct CharCursor<'a> {
    text: &'a str,
    count: usize,
    index: usize,
}

impl<'a> CharCursor<'a> {
    const fn new(text: &'a str) -> Self {
        Self { text, count: 0, index: 0 }
    }

    /// The byte offset of the `target`-th character boundary, clamped to `text.len()`.
    fn byte_index_of(&mut self, target: usize) -> usize {
        while self.count < target {
            let Some(ch) = self.text[self.index..].chars().next() else {
                break;
            };
            self.index += ch.len_utf8();
            self.count += 1;
        }
        while self.count > target {
            let Some((index, _)) = self.text[..self.index].char_indices().next_back() else {
                break;
            };
            self.index = index;
            self.count -= 1;
        }
        self.index
    }
}

/// Shortens `text` so its measured width fits `max_width`, eliding the **middle**.
///
/// The width-budget counterpart of `elide_middle`, for a path or URL in a column too
/// narrow for its full text but whose tail is as identifying as its head. Same contract
/// as [`elide_to_width`]: `measure` is the caller's renderer measurement, the ellipsis is
/// part of the budget, and when even the ellipsis does not fit the result is empty
/// rather than an overflowing glyph.
///
/// The head receives the extra pixel when the budget is odd, matching the character
/// form's deterministic split.
pub fn elide_middle_to_width<'a>(
    text: &'a str,
    max_width: u32,
    measure: &mut dyn FnMut(&str) -> u32,
) -> Cow<'a, str> {
    if measure(text) <= max_width {
        return Cow::Borrowed(text);
    }
    if max_width == 0 || measure(ELLIPSIS) > max_width {
        return Cow::Borrowed("");
    }

    let char_count = text.chars().count();
    // Binary search the number of characters that fit, exactly as `elide_to_width`
    // does, but split the accepted count between the two ends on every probe.
    let mut head_cursor = CharCursor::new(text);
    let mut tail_cursor = CharCursor::new(text);
    // One candidate buffer for the whole search: each probe clears and rebuilds it rather than
    // allocating, and the `Owned` result at the end reuses this same allocation.
    let mut candidate = String::with_capacity(text.len() + ELLIPSIS.len());
    let mut low = 0usize;
    let mut high = char_count;
    while low < high {
        let mid = (low + high).div_ceil(2);
        let head_chars = mid.div_ceil(2);
        let tail_chars = mid - head_chars;
        let head_end = head_cursor.byte_index_of(head_chars);
        let tail_start = tail_cursor.byte_index_of(char_count - tail_chars);
        candidate.clear();
        candidate.push_str(&text[..head_end]);
        candidate.push('\u{2026}');
        candidate.push_str(&text[tail_start..]);
        if measure(&candidate) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }

    if low == char_count {
        // The full text measured wider above, so a fitting split cannot own every
        // character; this arm is defensive and keeps the borrow contract total.
        return Cow::Borrowed(text);
    }
    let head_chars = low.div_ceil(2);
    let tail_chars = low - head_chars;
    let head_end = head_cursor.byte_index_of(head_chars);
    let tail_start = tail_cursor.byte_index_of(char_count - tail_chars);
    candidate.clear();
    candidate.push_str(&text[..head_end]);
    candidate.push('\u{2026}');
    candidate.push_str(&text[tail_start..]);
    Cow::Owned(candidate)
}

/// Shortens `text` so its measured width fits `max_width`, eliding the **leading** end.
///
/// The width-budget counterpart of [`elide_start`]. A caller whose value keeps its tail as the
/// identifying part (a tab title with the same long prefix across every tab, a path) can trade
/// the head for the tail. Same contract as [`elide_to_width`]: `measure` is the caller's
/// renderer measurement, the ellipsis is part of the budget, and when even the ellipsis does not
/// fit the result is empty rather than an overflowing glyph.
pub fn elide_start_to_width<'a>(
    text: &'a str,
    max_width: u32,
    measure: &mut dyn FnMut(&str) -> u32,
) -> Cow<'a, str> {
    if measure(text) <= max_width {
        return Cow::Borrowed(text);
    }
    if max_width == 0 || measure(ELLIPSIS) > max_width {
        return Cow::Borrowed("");
    }

    let char_count = text.chars().count();
    let mut cursor = CharCursor::new(text);
    let mut candidate = String::with_capacity(text.len() + ELLIPSIS.len());
    let mut low = 0usize;
    let mut high = char_count;
    while low < high {
        let mid = (low + high).div_ceil(2);
        // Keep the last `mid` characters, so the suffix starts that many characters from the end.
        let start = cursor.byte_index_of(char_count - mid);
        candidate.clear();
        candidate.push('\u{2026}');
        candidate.push_str(&text[start..]);
        if measure(&candidate) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }

    if low == char_count {
        return Cow::Borrowed(text);
    }
    let start = cursor.byte_index_of(char_count - low);
    candidate.clear();
    candidate.push('\u{2026}');
    candidate.push_str(&text[start..]);
    Cow::Owned(candidate)
}

/// The x at which an inline IME composition starts, clamped into the text box it follows.
///
/// # Why this is shared rather than five local spellings
///
/// The controls that paint a query and then the uncommitted composition after it (`cascader`,
/// `tree_find_bar`, `grid_find_bar`, `find_bar`, `emoji_picker`) each derived the anchor themselves,
/// and each bounded it differently: one clamped to the field's right edge (which put the composition
/// under the field's trailing chevron), two did not clamp at all (which put it past the control's
/// edge, where the parent's clip erased a composition the user was still typing), and one anchored
/// after the elided text but let the composition's own width overflow the band. One rule, stated
/// once: the composition starts where the text it follows ends, and never outside `text_box`.
///
/// `painted_width` is the width of what is **actually drawn**. An elided query is narrower than its
/// string, so a caller that draws through [`elide_to_width_into`] passes the elided width; a caller
/// whose renderer elides internally can only pass the un-elided width, and this clamp is then the
/// bound that keeps the result inside the box.
///
pub fn composition_x(painted_width: i32, text_box: Rect) -> i32 {
    // `min`/`max` rather than `clamp`, which panics when its range is inverted: a caller computing
    // `text_box` from a zero-width field is a degenerate box, not a programming error.
    (text_box.x + painted_width).min(text_box.right()).max(text_box.x)
}

/// Shortens `text` so its measured width fits `max_width`, keeping the head.
///
/// `measure` is the caller's renderer measurement (for example
/// [`crate::render::RenderContext::measure_text`]); keeping it a callback means this
/// primitive serves both the paint path and the pre-layout path without importing a
/// backend. The ellipsis is included in the budget, and the largest fitting prefix is
/// found by binary search over character boundaries — never bytes, so a CJK or emoji
/// label cannot be cut mid-character.
///
/// Returns the input borrowed when it already fits. When even the ellipsis is wider
/// than `max_width`, returns an empty borrowed slice: the honest answer is "nothing
/// fits", not a glyph that overflows the box.
pub fn elide_to_width<'a>(
    text: &'a str,
    max_width: u32,
    measure: &mut dyn FnMut(&str) -> u32,
) -> Cow<'a, str> {
    if measure(text) <= max_width {
        return Cow::Borrowed(text);
    }
    if max_width == 0 || measure(ELLIPSIS) > max_width {
        return Cow::Borrowed("");
    }

    let char_count = text.chars().count();
    let mut cursor = CharCursor::new(text);
    // The same single buffer discipline as `elide_middle_to_width`: each probe clears it, and the
    // final `Owned` result is that buffer filled one last time.
    let mut candidate = String::with_capacity(text.len() + ELLIPSIS.len());
    let mut low = 0usize;
    let mut high = char_count;
    while low < high {
        let mid = (low + high).div_ceil(2);
        let end = cursor.byte_index_of(mid);
        candidate.clear();
        candidate.push_str(&text[..end]);
        candidate.push('\u{2026}');
        if measure(&candidate) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }

    if low == char_count {
        // The full text measured wider above, so a fitting prefix cannot own every
        // character; this arm is defensive and keeps the borrow contract total.
        return Cow::Borrowed(text);
    }
    let end = cursor.byte_index_of(low);
    candidate.clear();
    candidate.push_str(&text[..end]);
    candidate.push('\u{2026}');
    Cow::Owned(candidate)
}

/// [`elide_to_width`] writing its result into a caller-owned buffer.
///
/// Returns `true` when the text did **not** fit and the elided form is in `out`; `false` means it
/// fits whole and `out` is empty, so the caller should draw `text`. The pair exists because the
/// `Cow` form has to own a `String` whenever it elides, which is one allocation per drawn label
/// per frame — measured as `mac_toolbar` allocating in a steady-state frame by
/// `tests/key_normalization_allocations.rs`. A paint path that keeps `out` between frames pays
/// nothing: `clear()` keeps the capacity, and the binary-search probes write into the same buffer
/// they finish in.
///
/// The search is identical to [`elide_to_width`]'s — character boundaries only, ellipsis inside the
/// budget — so the two always agree on the string that is drawn.
pub fn elide_to_width_into(
    text: &str,
    max_width: u32,
    measure: &mut dyn FnMut(&str) -> u32,
    out: &mut String,
) -> bool {
    if measure(text) <= max_width {
        out.clear();
        return false;
    }
    out.clear();
    if max_width == 0 || measure(ELLIPSIS) > max_width {
        return true;
    }

    let char_count = text.chars().count();
    let mut cursor = CharCursor::new(text);
    let mut low = 0usize;
    let mut high = char_count;
    while low < high {
        let mid = (low + high).div_ceil(2);
        let end = cursor.byte_index_of(mid);
        out.clear();
        out.push_str(&text[..end]);
        out.push('\u{2026}');
        if measure(out.as_str()) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }

    if low == char_count {
        // Defensive, as in `elide_to_width`: the full text measured wider above, so a fitting
        // prefix cannot own every character.
        out.clear();
        return false;
    }
    let end = cursor.byte_index_of(low);
    out.clear();
    out.push_str(&text[..end]);
    out.push('\u{2026}');
    true
}

/// Splits `text` into visual lines of at most `max_chars` characters.
///
/// Returns **byte** ranges into `text`, excluding the newline separators. An empty
/// line (including the line after a trailing newline) is reported as an empty range,
/// so a caller can draw the blank row it represents. `max_chars == 0` means "no
/// wrapping": the whole string is one range.
///
/// The split is greedy and respects existing `\n` breaks. Character counting is done
/// with `char_indices`, and each range ends after a complete character, so slicing the
/// returned ranges can never split UTF-8.
pub fn wrap_char_ranges(text: &str, max_chars: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    if max_chars == 0 {
        out.push(0..text.len());
        return out;
    }

    let mut paragraph_start = 0usize;
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            out.push(paragraph_start..paragraph_start);
        } else {
            let mut line_start = 0usize;
            let mut count = 0usize;
            for (index, ch) in paragraph.char_indices() {
                count += 1;
                if count == max_chars {
                    let end = index + ch.len_utf8();
                    out.push(paragraph_start + line_start..paragraph_start + end);
                    line_start = end;
                    count = 0;
                }
            }
            if line_start < paragraph.len() {
                out.push(paragraph_start + line_start..paragraph_start + paragraph.len());
            }
        }
        paragraph_start += paragraph.len() + 1;
    }
    out
}

/// Splits `text` into visual lines no wider than `max_width` **pixels**.
///
/// Returns **byte** ranges into `text`, excluding the separators. The contract matches
/// [`wrap_char_ranges`] exactly, so a caller can swap one for the other based on whether
/// it has a renderer to measure with: existing `\n` breaks are honoured, an empty line is
/// reported as an empty range, and `max_width == 0` means "no wrapping".
///
/// # Why this is shared
///
/// Word wrapping needs a measurement callback, so every control that wraps has to carry
/// the same greedy loop. `empty_state` carried a private copy; the two tab controls
/// carried character-budget variants. The greedy rule itself is subtle in three places,
/// and all three are what this implementation names once:
///
/// * a word that overflows moves to the next line **whole**, so a line never starts with
///   the tail of the previous word;
/// * a single word wider than the line is broken at a character boundary — never a byte
///   — because otherwise the line overflows anyway and the clip is silent;
/// * trailing spaces at a break are not part of the emitted range, so a caller's ink
///   bounds do not include a space that is invisible on screen.
///
/// `measure` is the caller's renderer measurement (for example
/// [`crate::render::RenderContext::measure_text`]). Keeping it a callback means the paint
/// path and a pre-layout path share one implementation without importing a backend.
pub fn wrap_to_width<'a>(
    text: &'a str,
    max_width: u32,
    measure: &mut dyn FnMut(&str) -> u32,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    if max_width == 0 {
        out.push(0..text.len());
        return out;
    }

    let mut paragraph_base = 0usize;
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            out.push(paragraph_base..paragraph_base);
        } else {
            wrap_paragraph(paragraph, paragraph_base, max_width, measure, &mut out);
        }
        paragraph_base += paragraph.len() + 1;
    }
    out
}

/// Appends the wrapped line ranges of one `\n`-free paragraph.
///
/// Split from [`wrap_to_width`] so the paragraph bookkeeping (absolute byte offsets) and
/// the greedy fit (word and character boundaries) are two readable steps rather than one
/// nested loop.
fn wrap_paragraph(
    paragraph: &str,
    paragraph_base: usize,
    max_width: u32,
    measure: &mut dyn FnMut(&str) -> u32,
    out: &mut Vec<Range<usize>>,
) {
    let mut line_start: Option<usize> = None;
    let mut line_end = 0usize;
    // The measured width of the line so far (G-319). The fit test used to re-measure the whole
    // line from its start for every candidate word — O(words²) measured bytes for one line,
    // which long wrapped lines paid on every frame. Keeping the running total means each word
    // measures only the segment not yet measured: the separating spaces plus itself. For a
    // measurement that adds up over glyphs — the renderer's own is a sum of advances — the
    // segments partition the line exactly, so the total equals the whole-line measure and
    // every break lands where it did before (`mixed_width_wrapping_matches_the_line_start_measure`).
    let mut line_width = 0u32;

    for word in word_ranges(paragraph) {
        let (word_start, word_end) = (word.start, word.end);
        if let Some(start) = line_start {
            let tail_width = measure(&paragraph[line_end..word_end]);
            if line_width.saturating_add(tail_width) <= max_width {
                line_end = word_end;
                line_width += tail_width;
                continue;
            }
            // The word does not fit beside the current line: emit the line and start a
            // new one. The emitted range already excludes the separating space because
            // `line_end` is the end of the previous *word*.
            out.push(paragraph_base + start..paragraph_base + line_end);
        }

        // A new line starts here. If the word fits on its own, it is the line so far;
        // a later word may still join it.
        let word_width = measure(&paragraph[word_start..word_end]);
        if word_width <= max_width {
            line_start = Some(word_start);
            line_end = word_end;
            line_width = word_width;
            continue;
        }

        // The word alone is wider than the line. Break it at character boundaries so
        // the result is drawable, leaving the final chunk open for the next word.
        let mut chunk_start = word_start;
        let mut chunk_end = word_start;
        for (offset, ch) in paragraph[word_start..word_end].char_indices() {
            let end = word_start + offset + ch.len_utf8();
            // `chunk_end > chunk_start` guarantees progress: at least one character is
            // kept even when a single glyph is wider than the whole line.
            if chunk_end > chunk_start && measure(&paragraph[chunk_start..end]) > max_width {
                out.push(paragraph_base + chunk_start..paragraph_base + chunk_end);
                chunk_start = word_start + offset;
            }
            chunk_end = end;
        }
        line_start = Some(chunk_start);
        line_end = chunk_end;
        // The open chunk is this line's measured content; measure it once so the next word's
        // tail comparison starts from the right total. This runs once per word wider than the
        // line, not once per line.
        line_width = measure(&paragraph[chunk_start..chunk_end]);
    }

    if let Some(start) = line_start {
        out.push(paragraph_base + start..paragraph_base + line_end);
    }
}

/// The byte ranges of the non-space runs in `text`, as a cursor rather than a `Vec`.
///
/// `wrap_paragraph` runs from [`wrap_to_width`], which every wrapping control calls **every
/// frame**; materialising the runs made each paragraph cost one heap allocation on top of the
/// result `Vec` (ENG-A5). The scan is the previous one, byte for byte.
///
/// Splitting on ASCII spaces is safe at any byte offset, so no character-boundary
/// arithmetic is needed here; a run that contains a multi-byte character is still a
/// whole-character range because its ends are at space positions.
fn word_ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let bytes = text.as_bytes();
    let mut cursor = 0usize;
    core::iter::from_fn(move || {
        while cursor < bytes.len() && bytes[cursor] == b' ' {
            cursor += 1;
        }
        let start = cursor;
        while cursor < bytes.len() && bytes[cursor] != b' ' {
            cursor += 1;
        }
        (start < cursor).then_some(start..cursor)
    })
}

/// Removes the selected range from `text`, returning the caret position to place.
///
/// `selection` is the ordered range a control's own `selection_range` reported. The ends are
/// floored to character boundaries again here so the helper is total even for a caller that built
/// the range from offsets it did not clamp — the same rule the three text controls had copied
/// three times (WDGT-11). Returns `None` when there is no selection; the caller still clears its
/// anchor, because an absent range and a collapsed one are the same state.
pub(crate) fn replace_selected_range(
    text: &mut String,
    selection: Option<(usize, usize)>,
) -> Option<usize> {
    let (start, end) = selection?;
    let len = text.len();
    let start = floor_char_boundary(text, start.min(len));
    let end = floor_char_boundary(text, end.min(len));
    let (start, end) = if start < end { (start, end) } else { (end, start) };
    text.replace_range(start..end, "");
    Some(start)
}

/// The first visible row after scrolling so `caret_row` is inside a `visible`-row viewport.
///
/// This is the `TextArea`/`TextEdit` scroll-follow rule, which had two copies that differed only in
/// the field names (WDGT-11). A zero-height viewport returns the current origin rather than the
/// `caret_row + 1` the arithmetic would otherwise produce, which put the caret just off screen.
pub(crate) fn first_visible_row_for(
    caret_row: usize,
    first_visible: usize,
    visible: usize,
) -> usize {
    if visible == 0 {
        return first_visible;
    }
    if caret_row < first_visible {
        caret_row
    } else if caret_row >= first_visible + visible {
        caret_row + 1 - visible
    } else {
        first_visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The `alloc_frugal` profiles have no `std` prelude, so this test's `Vec` must be named.
    use crate::compat::Vec;

    #[test]
    fn ascii_boundaries_are_identity() {
        let text = "hello";
        for i in 0..=text.len() {
            assert_eq!(floor_char_boundary(text, i), i);
        }
    }

    #[test]
    fn index_past_the_end_clamps_to_the_length() {
        assert_eq!(floor_char_boundary("hello", 5), 5);
        assert_eq!(floor_char_boundary("hello", 99), 5);
        assert_eq!(floor_char_boundary("", 0), 0);
        assert_eq!(floor_char_boundary("", 7), 0);
    }

    #[test]
    fn interior_indices_land_on_a_real_boundary() {
        // 'é' is two bytes (0xC3 0xA9); '世' is three (0xE4 0xB8 0x96).
        // Valid boundaries are therefore 0, 1, 3, 6, 7.
        let text = "aé世b";
        assert_eq!(text.len(), 7);
        // Every offset must yield a sliceable prefix.
        for i in 0..=text.len() {
            let boundary = floor_char_boundary(text, i);
            assert!(boundary <= i, "must round down, got {boundary} for {i}");
            assert!(text.is_char_boundary(boundary));
        }
        assert_eq!(floor_char_boundary(text, 2), 1); // inside 'é'
        assert_eq!(floor_char_boundary(text, 3), 3); // start of '世'
        assert_eq!(floor_char_boundary(text, 5), 3); // inside '世'
        assert_eq!(floor_char_boundary(text, 6), 6); // start of 'b'
    }

    #[test]
    fn astral_characters_are_not_split() {
        // An emoji is four bytes; every offset inside it must round to its start.
        let text = "🎉";
        assert_eq!(text.len(), 4);
        for i in 0..4 {
            assert_eq!(floor_char_boundary(text, i), 0, "offset {i} is inside the emoji");
        }
        assert_eq!(floor_char_boundary(text, 4), 4);
    }

    #[test]
    fn every_prefix_of_a_multibyte_string_is_sliceable() {
        let text = "héllo wörld 世界 🎉";
        for i in 0..=text.len() + 3 {
            let _ = &text[..floor_char_boundary(text, i)];
        }
    }

    /// The two stepping helpers round-trip on every character of a mixed string.
    ///
    /// # What this pins
    ///
    /// Four controls used to step the caret with their own copy of this arithmetic, and one of them
    /// stepped back a byte instead of scanning. Unifying them is only safe if the shared answer is
    /// the same for every input, so this walks a string containing a 1-, 2-, 3- and 4-byte character
    /// and asserts both directions land exactly on the neighbouring boundaries — including that a
    /// caret at the end cannot step out of the value.
    #[test]
    fn character_stepping_visits_every_boundary_exactly_once() {
        let text = "aé世🎉b";
        let boundaries: Vec<usize> =
            text.char_indices().map(|(index, _)| index).chain([text.len()]).collect();
        assert_eq!(boundaries, vec![0, 1, 3, 6, 10, 11], "the fixture's boundaries");

        for pair in boundaries.windows(2) {
            assert_eq!(next_char_boundary(text, pair[0]), pair[1], "forward from {}", pair[0]);
            assert_eq!(previous_char_boundary(text, pair[1]), pair[0], "back from {}", pair[1]);
        }
        // The ends are total: no offset can step outside the value.
        assert_eq!(previous_char_boundary(text, 0), 0);
        assert_eq!(next_char_boundary(text, text.len()), text.len());
        assert_eq!(next_char_boundary(text, text.len() + 99), text.len());
        assert_eq!(previous_char_boundary(text, text.len() + 99), 10);

        // An offset inside a character rounds down before stepping, exactly as the caret placement
        // that produced it does.
        assert_eq!(previous_char_boundary(text, 2), 0, "offset 2 is inside 'é'");
        assert_eq!(next_char_boundary(text, 2), 3, "and stepping forward leaves that character");
        assert_eq!(previous_char_boundary("", 0), 0);
        assert_eq!(next_char_boundary("", 0), 0);
    }

    /// The selection-removal helper is the one implementation TextArea/TextEdit share (WDGT-11).
    #[test]
    fn removing_a_selection_returns_the_caret_and_respects_boundaries() {
        let mut text = String::from("aé世b");
        // Select "é世" (bytes 1..6), passed in reverse order as a control may report it.
        assert_eq!(replace_selected_range(&mut text, Some((6, 1))), Some(1));
        assert_eq!(text, "ab");

        let mut untouched = String::from("abc");
        assert_eq!(replace_selected_range(&mut untouched, None), None);
        assert_eq!(untouched, "abc", "no selection leaves the value alone");
    }

    /// The scroll-follow rule is shared by both multi-line controls; check its three outcomes.
    #[test]
    fn the_caret_row_is_brought_into_the_viewport() {
        assert_eq!(first_visible_row_for(2, 5, 3), 2, "above the viewport scrolls up");
        assert_eq!(first_visible_row_for(9, 5, 3), 7, "below it scrolls just enough");
        assert_eq!(first_visible_row_for(6, 5, 3), 5, "inside it leaves the origin alone");
        assert_eq!(first_visible_row_for(6, 5, 0), 5, "a zero-height viewport keeps the origin");
    }

    /// End elision counts characters, borrows fitting text, and never splits a glyph.
    #[test]
    fn end_elision_respects_the_character_budget() {
        assert!(matches!(elide_end("hello", 5), Cow::Borrowed("hello")));
        assert_eq!(elide_end("hello world", 8), "hello w\u{2026}");
        assert_eq!(elide_end("hello", 1), "\u{2026}");
        assert_eq!(elide_end("hello", 0), "\u{2026}");
        // 7 characters, 21 bytes: a byte budget would keep only two of them.
        assert_eq!(
            elide_end("\u{4e16}\u{754c}\u{4f60}\u{597d}\u{4e16}\u{754c}\u{4f60}", 5),
            "\u{4e16}\u{754c}\u{4f60}\u{597d}\u{2026}"
        );
        assert_eq!(elide_end("\u{e9}\u{4e16}\u{1f389}", 2), "\u{e9}\u{2026}");
    }

    /// Middle elision keeps both identifying ends and is symmetric about the budget.
    #[test]
    fn middle_elision_keeps_both_ends() {
        assert!(matches!(elide_middle("abc", 3), Cow::Borrowed("abc")));
        assert_eq!(elide_middle("abcdefghij", 6), "abc\u{2026}ij");
        assert_eq!(elide_middle("abcdefghij", 5), "ab\u{2026}ij");
        assert_eq!(elide_middle("abc", 1), "\u{2026}");
        assert_eq!(
            elide_middle("/Users/alice/Desktop/workspace/file.rs", 14),
            "/Users/\u{2026}ile.rs"
        );
    }

    /// Width elision uses the supplied measurement and the same character boundaries.
    #[test]
    fn width_elision_finds_the_largest_fitting_prefix() {
        // One unit per character, so the budget is easy to reason about.
        let mut measure = |value: &str| value.chars().count() as u32;
        assert_eq!(elide_to_width("abcdef", 6, &mut measure), "abcdef");
        assert_eq!(elide_to_width("abcdef", 4, &mut measure), "abc\u{2026}");
        assert_eq!(elide_to_width("abcdef", 1, &mut measure), "\u{2026}");
        assert_eq!(elide_to_width("abcdef", 0, &mut measure), "");
        // A width budget of 3 keeps two characters plus the ellipsis.
        assert_eq!(
            elide_to_width("\u{4e16}\u{754c}\u{4f60}\u{597d}", 3, &mut measure),
            "\u{4e16}\u{754c}\u{2026}"
        );
    }

    /// An inline composition follows its text but never leaves the box it belongs to.
    ///
    /// # Why the clamp is the assertion
    ///
    /// The controls that paint a composition anchored at `text_box.x + query_width` bounded it
    /// inconsistently — two not at all, so a long query put the composition outside the control,
    /// where the parent's clip erased text the user was still typing. Three cases matter: a short
    /// query (the anchor is exactly where the text ends), a long one (it pins to the right edge
    /// instead of running past it), and a degenerate box (it stays at the box's left edge rather
    /// than panicking the way an inverted `clamp` would).
    #[test]
    fn a_composition_anchor_follows_its_text_and_stays_inside_the_box() {
        let text_box = Rect::new(10, 0, 100, 20);

        assert_eq!(composition_x(0, text_box), 10, "no text before it: the box's own origin");
        assert_eq!(composition_x(40, text_box), 50, "the anchor is where the text ends");
        assert_eq!(composition_x(100, text_box), 110, "exactly filling the box still fits");
        assert_eq!(composition_x(500, text_box), 110, "a longer query pins to the right edge");

        // A degenerate box (a zero-width field) reports its own origin rather than panicking.
        let empty = Rect::new(7, 0, 0, 20);
        assert_eq!(composition_x(30, empty), 7);
    }

    /// Wrapping reports byte ranges, preserves explicit newlines, and keeps blank lines.
    #[test]
    fn wrapping_returns_byte_ranges_on_character_boundaries() {
        assert_eq!(wrap_char_ranges("abcdef", 3), vec![0..3, 3..6]);
        assert_eq!(wrap_char_ranges("ab\ncd", 2), vec![0..2, 3..5]);
        assert_eq!(wrap_char_ranges("ab\n", 2), vec![0..2, 3..3]);
        assert_eq!(wrap_char_ranges("", 4), vec![0..0]);
        assert_eq!(wrap_char_ranges("a\u{e9}\u{4e16}\u{1f389}b", 2), vec![0..3, 3..10, 10..11]);
        // No wrapping bound means one range for the whole value.
        assert_eq!(wrap_char_ranges("ab\ncd", 0), vec![0..5]);

        let ranges = wrap_char_ranges("\u{4e16}\u{754c}\u{4f60}\u{597d}", 2);
        for range in ranges {
            assert!("\u{4e16}\u{754c}\u{4f60}\u{597d}".is_char_boundary(range.start));
            assert!("\u{4e16}\u{754c}\u{4f60}\u{597d}".is_char_boundary(range.end));
        }
    }

    /// Start elision keeps the identifying tail and never splits a glyph.
    #[test]
    fn start_elision_keeps_the_tail() {
        assert!(matches!(elide_start("hello", 5), Cow::Borrowed("hello")));
        assert_eq!(elide_start("hello world", 8), "\u{2026}o world");
        assert_eq!(elide_start("hello", 1), "\u{2026}");
        assert_eq!(elide_start("hello", 0), "\u{2026}");
        // `aé世🎉` is 4 characters across 10 bytes; a byte budget would cut mid-glyph.
        assert_eq!(elide_start("a\u{e9}\u{4e16}\u{1f389}", 2), "\u{2026}\u{1f389}");
    }

    /// The mode dispatcher maps every variant to its primitive and never shortens `None`.
    ///
    /// This is the API a control with an exposed elide mode calls, so the variants must
    /// stay distinguishable: a dispatcher that silently treated `Start` as `End` would
    /// leave a file name showing its directory prefix and hiding its own name.
    #[test]
    fn the_elide_mode_dispatches_to_distinct_endings() {
        let long = "abcdefghij";
        assert_eq!(elide(long, 4, ElideMode::End), "abc\u{2026}");
        assert_eq!(elide(long, 4, ElideMode::Middle), "ab\u{2026}j");
        assert_eq!(elide(long, 4, ElideMode::Start), "\u{2026}hij");
        assert!(matches!(elide(long, 4, ElideMode::None), Cow::Borrowed(value) if value == long));

        assert!(ElideMode::End.removes_text());
        assert!(ElideMode::Start.removes_text());
        assert!(!ElideMode::None.removes_text());
    }

    /// Middle width elision keeps both ends within the measured budget.
    #[test]
    fn middle_width_elision_keeps_the_head_and_the_tail() {
        let mut measure = |value: &str| value.chars().count() as u32;
        assert_eq!(elide_middle_to_width("abcdef", 6, &mut measure), "abcdef");
        assert_eq!(elide_middle_to_width("abcdef", 4, &mut measure), "ab\u{2026}f");
        assert_eq!(elide_middle_to_width("abcdef", 1, &mut measure), "\u{2026}");
        assert_eq!(elide_middle_to_width("abcdef", 0, &mut measure), "");
    }

    /// Width wrapping breaks at spaces, honours explicit newlines and starts no line
    /// with a space.
    #[test]
    fn width_wrapping_breaks_at_word_boundaries() {
        // One pixel per character, measured exactly like a monospace face.
        let mut measure = |value: &str| value.chars().count() as u32;
        let lines = |text: &str, width: u32, measure: &mut dyn FnMut(&str) -> u32| {
            wrap_to_width(text, width, measure)
                .into_iter()
                .map(|range| String::from(&text[range]))
                .collect::<Vec<_>>()
        };

        assert_eq!(
            lines("one two three", 7, &mut measure),
            vec!["one two", "three"],
            "a word moves whole rather than being split at the break"
        );
        assert_eq!(lines("ab\ncd", 10, &mut measure), vec!["ab", "cd"], "explicit breaks survive");
        assert_eq!(
            lines("ab\n", 10, &mut measure),
            vec!["ab", ""],
            "a blank trailing line is kept"
        );
        assert_eq!(lines("", 10, &mut measure), vec![""], "an empty value is one empty line");
        assert_eq!(wrap_to_width("ab\ncd", 0, &mut measure), vec![0..5], "zero means no wrapping");
        assert_eq!(lines("a  b", 10, &mut measure), vec!["a  b"], "inner spaces are preserved");

        for range in wrap_to_width("\u{4e16}\u{754c} \u{4f60}\u{597d}", 4, &mut measure) {
            assert!("\u{4e16}\u{754c} \u{4f60}\u{597d}".is_char_boundary(range.start));
            assert!("\u{4e16}\u{754c} \u{4f60}\u{597d}".is_char_boundary(range.end));
        }
    }

    /// The incremental fit (G-319) breaks mixed-width text exactly where the whole-line
    /// re-measure did.
    ///
    /// The fixed implementation keeps the line's running width and measures only each new
    /// word's segment (the spaces plus the word); the break decisions these goldens pin were
    /// derived from the previous behaviour of re-measuring from the line start for every
    /// candidate word. With a measurement that adds up over glyphs — every renderer's advance
    /// sum, and the per-character table here — the two are the same numbers, so the goldens
    /// hold for both. The cases cover a word accepted onto a line, a tail rejected, a word
    /// wider than the line split at character boundaries (ASCII and multi-byte), and an exact
    /// fit at the boundary.
    #[test]
    fn mixed_width_wrapping_matches_the_line_start_measure() {
        // A face whose glyphs do not all measure the same: narrow `i`, wide `W`, CJK double-wide.
        fn mixed(value: &str) -> u32 {
            value
                .chars()
                .map(|ch| match ch {
                    'i' => 1,
                    'W' => 7,
                    '\u{4e16}'..='\u{9fff}' => 10,
                    _ => 3,
                })
                .sum()
        }
        fn lines(text: &str, width: u32) -> Vec<&str> {
            wrap_to_width(text, width, &mut mixed).into_iter().map(|range| &text[range]).collect()
        }

        assert_eq!(
            lines("ii WW iii", 10),
            vec!["ii", "W", "W", "iii"],
            "`WW` overflows the line and splits; the reopened line then rejects `iii`'s tail"
        );
        assert_eq!(
            lines("i WW i", 12),
            vec!["i", "W", "W i"],
            "the over-long word's split emits its first half, and the open chunk still accepts a following narrow word"
        );
        assert_eq!(
            lines("WiW iii", 15),
            vec!["WiW", "iii"],
            "a word that exactly fills the line leaves no room for the next tail"
        );
        assert_eq!(
            lines("\u{4e16}\u{754c} WW", 13),
            vec!["\u{4e16}", "\u{754c}", "W", "W"],
            "multi-byte words split on character boundaries, never on bytes"
        );

        // Whatever the input, the contract the goldens pin holds: no line is wider than the
        // budget, no emitted line starts with a separating space, and every range slices.
        for text in ["ii WW iii", "i WW i", "WiW iii", "\u{4e16}\u{754c} WW"] {
            for range in wrap_to_width(text, 13, &mut mixed) {
                let line = &text[range.clone()];
                assert!(mixed(line) <= 13, "{line:?} exceeds the width budget");
                assert!(!line.starts_with(' '), "{line:?} starts with a separating space");
                assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
            }
        }
    }

    /// Byte counts trimmed to whole characters, selection kept and moved with the edit.
    #[test]
    fn surrounding_delete_trims_to_characters_and_keeps_the_selection() {
        let mut text = String::from("你好世界");
        let mut cursor = "你好".len();
        let mut anchor = None;
        let edit = delete_surrounding_text(&mut text, &mut cursor, &mut anchor, 3, 3)
            .expect("one character on each side is deleted");
        assert_eq!(text, "你界");
        assert_eq!(edit.offset, 3);
        assert_eq!(edit.removed, "好世");
        assert_eq!(edit.inserted, "");
        assert_eq!(cursor, 3, "the caret stays where the deleted bytes were");
        assert_eq!(anchor, None);

        // A byte count that cannot fit a whole character deletes nothing.
        let mut short = String::from("你好");
        let mut cursor = "你".len();
        let mut anchor = None;
        assert!(delete_surrounding_text(&mut short, &mut cursor, &mut anchor, 1, 0).is_none());
        assert_eq!(short, "你好");
        assert_eq!(cursor, "你".len());

        // The selection is excluded and stays selected over the same characters.
        let mut text = String::from("abcdef");
        let mut cursor = 4;
        let mut anchor = Some(2);
        let edit = delete_surrounding_text(&mut text, &mut cursor, &mut anchor, 1, 1)
            .expect("bytes on both sides are deleted");
        assert_eq!(text, "acdf");
        assert_eq!(edit.offset, 1);
        assert_eq!(edit.removed, "bcde");
        assert_eq!(edit.inserted, "cd");
        assert_eq!((anchor, cursor), (Some(1), 3), "the selection moves with its characters");

        // A caret at the selection's left edge stays attached to that end.
        let mut text = String::from("abcdef");
        let mut cursor = 2;
        let mut anchor = Some(4);
        assert!(delete_surrounding_text(&mut text, &mut cursor, &mut anchor, 1, 1).is_some());
        assert_eq!(text, "acdf");
        assert_eq!((cursor, anchor), (1, Some(3)));
    }

    /// A single word wider than the line is broken at character boundaries.
    ///
    /// Without this the line would simply overflow its box, which the caller's clip
    /// hides — the failure mode is silent, so the rule needs its own assertion.
    #[test]
    fn an_over_long_word_is_split_on_character_boundaries() {
        let mut measure = |value: &str| value.chars().count() as u32;
        let text = "abcdefgh";
        let lines: Vec<&str> =
            wrap_to_width(text, 3, &mut measure).into_iter().map(|range| &text[range]).collect();
        assert_eq!(lines, vec!["abc", "def", "gh"]);

        // Every split is sliceable for a value that is not ASCII either.
        let text = "\u{4e16}\u{754c}\u{4f60}\u{597d}";
        let ranges = wrap_to_width(text, 2, &mut measure);
        for range in &ranges {
            assert!(text.is_char_boundary(range.start));
            assert!(text.is_char_boundary(range.end));
            assert!(range.end > range.start, "each line makes progress");
        }
        assert_eq!(ranges.len(), 2, "four characters at two per line is two lines");
    }
}
