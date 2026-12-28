// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Common widget contract implemented by all widget models.

use super::{BaseWidget, WidgetKind};
use crate::compat::{format, Any, String, ToString, Vec};
use crate::core::{Color, Font, ObjectId, Point, Rect, Size};
use crate::event::{Event, EventHandler};
use crate::platform::accessibility::AccessibleRole;
use crate::signal::{ConnectionScope, GenericSignal, Signal1};
use crate::style::css::CssParser;
use crate::style::{Margin, Padding, WidgetStyle};

/// Where a control inserts text, as a native input method needs to know it.
///
/// A platform IME places its candidate window beside the insertion point, so the host has to
/// answer two facts about the focused control: the caret's rectangle in window coordinates and,
/// when the control edits a byte-indexed string, the caret's byte offset. A control without a
/// text insertion point reports `None` for the whole query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputMethodQuery {
    /// The caret's rectangle in window logical coordinates.
    pub caret_rect: Rect,
    /// The caret's byte offset into the editable text, when the control has one.
    pub caret_byte: Option<usize>,
}

/// Resolves one `a11y.state.*` catalogue word, falling back to the English token.
///
/// A build without the `i18n` feature returns the key verbatim, and a description that
/// reads `a11y.state.checked` would be worse than the plain word it replaces — so the
/// fallback is chosen here instead of leaking the key.
fn a11y_state_word(key: &str, fallback: &str) -> String {
    #[cfg(feature = "i18n")]
    {
        let translated = crate::translate_key(key);
        if translated != key {
            return translated;
        }
    }
    let _ = key;
    String::from(fallback)
}

/// Turns a Rust variant spelling into the words a person reads.
///
/// The accessibility fallback used `format!("{:?}", kind)` verbatim, so an unnamed control was
/// announced as `CheckBox` / `LCDNumber` — an identifier, not a label. The rule here is the one
/// the rest of the UI uses: a capital starts a word, including the `L`/`N` inside an acronym.
fn humanize_variant_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 8);
    let mut previous: Option<char> = None;
    let mut chars = name.chars().peekable();
    while let Some(current) = chars.next() {
        if let Some(previous) = previous {
            let starts_word = current.is_uppercase()
                && (previous.is_lowercase()
                    || previous.is_ascii_digit()
                    // An acronym ending where a normal word begins: `LCDNumber` -> `LCD Number`.
                    || (previous.is_uppercase()
                        && chars.peek().is_some_and(|next| next.is_lowercase())));
            if starts_word {
                out.push(' ');
            }
        }
        out.push(current);
        previous = Some(current);
    }
    out
}

/// The first bool-valued property among `names`, in order.
///
/// Controls publish the same state under more than one spelling (`checked` and the dialog family's
/// `check_box_checked`), and the description used to read exactly one of them, so the other was
/// silently dropped from what assistive technology announced.
fn first_bool_property(
    properties: &dyn crate::widget::capability::WidgetProperties,
    names: &[&str],
) -> Option<bool> {
    names.iter().find_map(|name| match properties.get(name) {
        Ok(crate::widget::capability::CapabilityValue::Bool(value)) => Some(value),
        _ => None,
    })
}

/// Common widget contract implemented by all widget models.
pub trait Widget: EventHandler + Any {
    /// Returns shared base widget state for default trait delegation.
    ///
    /// Every concrete widget must override this method (all `WidgetKind` variants do). The
    /// default panics instead of silently returning a fake state, so a widget
    /// that forgets the override fails loudly on first use rather than corrupting
    /// geometry/visibility bookkeeping.
    #[track_caller]
    fn base(&self) -> &BaseWidget {
        panic!("Widget::base() not implemented — override in {}", core::any::type_name::<Self>());
    }
    /// Returns mutable base widget state for default trait delegation.
    ///
    /// See [`Widget::base`]; every concrete widget overrides this method.
    #[track_caller]
    fn base_mut(&mut self) -> &mut BaseWidget {
        panic!(
            "Widget::base_mut() not implemented — override in {}",
            core::any::type_name::<Self>()
        );
    }
    /// Get the cursor shape this control wants while the pointer is at `point`.
    ///
    /// A control whose pointer intent depends on *where* it is hovered overrides
    /// this, not [`Self::cursor_icon`]: a code editor is an I-beam over the text and
    /// an arrow over its gutter, minimap and scrollbar, and one shape for the whole
    /// rectangle cannot say that. `point` is in the window's logical coordinates —
    /// the same space a widget's geometry lives in — so a control that owns an
    /// absolute rectangle can hit-test it directly.
    ///
    /// The default is the whole-widget answer, so a control with one intent keeps
    /// implementing [`Self::cursor_icon`] alone.
    fn cursor_icon_at(&self, _point: crate::core::Point) -> crate::platform::CursorIcon {
        self.cursor_icon()
    }
    /// Whether this control currently paints an overlay **outside** its own rectangle.
    ///
    /// An open drop-down list is the case: the control's geometry is the field, while the list
    /// hangs below it. The hit test must let such a control win over a later sibling that happens
    /// to cover the same pixels, or the list is unclickable whenever another control sits under
    /// it. Most controls answer `false`; a popup widget answers for its own open state.
    fn has_open_popup(&self) -> bool {
        false
    }
    /// Reports the insertion point a native IME should anchor its candidate window to.
    ///
    /// A control that edits text overrides this with the caret's measured rectangle and byte
    /// offset. The default is `None`, so a control with no text insertion point pays nothing and
    /// every existing widget keeps its behaviour without an edit.
    fn input_method_query(&self) -> Option<InputMethodQuery> {
        None
    }
    /// Handles a request to show a context menu at `pos`.
    ///
    /// `pos` is in the window's logical coordinates, matching the position carried by
    /// [`crate::event::Event::ContextMenu`]. The default returns `false`, which means "this control has
    /// no menu here": a control that does not override this keeps its previous behaviour exactly.
    ///
    /// # Why the control answers instead of the runtime
    ///
    /// Only the control knows what the menu would contain — the selected text, the tab under the
    /// pointer, the row that was right-clicked. So this hook is where the control turns the request
    /// into its own intent, usually by emitting a signal such as `context_menu_requested`. The host
    /// supplies the menu itself: the library does not impose a menu implementation or a menu UI.
    ///
    /// # Return value
    ///
    /// `true` means the control handled the request and a host should not fall back to a generic
    /// menu. `false` is the honest answer for a point the control does not consider menu-worthy —
    /// for example, a tab strip point that is not on a tab.
    fn context_menu_event(&mut self, pos: Point) -> bool {
        let _ = pos;
        false
    }
    /// Returns this control as a drag source, when a press can begin a cross-control drag.
    ///
    /// The runtime's drag coordinator probes this once per press. The default is `None`, so a
    /// control that is not draggable is unaffected by the drag infrastructure. A control implements
    /// [`crate::event::dnd::DragSource`] and returns `Some(self)` here to opt in.
    fn drag_source_mut(&mut self) -> Option<&mut dyn crate::event::dnd::DragSource> {
        None
    }
    /// Returns this control as a drop target, when it accepts dragged payloads.
    ///
    /// The counterpart of [`Self::drag_source_mut`]. A control implements
    /// [`crate::event::dnd::DropTarget`] and returns `Some(self)` here; the default keeps every
    /// other control exactly as it was.
    fn drop_target_mut(&mut self) -> Option<&mut dyn crate::event::dnd::DropTarget> {
        None
    }
    /// Get cursor shape this control wants while hovered.
    ///
    /// BLUE28 B28.09: intent lives on the control; the runtime dispatches it once per hover
    /// change through `Platform::set_cursor`. The single match here is the default policy for
    /// every widget, so a new control inherits a sensible shape without a second table to sync.
    fn cursor_icon(&self) -> crate::platform::CursorIcon {
        use crate::platform::CursorIcon;
        match self.kind() {
            crate::widget::WidgetKind::Button
            | crate::widget::WidgetKind::CheckBox
            | crate::widget::WidgetKind::RadioButton
            | crate::widget::WidgetKind::ComboBox
            | crate::widget::WidgetKind::ListBox
            | crate::widget::WidgetKind::ProgressBar
            | crate::widget::WidgetKind::Slider
            | crate::widget::WidgetKind::Dropdown => CursorIcon::Pointer,
            crate::widget::WidgetKind::LineEdit
            | crate::widget::WidgetKind::SpinBox
            | crate::widget::WidgetKind::TextArea => CursorIcon::Text,
            // Text entries added after the table was written: an I-beam is the affordance that
            // says "you can type here", and leaving them on the default arrow made a text field
            // the only control whose cursor did not describe it (WGT-F4).
            #[cfg(widgets_unstripped)]
            crate::widget::WidgetKind::TextEdit
            | crate::widget::WidgetKind::RichEdit
            | crate::widget::WidgetKind::SearchBox
            | crate::widget::WidgetKind::SearchBar
            | crate::widget::WidgetKind::MaskedEdit
            | crate::widget::WidgetKind::OtpInput
            | crate::widget::WidgetKind::Mention
            | crate::widget::WidgetKind::AutoCompleteEdit
            | crate::widget::WidgetKind::InplaceEditor
            | crate::widget::WidgetKind::ShortcutEditor => CursorIcon::Text,
            // Selectors and triggers: the pointer says "this opens, picks or runs".
            #[cfg(widgets_unstripped)]
            crate::widget::WidgetKind::Cascader
            | crate::widget::WidgetKind::MultiSelectComboBox
            | crate::widget::WidgetKind::EditableComboBox
            | crate::widget::WidgetKind::FontComboBox
            | crate::widget::WidgetKind::CommandLink
            | crate::widget::WidgetKind::TagInput
            | crate::widget::WidgetKind::RangeSlider
            | crate::widget::WidgetKind::ToggleButton
            | crate::widget::WidgetKind::NumberPicker => CursorIcon::Pointer,
            #[cfg(widgets_unstripped)]
            crate::widget::WidgetKind::Splitter => CursorIcon::ResizeHorizontal,
            crate::widget::WidgetKind::MiniCanvas => CursorIcon::Crosshair,
            #[cfg(widgets_unstripped)]
            crate::widget::WidgetKind::Canvas | crate::widget::WidgetKind::SignaturePad => {
                CursorIcon::Crosshair
            }
            _ => CursorIcon::Default,
        }
    }
    /// Get stable widget id.
    fn id(&self) -> ObjectId {
        self.base().id()
    }
    /// Get widget runtime kind.
    fn kind(&self) -> WidgetKind {
        self.base().kind()
    }
    /// The capability row this concrete control is registered under, when its kind is shared.
    ///
    /// A kind can back several distinct controls — `WidgetKind::VideoPlayer` backs the player and
    /// its chapter panel — and the factory's concrete-type tie-break lives in this crate, so it
    /// cannot name a type from an external package. A control in another package that shares its
    /// kind returns its canonical capability name here; `None` means the kind index is already
    /// unambiguous (or the factory's own tie-break answers).
    fn capability_name(&self) -> Option<&'static str> {
        None
    }
    /// Returns the widget's rectangle, in parent-relative logical coordinates.
    ///
    /// The origin is inclusive and the far edge exclusive, matching
    /// [`Rect::contains_point`]. Coordinates are logical (device-independent)
    /// pixels — divide physical pixels by [`Widget::dpi_scale`] before
    /// comparing the two.
    fn geometry(&self) -> Rect {
        self.base().geometry()
    }
    /// Replaces the widget's geometry (origin and size) in a single call.
    ///
    /// Containers call this during layout. Setting geometry does not by itself
    /// request a redraw; call [`Widget::request_redraw`] if the change must be
    /// presented immediately.
    fn set_geometry(&mut self, geometry: Rect) {
        self.base_mut().set_geometry(geometry);
    }
    /// Deprecated alias for [`Widget::geometry`].
    #[deprecated(since = "0.1.0", note = "Use `geometry()` instead.")]
    fn rect(&self) -> Rect {
        self.geometry()
    }
    /// Deprecated alias for [`Widget::set_geometry`].
    #[deprecated(since = "0.1.0", note = "Use `set_geometry()` instead.")]
    fn set_rect(&mut self, rect: Rect) {
        self.set_geometry(rect);
    }
    /// Returns widget position from its geometry origin.
    fn position(&self) -> Point {
        self.geometry().position()
    }
    /// Returns widget size from its geometry extent.
    fn size(&self) -> Size {
        self.geometry().size()
    }
    /// Updates widget position while preserving size.
    fn set_position(&mut self, position: Point) {
        self.set_geometry(Rect::from_position_size(position, self.size()));
    }
    /// Updates widget size while preserving position.
    fn set_size(&mut self, size: Size) {
        self.set_geometry(Rect::from_position_size(self.position(), size));
    }
    /// Returns minimum size constraint when configured.
    fn min_size(&self) -> Option<Size> {
        self.base().min_size()
    }
    /// Returns maximum size constraint when configured.
    fn max_size(&self) -> Option<Size> {
        self.base().max_size()
    }
    /// Sets minimum size constraint.
    fn set_min_size(&mut self, min_size: Option<Size>) {
        self.base_mut().set_min_size(min_size);
    }
    /// Sets maximum size constraint.
    fn set_max_size(&mut self, max_size: Option<Size>) {
        self.base_mut().set_max_size(max_size);
    }
    /// Returns the parent's object id, or `None` for a root widget.
    ///
    /// This is bookkeeping only: the parent stores a list of child ids in
    /// [`Widget::children`], and the two are kept in sync by
    /// [`Widget::add_child`] / [`Widget::remove_child`].
    fn parent(&self) -> Option<ObjectId> {
        self.base().parent()
    }
    /// Records which widget owns this one, or `None` to detach it. The child
    /// list on the parent is not updated — use [`Widget::add_child`] for that.
    fn set_parent(&mut self, parent: Option<ObjectId>) {
        self.base_mut().set_parent(parent);
    }
    /// Adds a child id to this widget's child list.
    ///
    /// Ids are stored, not widgets: the child is not moved, resized, or
    /// re-parented by this call. Duplicate ids are allowed by the base
    /// implementation, so callers must avoid adding the same child twice.
    fn add_child(&mut self, child: ObjectId) {
        self.base_mut().add_child(child);
    }
    /// Removes a child id from this widget's child list.
    ///
    /// No-op if the id is not present, so removing an already-removed child is
    /// safe.
    fn remove_child(&mut self, child: ObjectId) {
        self.base_mut().remove_child(child);
    }
    /// Returns the ids of this widget's direct children, in insertion order.
    fn children(&self) -> &[ObjectId] {
        self.base().children()
    }

    /// The rectangle this control clips its **descendants** to, if any.
    ///
    /// # Why this lives on the control and not on the painter
    ///
    /// A viewport is a property of the container's content model, not of a particular draw
    /// call: a scroll area shows a window onto content that is larger than the window, and a
    /// page remains clipped by its tab body. The painter cannot infer the box from geometry —
    /// the scroll-bar bands are inside the control's rectangle and must not be covered — so the
    /// container is the only place that knows it.
    ///
    /// The rectangle is in the same absolute coordinate space as [`Widget::geometry`] and the
    /// children's rectangles. `None` means "do not clip", which is the right answer for every
    /// control that does not own a viewport; returning an empty rectangle is a real answer
    /// (nothing of the subtree is visible) and the painter skips it.
    ///
    /// The tree painter applies this to a node's children, never to the node itself: a control
    /// whose content box sits inside its own rectangle would otherwise clip its own chrome.
    fn children_clip(&self) -> Option<Rect> {
        None
    }
    /// The rectangle this control's **own paint and subtree** are confined to, if any.
    ///
    /// [`Widget::children_clip`] confines a container's descendants; this confines the node's own
    /// draw calls as well. The runtime sets it when a host mounted the control as a surface but the
    /// backend could only adopt it into the widget tree
    /// ([`crate::mount_surface`]): a surface is rasterised into a buffer of its own rectangle, so
    /// adopting it must not let an open popup paint outside that rectangle and over a neighbour.
    ///
    /// The default reads the base state, so the runtime can set it through [`Widget::base_mut`] and
    /// every control inherits the answer without implementing anything.
    fn paint_clip(&self) -> Option<Rect> {
        self.base().paint_clip()
    }
    /// This control's paint order among its siblings; higher paints later and hit-tests first.
    ///
    /// The tree painter sorts each sibling list by this value before painting (stable, so equal
    /// values keep declaration order) and the hit test visits the list in reverse, which is what
    /// makes `set_z_index` a real `raise()`/`lower()` rather than a draw-only hint.
    fn z_index(&self) -> i32 {
        self.base().z_index()
    }
    /// Sets this control's paint order among its siblings.
    fn set_z_index(&mut self, z_index: i32) {
        self.base_mut().set_z_index(z_index);
    }
    /// Whether this control consumes wheel input that lands on its **descendants** (C2-D0).
    ///
    /// The router delivers a wheel event to the deepest hit-tested widget and then climbs the
    /// parent chain, offering the event to every ancestor that answers `true` here, until one of
    /// them claims it (see [`crate::widget::runtime::dispatch_wheel_event`]). A control that owns a
    /// scrollable viewport overrides this; a leaf keeps the default so a wheel over ordinary content
    /// passes through to the container it sits in.
    fn accepts_wheel(&self) -> bool {
        false
    }
    /// Whether this control is interested in `event` at all (the event accept/ignore split).
    ///
    /// # Why a predicate rather than a return value
    ///
    /// The router delivers an event to one target and has no way to tell whether a handler
    /// "used" it — `handle_event` returns `()`, and several controls deliberately handle an
    /// event without consuming it. This predicate is the declarative half of that contract that
    /// *can* be answered without changing a hundred handlers: a control that is structurally
    /// uninterested (a label, a spacer, a decorative box) says so here, and the router skips it
    /// and offers the event to its parent instead of letting it disappear into a control that
    /// would have ignored it anyway.
    ///
    /// The default is `true`, so every existing control keeps its current behaviour. A control
    /// overrides this only when it must never claim the event kind it is asked about.
    fn accepts_event(&self, _event: &Event) -> bool {
        true
    }
    /// Whether this control wants to observe a press that lands on one of its **descendants**
    /// (C2-M1).
    ///
    /// A pointer press is delivered to the deepest hit-tested widget only. A container that keeps
    /// its own activation state (the MDI work area raises the sub-window whose content was clicked)
    /// answers `true` here; the router then delivers the same press to the nearest such ancestor as
    /// an *observation* — the target still receives it first and the observer does not take the
    /// event away.
    fn observes_child_press(&self) -> bool {
        false
    }
    /// Show widget.
    fn show(&mut self) {
        self.base_mut().show();
    }
    /// Hide widget.
    fn hide(&mut self) {
        self.base_mut().hide();
    }
    /// Returns `true` if the widget is currently shown (see [`Widget::show`]).
    fn is_visible(&self) -> bool {
        self.base().is_visible()
    }
    /// Sets visibility, equivalent to [`Widget::show`] or [`Widget::hide`].
    /// Hidden widgets are skipped during painting and hit testing; visibility
    /// is independent of enabled state.
    fn set_visible(&mut self, visible: bool) {
        if visible {
            self.show();
        } else {
            self.hide();
        }
    }
    /// Enables or disables the widget.
    ///
    /// Disabling does not hide the widget: it stays painted but is skipped
    /// when events are delivered, and focusable controls remain in the tab
    /// order (see [`Widget::is_focusable`]).
    ///
    /// # Why this re-resolves the theme
    ///
    /// `enabled` is one of the inputs [`Widget::widget_state`] answers from, so it selects the
    /// `"<kind>:disabled"` key a theme author may have written. `crate::style::apply_active_theme`
    /// runs only inside the two creation funnels, in the state the constructor produced, and a
    /// redraw re-runs `draw` rather than the theme application — so without this call a control
    /// disabled **after** it was themed kept the fill of its creation state and the override was
    /// unreachable. Wiring the re-resolution here, on the trait, is what gives all 188 controls the
    /// behaviour from one place: a per-control fix would have had to be repeated 188 times and
    /// would drift.
    ///
    /// The early return is not an optimisation: `set_enabled` is called on every hit test and the
    /// re-resolution classifies the role and resolves a style, so doing it when nothing changed
    /// would put that work on the input path for no observable difference.
    ///
    /// # Why no `where Self: Sized`
    ///
    /// A default body cannot turn `&mut Self` into the `&mut dyn Widget` the theme call takes
    /// without a `Sized` bound, and a bound here would make the method uncallable through the
    /// `Box<dyn Widget>` this crate hands out everywhere (`draw_bridge`, the mount registry, the
    /// factory, `CarouselPage::content`). [`Widget::set_state_theme_hook`] is that coercion, made
    /// by the widget itself where `Self` is concrete, so this default stays free of the bound and
    /// remains callable as `<dyn Widget>::set_enabled(..)`.
    fn set_enabled(&mut self, enabled: bool) {
        if self.base().is_enabled() == enabled {
            return;
        }
        self.base_mut().set_enabled(enabled);
        // A disabled control is inert, so a gesture that was in flight when it was disabled can
        // never receive its release here. Clearing the interaction flags with the enabled bit is
        // what keeps a re-enable from restoring the stale `Pressed`/`Hover` state: before this,
        // press -> `set_enabled(false)` -> `set_enabled(true)` with no further pointer event left
        // `is_pressed()` true and `widget_state()` reporting `Pressed` forever.
        if !enabled {
            self.base_mut().set_pressed(false);
            self.base_mut().set_grabbed(false);
            self.base_mut().set_hovered(false);
        }
        // B2-01: disabling the focused control takes it out of the input path. The tab chain already
        // skips disabled controls when it *moves* focus; this is the other half — a control that
        // loses its enabled state while holding focus must not keep receiving keys and IME input.
        #[cfg(not(alloc_frugal))]
        if !enabled
            && crate::widget::runtime::focused_widget()
                == crate::widget::runtime::registry_id_of(self.base().id())
        {
            crate::widget::runtime::clear_focus();
        }
        self.set_state_theme_hook();
        // `enabled` is a state that can be seen and heard, so the write is not reported until
        // both have been told — the same contract `runtime::report_state` states for the backend
        // path (ENG-A4). `request_redraw` resolves the registry id itself; the announcement has
        // to name it, because the accessibility pump is keyed by the mounted id.
        self.base().request_redraw();
        #[cfg(not(alloc_frugal))]
        if let Some(id) = crate::widget::runtime::registry_id_of(self.base().id()) {
            crate::widget::a11y_submit::submit_state_changed(id);
        }
    }
    /// Sets the hovered flag and requests a repaint.
    ///
    /// # Why this is a trait default rather than only a base method
    ///
    /// Hover is an input of [`Widget::widget_state`], so it selects `"<kind>:hover"`. The same
    /// reasoning as [`Widget::set_enabled`] applies — the theme is applied once at creation, and a
    /// redraw does not re-run it — so the re-resolution belongs on the trait, where all 188 controls
    /// inherit it from one place.
    ///
    /// The early return is load-bearing: `MouseMove` reports a hover on every pointer sample, and
    /// without it each sample would classify an interaction role and resolve a style.
    fn set_hovered(&mut self, hovered: bool) {
        if self.base().is_hovered() == hovered {
            return;
        }
        self.base_mut().set_hovered(hovered);
        self.set_state_theme_hook();
        self.base().request_redraw();
    }
    /// Sets the pressed flag and requests a repaint.
    ///
    /// See [`Widget::set_hovered`]; `pressed` is the other momentary input of
    /// [`Widget::widget_state`], selecting `"<kind>:pressed"`.
    fn set_pressed(&mut self, pressed: bool) {
        if self.base().is_pressed() == pressed {
            return;
        }
        self.base_mut().set_pressed(pressed);
        self.set_state_theme_hook();
        self.base().request_redraw();
    }
    /// Re-resolves the active theme for this widget's **current** state, through a `&mut dyn
    /// Widget`.
    ///
    /// # Why the re-resolution is split in two
    ///
    /// [`Widget::set_enabled`] and its two siblings are trait defaults that hold `&mut Self`.
    /// Turning that into the `&mut dyn Widget` the theme call needs is a **coercion**, and a
    /// coercion needs the concrete type to be `Sized` — which is not known inside a default body.
    /// Writing `where Self: Sized` on the methods is one way out, but it makes the method
    /// **uncallable through a trait object**, and this crate hands out `Box<dyn Widget>`
    /// everywhere (`draw_bridge`, the mount registry, the factory, `CarouselPage::content`).
    ///
    /// This hook is the other way: a widget does the coercion for **itself**, where `Self` is
    /// concrete, and the default body above calls it by its short (object-safe) name. That keeps
    /// `set_enabled` reachable as `<dyn Widget>::set_enabled(..)` while still re-resolving.
    ///
    /// The default is a truthful no-op: a widget with no theme to re-resolve keeps the style it
    /// has. A widget that carries theme-derived state overrides it to call
    /// [`crate::style::reapply_active_theme_state`].
    fn set_state_theme_hook(&mut self) {}
    /// Sets the pressed flag on the base **without** a theme re-resolution or a repaint.
    ///
    /// A value-only control still has to reach the base it just wrote. This is the one call a
    /// site that has already handled the theme hook uses, rather than naming `base_mut().set_*`
    /// and relying on the reader to know the difference.
    fn record_pressed(&mut self, pressed: bool) {
        self.base_mut().set_pressed(pressed);
    }
    /// Sets the enabled flag on the base **without** a theme re-resolution.
    ///
    /// See [`Widget::record_pressed`] for why this exists alongside [`Widget::set_enabled`].
    fn record_enabled(&mut self, enabled: bool) {
        self.base_mut().set_enabled(enabled);
    }
    /// Returns `true` if the widget accepts input (enabled), `false` if not.
    fn is_enabled(&self) -> bool {
        self.base().is_enabled()
    }
    /// Sets the hover tooltip text for this widget; an empty string clears it.
    fn set_tooltip(&mut self, tooltip: String) {
        self.base_mut().set_tooltip(crate::compat::mini_string_from(tooltip));
    }
    /// Returns the current tooltip text, or `""` when none was set.
    fn tooltip(&self) -> &str {
        self.base().tooltip()
    }
    /// Returns a human-readable accessibility name used by assistive technologies.
    ///
    /// Default behavior prefers tooltip text when present, then falls back to the
    /// widget kind so every widget has a stable non-empty label.
    /// Returns the name assistive technology announces for this widget.
    ///
    /// # Order of preference
    ///
    /// 1. The tooltip, when the host set one: it is an explicit description written
    ///    for this control, so it says more than a label does.
    /// 2. The control's own label (`text` / `title` / `message`), which is what a
    ///    sighted user reads and therefore what a screen-reader user expects.
    /// 3. The kind name, as a last resort so the result is never empty.
    ///
    /// Step 2 is what changed: skipping it made every labelled control announce
    /// itself as `"Button"` / `"Label"` — the kind, not the control. The label is
    /// read through the property contract rather than a per-kind table, so a control
    /// added later is announced correctly without touching this method.
    fn accessible_name(&self) -> String {
        let tooltip = self.tooltip().trim();
        if !tooltip.is_empty() {
            return tooltip.to_string();
        }
        // Read the label through the property contract rather than a per-kind
        // table, so a control added later is announced correctly without editing
        // this method. A control with no contract simply skips to the fallback.
        //
        // The *choice* of property is `widget_label_property_name`'s, so the name
        // announced here is the one the constructor helper writes and the backend
        // reads — three call sites cannot drift about which spelling is the label.
        if let Some(props) = self.properties_dyn() {
            if let Some(property) =
                crate::control_backend::custom::widget_label_property_name(props)
            {
                let protected_text = property == "text"
                    && matches!(
                        props.get("echo_mode"),
                        Ok(crate::widget::capability::CapabilityValue::String(mode))
                            if mode == "password" || mode == "no_echo"
                    );
                if !protected_text {
                    if let Ok(crate::widget::capability::CapabilityValue::String(label)) =
                        props.get(property)
                    {
                        if !label.trim().is_empty() {
                            return label;
                        }
                    }
                }
            }
        }
        // 3. The catalogue's own label for this control, so an unlabelled control is
        //    announced as "Check Box" / "复选框" rather than its Rust variant spelling.
        //    The key is built from the canonical factory name (`widget.check_box.label`),
        //    which is what makes the 148 translated labels a consumed mechanism rather
        //    than a third parallel glossary (W7-04). A missing key returns the key
        //    verbatim, which is the signal to keep going.
        #[cfg(widgets_unstripped)]
        if let Some(name) = crate::widget::capability::factory_name_for_kind(self.kind()) {
            let key = crate::compat::format!("widget.{name}.label");
            let translated = crate::translate_key(&key);
            if translated != key {
                return translated;
            }
        }
        humanize_variant_name(&format!("{:?}", self.kind()))
    }
    /// Returns the semantic accessibility role for this widget.
    fn accessible_role(&self) -> AccessibleRole {
        AccessibleRole::from(self.kind())
    }
    /// Returns the value assistive technology announces for this widget, or an empty string.
    ///
    /// # Why this is separate from the name
    ///
    /// A name and a value are different facts, and a screen reader announces both: "Volume,
    /// slider, 40 percent" is name + role + value. Before this existed every control announced only
    /// its name, so a slider, a progress bar and a rating were indistinguishable to assistive
    /// technology — a user could hear *what* the control was but never *where it stood*, which is
    /// the one thing those controls exist to communicate.
    ///
    /// # How it resolves
    ///
    /// Through the property contract, so a control added later is announced correctly without
    /// editing this method and a control that has no value concept simply answers empty rather than
    /// a fabricated `0`. The spellings are `VALUE_PROPERTY_NAMES`'s decision, made once.
    fn accessible_value(&self) -> String {
        // A disabled control's value is still its value: a reader inspecting a greyed-out slider
        // benefits from knowing where it sits, and suppressing it would make "disabled" and
        // "valueless" announce identically.
        if let Some(props) = self.properties_dyn() {
            if let Some(property) =
                crate::control_backend::custom::widget_value_property_name(props)
            {
                if let Ok(value) = props.get(property) {
                    return value.to_announcement_string();
                }
            }
        }
        String::new()
    }
    /// Returns a short accessibility description with current visibility/enabled state.
    fn accessible_description(&self) -> String {
        let mut state_flags: Vec<String> = Vec::new();
        if !self.is_enabled() {
            state_flags.push(String::from("disabled"));
        }
        if !self.is_visible() {
            state_flags.push(String::from("hidden"));
        }
        // The catalogue's state words are the one consumer of `a11y.state.*` (W7-04).
        // They are read from the property contract the same way the checked/selected
        // logic in `A11yState::from_widget` does, so a control that publishes none of
        // them contributes nothing rather than a fabricated "unchecked".
        if let Some(props) = self.properties_dyn() {
            // `check_box_checked` is the dialog family's spelling of the same state. Reading only
            // `checked` silently dropped it, so an alert dialog's checkbox was never announced.
            if let Some(checked) = first_bool_property(props, &["checked", "check_box_checked"]) {
                state_flags.push(a11y_state_word(
                    if checked { "a11y.state.checked" } else { "a11y.state.unchecked" },
                    if checked { "checked" } else { "unchecked" },
                ));
            }
            if let Some(selected) = first_bool_property(props, &["selected"]) {
                if selected {
                    state_flags.push(a11y_state_word("a11y.state.selected", "selected"));
                }
            }
            // `collapsed` is the inverse spelling a disclosure/collapsible section publishes.
            let expanded = first_bool_property(props, &["expanded"])
                .or_else(|| first_bool_property(props, &["collapsed"]).map(|collapsed| !collapsed));
            if let Some(expanded) = expanded {
                state_flags.push(a11y_state_word(
                    if expanded { "a11y.state.expanded" } else { "a11y.state.collapsed" },
                    if expanded { "expanded" } else { "collapsed" },
                ));
            }
        }
        let role = humanize_variant_name(&format!("{:?}", self.accessible_role()));
        if state_flags.is_empty() {
            role
        } else {
            format!("{role} ({})", state_flags.join(", "))
        }
    }
    /// Returns the device pixel ratio applied to this widget.
    ///
    /// `1.0` is the 96-DPI baseline; `2.0` on a HiDPI display. Logical
    /// coordinates (geometry, hit testing) are scaled by this when rasterised,
    /// so callers should not pre-multiply their own sizes by it.
    fn dpi_scale(&self) -> f32 {
        self.base().dpi_scale()
    }

    /// Returns this widget as a [`crate::widget::draw::Draw`] implementor, when it paints itself.
    ///
    /// # Why this exists
    ///
    /// [`Widget`] does not require [`crate::widget::draw::Draw`], because many widgets delegate to a
    /// real OS control. But the rendering pipeline holds widgets as
    /// `&mut dyn Widget` and still needs to ask "can *you* paint yourself?".
    /// Without this bridge the only way to reach `Draw::draw` was a concrete
    /// generic bound (`W: Draw + Widget`), which no `Box<dyn Widget>` satisfies —
    /// so self-drawn widgets could never be painted generically, and mounting
    /// one into a native window produced an empty surface.
    ///
    /// # Contract
    ///
    /// Return `Some(self)` from every widget that implements [`crate::widget::draw::Draw`]. The
    /// default returns `None`, which is the honest answer for OS-backed widgets
    /// and keeps existing implementors compiling unchanged.
    ///
    /// The example uses `Button` because it is part of the widget set that every
    /// profile compiles: a doctest naming a `full_widgets`-only control would fail
    /// to compile under `mini`/`embedded`, and a doc example that only holds on one
    /// profile is a liability (see the profile alias in `build.rs`).
    ///
    /// ```
    /// use rust_widgets::core::Rect;
    /// use rust_widgets::widget::base_widgets::button::Button;
    /// use rust_widgets::widget::{Draw, Widget};
    ///
    /// let mut button = Button::new("OK".to_string(), Rect::new(0, 0, 80, 24));
    /// assert!(button.as_draw_mut().is_some());
    ///
    /// let widget: &mut dyn Widget = &mut button;
    /// assert!(widget.as_draw_mut().is_some());
    /// ```
    fn as_draw_mut(&mut self) -> Option<&mut dyn crate::widget::Draw> {
        None
    }

    /// Returns this widget as its property contract, when it implements one.
    ///
    /// # Why this hook exists
    ///
    /// [`crate::widget::capability::properties_trait::WidgetProperties`] is
    /// implemented on the **concrete** control, because that is the only place its
    /// fields are visible. The reflection entry points, however, hold
    /// `&dyn Widget`, so they need a way back to the concrete type. `Widget: Any`
    /// provides the downcast; this method is where the widget answers with itself.
    ///
    /// A control that implements `WidgetProperties` overrides this with
    /// `Some(self)`. Returning `None` (the default) means "this control has not
    /// declared a contract", which the caller reports as
    /// `UnsupportedOnWidget` — an honest answer that lets the migration proceed
    /// control by control without a flag day.
    ///
    /// Implementing it is one line, and a control that declares properties but
    /// forgets the override is caught by
    /// `capability::properties_trait`'s coverage test rather than silently
    /// answering nothing.
    fn properties_dyn(
        &self,
    ) -> Option<&dyn crate::widget::capability::properties_trait::WidgetProperties> {
        None
    }

    /// Mutable counterpart to [`Widget::properties_dyn`].
    fn properties_dyn_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widget::capability::properties_trait::WidgetProperties> {
        None
    }

    /// Returns this widget's row-unit scroll contract, when it has one (RW-58).
    ///
    /// The generic property route uses this to answer `scroll_row` for every row container
    /// through one implementation instead of one `match` arm per control. A control that owns a
    /// row index overrides this to return `Some(self)`; a control that does not scroll by rows
    /// keeps the default and the property answers `UnknownProperty`, which is the honest answer
    /// for a control with no such state.
    ///
    /// # Why a trait-object accessor rather than a per-control arm
    ///
    /// There are more than twenty row containers, and their own storage already differs (a
    /// `usize`, an `i32` pixel offset with a row height, a computed visible window). Routing the
    /// property through [`ScrollableRows`](crate::widget::container_widgets::ScrollableRows) keeps
    /// the clamping and the unit in the control that owns them, and leaves one place —
    /// `base_property_get` / `base_property_set` — that maps the property name to the trait.
    fn scrollable_rows(&self) -> Option<&dyn crate::widget::container_widgets::ScrollableRows> {
        None
    }

    /// Mutable counterpart to [`Widget::scrollable_rows`].
    fn scrollable_rows_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widget::container_widgets::ScrollableRows> {
        None
    }

    /// Returns this widget as an opt-in [`SaveState`](crate::widget::save_state::SaveState)
    /// participant, when it declares persistent state.
    ///
    /// # Why this hook exists
    ///
    /// The state collector walks `&dyn Widget`, but a control's serialisation lives on its
    /// concrete type. This is the same shape as [`Widget::properties_dyn`]: the control answers
    /// with itself, and a control that has not opted in answers `None` — which the collector
    /// reads as "this widget contributes nothing", not as an error.
    ///
    /// Implementing it is one line next to the `impl SaveState for` block, and leaving it out
    /// is the supported way to opt out.
    fn save_state_dyn(&self) -> Option<&dyn crate::widget::save_state::SaveState> {
        None
    }

    /// Mutable counterpart to [`Widget::save_state_dyn`].
    fn save_state_dyn_mut(&mut self) -> Option<&mut dyn crate::widget::save_state::SaveState> {
        None
    }
    /// Overrides the device pixel ratio for this widget.
    ///
    /// Non-positive or non-finite values are rejected by the base
    /// implementation, which keeps the previous scale rather than producing
    /// degenerate geometry.
    fn set_dpi_scale(&mut self, scale: f32) {
        self.base_mut().set_dpi_scale(scale);
    }
    /// Treats `key` as a translation-key lookup for the tooltip instead of
    /// literal text, so the displayed tooltip follows the active locale.
    fn set_translated_tooltip(&mut self, key: &str) {
        self.base_mut().set_translated_tooltip(key);
    }
    /// Returns the full style record (colors, borders, padding, margin, font)
    /// backing all the style shorthand accessors on this trait.
    fn style(&self) -> &WidgetStyle {
        self.base().style()
    }

    /// The `WidgetState` this control is currently in.
    ///
    /// # Why this is on the trait and not on each control
    ///
    /// A theme may describe `"button:hover"`, and `THEME_STATE` keys were already being resolved by
    /// `ThemeManager::resolve_style_for_state` — but nothing ever *asked* a control what state it was
    /// in, so every such override was unreachable. The mechanism existed end to end except for the
    /// one argument in the middle.
    ///
    /// The default below answers the four states every control shares, read from the base
    /// fields `BaseWidget` maintains for the primitive input events: disabled, pressed,
    /// hovered, focused. That is enough for `"<kind>:hover"` to work on a control that
    /// overrides nothing here. A control with a richer state overrides this to add checked,
    /// selected, error and the like.
    ///
    /// # Why a single state rather than a set
    ///
    /// The shared table models the widget state as a `Set` because several states genuinely hold at once
    /// (`focused | hovered`). Encoding that here would change this type's public shape, which rule
    /// #21 forbids doing silently; the trait method is the additive step. A control that has several
    /// states true at once reports the one with the strongest visual claim, in this order: disabled
    /// (the control is inert), pressed (an active gesture), checked/selected (a persistent fact),
    /// hovered, then resting.
    ///
    /// The states that lose this priority contest are not lost: they are the *overlay* a
    /// draw path may add on top, which is how a control can be focused **and** hovered
    /// without the theme needing a rule for every combination.
    fn widget_state(&self) -> crate::style::WidgetState {
        use crate::style::WidgetState;
        if !self.is_enabled() {
            return WidgetState::Disabled;
        }
        let base = self.base();
        if base.is_pressed() {
            WidgetState::Pressed
        } else if base.is_hovered() {
            WidgetState::Hover
        } else if base.draws_focus_ring() {
            WidgetState::Focused
        } else {
            WidgetState::Normal
        }
    }

    /// The `SemanticState` this control carries, independent of its interaction state.
    ///
    /// # Why this is a second method rather than more `widget_state` variants
    ///
    /// A refusal and a hover are not alternatives — a field can be both at once, and it must look
    /// like both. [`Self::widget_state`] is a single value because it selects one colour set; a
    /// meaning has to **overlay** an interaction rather than replace it, which is the same reason
    /// [`StateOverlay`](crate::style::StateOverlay) exists for the fill. This is that split for
    /// the border: the fill answers to the interaction, the border to the meaning.
    ///
    /// Defaults to `SemanticState::None`, so the 188 controls need not change at once — the
    /// same additive step [`Self::widget_state`] took (principle #21). A control whose result is
    /// `None` draws exactly as it did before this method existed.
    fn semantic_state(&self) -> crate::style::SemanticState {
        crate::style::SemanticState::None
    }
    ///
    /// # Why this is on the trait
    ///
    /// Eleven controls already implement `pub fn tick(&mut self, delta_ms) -> bool` with the
    /// same shape -- a button's hover fade, a switch's thumb travel, a text cursor's blink,
    /// a spinner's rotation. Each was an inherent method, so a host holding `&mut dyn Widget`
    /// could not advance *any* of them, and no production code called one: the animations were
    /// written, tested, and unreachable. Lifting the shape onto the trait is additive -- the
    /// default does nothing -- so the 180 controls that do not animate need no change, while
    /// the ones that do become drivable through a single call.
    ///
    /// # Why the answer is a `bool` and not a remaining duration
    ///
    /// `false` means "I owe no more frames". That is what lets a host stop scheduling frames
    /// for a control that has settled -- a resting button costs nothing per frame -- and it is
    /// the same economy `AnimationController`/`Ticker` implements by stopping when it reaches
    /// its end. A control that returned `true` forever would keep the whole application
    /// repainting.
    fn tick(&mut self, delta_ms: u32) -> bool {
        let _ = delta_ms;
        false
    }

    /// Whether this control is *currently* animating.
    ///
    /// A host uses this to decide whether a frame is needed at all before paying for a
    /// sweep. The default is `false`, which is the honest answer for a control with no
    /// animation state.
    fn is_animating(&self) -> bool {
        false
    }

    /// Whether this control decides *when* it is repainted, rather than waiting to be asked.
    ///
    /// # Why the frame bus has to be able to ask
    ///
    /// [`crate::widget::draw_bridge::draw_of`] advances a **host-owned** control — one a host holds
    /// itself rather than mounting in this crate's registry. The registry has a frame loop to do
    /// that for it; an owned control has only its owner's paint calls, so if it never advances
    /// there, it never advances at all. That is exactly the shape of this crate's original defect:
    /// a `Switch` toggled ON showed its thumb at the off end on every frame, forever, silently.
    ///
    /// But advancing on every paint is only correct for a control whose motion **starts when
    /// something chooses to change it** — a hovered `Button`, a toggled `Switch`. Such a control's
    /// motion is the *consequence* of a paint-worthy change, so advancing it on a paint and
    /// answering "yes, paint again" is a complete, terminating loop.
    ///
    /// A control that **free-runs** is the opposite: a `Spinner` turning at a fixed rate, an
    /// `AnimatedImage`, a caret blink. Its motion is not a consequence of anything; it is always
    /// in progress. Advancing it on every paint would (a) replace its own tempo with the paint
    /// schedule and (b) make every paint ask for the next one, forever, because nothing outside
    /// the paint path can say the motion is done. That second half is the difference between an
    /// animation and a traffic loop.
    ///
    /// So such a control answers `true` here, and the two statements become one: **a control that
    /// repaints itself declares `manages_own_repaint() == true`.** That single declaration covers
    /// both ordering cases — a mounted free-runner is driven by the frame loop, an owned one is
    /// left to its owner — without the crate needing to know which it is.
    ///
    /// # Why the point is the trait and not each control
    ///
    /// A control declares the fact with [`BaseWidget::declare_self_driving_animation`] at the
    /// point where it is true — in its `draw`, where it also decides what frame it is on. The
    /// default reads that declaration, and it is a **separate** flag from
    /// [`BaseWidget::has_ever_requested_redraw`], which every constructor sets while preparing its
    /// first frame and which `runtime::should_track_damage` already depends on. A control that
    /// declares nothing answers `false` and is unaffected, which is why a hovered `Button` still
    /// reaches the paint path.
    fn manages_own_repaint(&self) -> bool {
        self.base().is_self_driving_animation()
    }
    /// Replaces the whole style record at once, overwriting every style field.
    /// Prefer the individual shorthand setters when only one property changes.
    fn set_style(&mut self, style: WidgetStyle) {
        self.base_mut().set_style(style);
    }
    /// Returns optional background color shorthand.
    fn background_color(&self) -> Option<Color> {
        self.style().background_color
    }
    /// Sets optional background color shorthand.
    fn set_background_color(&mut self, color: Option<Color>) {
        self.base_mut().style_mut().background_color = color;
    }
    /// Returns optional foreground (text) color shorthand.
    fn foreground_color(&self) -> Option<Color> {
        self.style().text_color
    }
    /// Sets optional foreground (text) color shorthand.
    fn set_foreground_color(&mut self, color: Option<Color>) {
        self.base_mut().style_mut().text_color = color;
    }
    /// Returns optional font shorthand.
    fn font(&self) -> Option<&Font> {
        self.style().font.as_ref()
    }
    /// Sets optional font shorthand.
    fn set_font(&mut self, font: Option<Font>) {
        self.base_mut().style_mut().font = font;
    }
    /// Returns optional border color shorthand.
    /// Returns the border colour, or `None` when the widget draws no border
    /// (the theme default is then used by the renderer).
    fn border_color(&self) -> Option<Color> {
        self.style().border_color
    }
    /// Returns the border stroke width in logical pixels, or `None` for the
    /// theme default. A width of `0` is distinct from `None`: it means a
    /// border that is explicitly drawn with no thickness.
    fn border_width(&self) -> Option<u32> {
        self.style().border_width
    }
    /// Returns the corner rounding radius in logical pixels, or `None` for the
    /// theme default. The value is clamped by the renderer to half the shorter
    /// side of the widget's rectangle.
    fn border_radius(&self) -> Option<u32> {
        self.style().border_radius
    }
    /// Sets optional border color shorthand.
    fn set_border_color(&mut self, color: Option<Color>) {
        self.base_mut().style_mut().border_color = color;
    }
    /// Sets border width shorthand.
    fn set_border_width(&mut self, width: u32) {
        self.base_mut().style_mut().border_width = Some(width);
    }
    /// Sets border radius shorthand.
    fn set_border_radius(&mut self, radius: u32) {
        self.base_mut().style_mut().border_radius = Some(radius);
    }
    /// Sets border shorthand in one call.
    /// Sets the border colour, width, and radius in one style update.
    ///
    /// `width` and `radius` are logical pixels; passing `None` for `color`
    /// clears the explicit border colour and falls back to the theme. Use
    /// `0` for a borderless widget rather than `None` if you want to override
    /// the theme explicitly.
    fn set_border(&mut self, color: Option<Color>, width: u32, radius: u32) {
        let mut style = self.style().clone();
        style.border_color = color;
        style.border_width = Some(width);
        style.border_radius = Some(radius);
        self.set_style(style);
    }
    /// Returns current per-side content padding.
    fn padding(&self) -> &Padding {
        &self.style().padding
    }
    /// Returns current per-side outer margin.
    fn margin(&self) -> &Margin {
        &self.style().margin
    }
    /// Updates widget content padding while preserving other style properties.
    fn set_padding(&mut self, padding: Padding) {
        self.base_mut().style_mut().padding = padding;
    }
    /// Updates widget margin while preserving other style properties.
    fn set_margin(&mut self, margin: Margin) {
        self.base_mut().style_mut().margin = margin;
    }
    /// Returns the connection scope whose lifetime is tied to this widget.
    ///
    /// Slots connected through this scope are disconnected automatically when
    /// the widget is dropped, which is the recommended way to avoid callbacks
    /// firing into freed state. Pass it as the `owner` to
    /// [`Signal::connect_scoped`](crate::signal::Signal::connect_scoped) rather
    /// than connecting with a bare signal handle.
    fn connection_scope(&self) -> &ConnectionScope {
        self.base().connection_scope()
    }
    /// Optional clicked signal (legacy API compatibility).
    ///
    /// The signal is present on every widget but is only emitted by widgets
    /// that are clickable; a widget that never emits it is normal, not a bug.
    /// Prefer the typed interaction signals below for new code.
    fn clicked_signal(&self) -> &GenericSignal {
        &self.base().clicked
    }
    /// Optional changed signal (legacy API compatibility).
    /// Emitted when a stateful value changes (e.g., slider value, checkbox state,
    /// line edit text). Concrete widgets with changeable state should wire their
    /// own value-change emission to `self.base_mut().changed.emit()`.
    fn changed_signal(&self) -> &GenericSignal {
        &self.base().changed
    }
    /// Emits on hover/move interactions while pointer is over widget.
    ///
    /// The payload is the pointer position in parent-relative coordinates.
    fn hover_signal(&self) -> &Signal1<Point> {
        self.base().hover_signal()
    }
    /// Emits on mouse/pointer press interactions.
    ///
    /// Payload is `(position_in_parent_coordinates, pointer_button)`; button
    /// numbering is backend-defined, with `0` as the primary button everywhere.
    fn mouse_down_signal(&self) -> &Signal1<(Point, u32)> {
        self.base().mouse_down_signal()
    }
    /// Emits on mouse/pointer release interactions, with the same
    /// `(position, button)` payload as [`Widget::mouse_down_signal`].
    fn mouse_up_signal(&self) -> &Signal1<(Point, u32)> {
        self.base().mouse_up_signal()
    }
    /// Emits on keyboard press interactions.
    ///
    /// Payload is `(key_code, modifiers)`. Modifier bit assignments are
    /// backend-defined, not fixed by this crate.
    fn key_down_signal(&self) -> &Signal1<(u32, u32)> {
        self.base().key_down_signal()
    }
    /// Emits on keyboard release interactions, with the same
    /// `(key_code, modifiers)` payload as [`Widget::key_down_signal`].
    fn key_up_signal(&self) -> &Signal1<(u32, u32)> {
        self.base().key_up_signal()
    }
    /// Emits when logical focus is gained.
    ///
    /// Focus is granted by the runtime's focus router; a widget cannot emit
    /// this for itself.
    fn focus_gained_signal(&self) -> &GenericSignal {
        self.base().focus_gained_signal()
    }
    /// Emits when logical focus is lost.
    ///
    /// Carries no payload: the losing widget is the receiver, and the gaining
    /// widget announces itself through its own `focus_gained_signal`.
    fn focus_lost_signal(&self) -> &GenericSignal {
        self.base().focus_lost_signal()
    }
    /// Emits when redraw is requested.
    /// Returns the redraw-request signal used by [`Widget::request_redraw`].
    ///
    /// Emitted when the widget needs to be repainted. It carries no payload:
    /// the receiving runtime re-queries all widget state, so emitting it more
    /// often than strictly necessary is safe but wasteful.
    fn redraw_requested_signal(&self) -> &GenericSignal {
        self.base().redraw_requested_signal()
    }
    /// Returns the layout-request signal used by [`Widget::request_layout`].
    ///
    /// Emitted when the widget's preferred size may have changed and a layout
    /// pass is required. A layout request implies the widget will also need a
    /// redraw, but the two signals are delivered independently.
    fn layout_requested_signal(&self) -> &GenericSignal {
        self.base().layout_requested_signal()
    }
    /// Returns the signal behind a published event name, with its payload erased.
    ///
    /// # Why this exists
    ///
    /// Wiring a designer's connection means turning a **name** into a subscription, and the name
    /// is only known at run time. Without this, the host had to write one `match` arm per event per
    /// control — which is exactly the work a designer cannot pre-generate, because it does not know
    /// which wires the user will draw.
    ///
    /// # Contract
    ///
    /// The name must be one the control's capability publishes; a name it does not publish, or an
    /// event whose signal this control does not expose, returns `None`. A returned reference must
    /// also **declare** the name it was asked for — `EventSignalRef::name()` is compared against the
    /// request by `EventSignalBinder`, so an arm that resolves `"clicked"` to a signal built under
    /// another name is refused rather than wired to the wrong signal.
    ///
    /// The list this resolves against is the one [`connect_event`] validates against, so a name
    /// this returns `Some` for is a name that method accepts — and, with the binder, actually
    /// reaches.
    ///
    /// # The default is a trap, and it is now checked
    ///
    /// This default resolves only the two base facts (`focus_gained` / `focus_lost`, see
    /// [`Self::base_event_signal`]) and `None` for every other name. That is the honest answer for
    /// a control with no events, but it is **indistinguishable** from a control that publishes
    /// events and forgot to convert: in both cases `forward_all` wires nothing and a validated
    /// subscription never fires.
    ///
    /// Every control that publishes an event now overrides this — `tools/check_event_signal_dyn.sh`
    /// holds the two lists (the capability table and the arms) in agreement for each of them, and
    /// `EventSignalBinder`'s runtime test drives the real path. The practical consequence for a new
    /// control is: **a control that publishes an event and does not override this will fail the
    /// gate**, not silently ship an inert wire. Reach for `EventSignalRef::unit` for a payload-free
    /// signal and `EventSignalRef::mapped` for one that carries a value.
    ///
    /// # Why it is an addition rather than a change
    ///
    /// Every existing accessor (`clicked_signal`, `value_changed`, …) is untouched: they return
    /// concrete types and stay the way a Rust caller should reach a signal. This is the erased
    /// companion for the dynamic path, not a replacement.
    ///
    /// [`connect_event`]: crate::widget::capability::WidgetFactory::connect_event
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        // W-302: the two focus events are base facts, not per-control signals, so every control
        // resolves them from the base state without declaring an arm of its own.
        self.base_event_signal(name)
    }

    /// Resolves the two **base** events every control publishes, ignoring per-kind arms.
    ///
    /// [`BaseWidget::PUBLISHED_EVENTS`] is the single list of names a control answers for without
    /// declaring a signal of its own. [`Self::event_signal_dyn`]'s default arm is this method, but
    /// a control that overrides `event_signal_dyn` to enumerate its own arms answers `None` for
    /// these names. Callers that need the base fact regardless of that override —
    /// [`crate::signal::subscriber_count`] is one — ask here instead, so "is anything observing
    /// this control's focus?" does not depend on whether the kind happened to override the
    /// dynamic resolver.
    fn base_event_signal(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        if !BaseWidget::PUBLISHED_EVENTS.contains(&name) {
            return None;
        }
        use crate::signal::EventSignalRef;
        match name {
            "focus_gained" => Some(EventSignalRef::unit("focus_gained", &self.base().focus_gained)),
            "focus_lost" => Some(EventSignalRef::unit("focus_lost", &self.base().focus_lost)),
            _ => None,
        }
    }

    /// Whether this widget has ever asked to be repainted.
    ///
    /// Delegates to [`BaseWidget::has_ever_requested_redraw`]. Used by the runtime's
    /// repaint auto-decision to leave a surface that nothing redraws in
    /// `RepaintMode::Full` rather than making it pay for damage tracking.
    fn has_ever_requested_redraw(&self) -> bool {
        self.base().has_ever_requested_redraw()
    }
    /// Requests redraw and emits redraw signal.
    ///
    /// Routes through [`BaseWidget::request_redraw`] rather than emitting the signal
    /// itself, so the one place that records damage is the one place every call site
    /// reaches. This default and the inherent method used to emit independently, which
    /// meant `mark_widget_damage` saw only the calls that happened to name the inherent
    /// one — partial repaint then worked or not depending on which spelling a call site
    /// used, and no test could tell the two apart because both emitted the same signal.
    fn request_redraw(&self) {
        self.base().request_redraw();
    }
    /// Requests layout and emits layout signal.
    fn request_layout(&self) {
        self.layout_requested_signal().emit();
    }
    /// Returns the preferred size hint for layout calculations.
    ///
    /// The default implementation returns `Size::new(0, 0)` (unknown/unconstrained).
    /// Widgets should override this to provide meaningful content-based size hints
    /// so that layout containers can properly allocate space.
    fn size_hint(&self) -> Size {
        Size::new(0, 0)
    }

    /// The widget's size wish, in the form a layout can act on.
    ///
    /// # Why this is separate from [`Widget::size_hint`]
    ///
    /// `size_hint` answers one question — "how big would you like to be?" — and a layout
    /// needs three: how small may I squeeze you, how big would you like to be, and how far
    /// may I stretch you. A single value cannot express a button's floor (it must stay
    /// tappable) or an icon's ceiling (it must not inflate).
    ///
    /// # Where the three values come from
    ///
    /// * `pref` is [`Widget::size_hint`], lowered to the explicit upper bound when the widget's
    ///   own measurement exceeds it — the declared ceiling wins over the measurement.
    /// * `min` is the larger of [`Widget::minimum_size_hint`] (a widget's content floor)
    ///   and the explicit lower bound from `BaseWidget::min_size`.
    /// * `max` is the explicit upper bound from `BaseWidget::max_size`, or unbounded.
    ///
    /// `BaseWidget`'s bounds are the single authoritative store (G-301): `Window`'s
    /// host-facing `min_size`/`max_size` pair forwards to the same values, so a platform
    /// request and this layout hint cannot diverge.
    ///
    /// # Why the preferred size is lowered here
    ///
    /// [`crate::layout::AxisHints::new`] anchors on `pref` and raises `max` up to it. Passing the
    /// raw measurement therefore made a declared ceiling unrepresentable: a control that measured
    /// 300 px and then declared `max = 120` reported `{min, 300, 300}` to the layout while
    /// `set_geometry` clamped the stored rectangle to 120 — a row reserved 300 px and the control
    /// painted 120. Lowering `pref` to the ceiling before handing it to `AxisHints` keeps the
    /// store authoritative; a content floor above the ceiling is narrowed to the ceiling by the
    /// same normalisation.
    ///
    /// A widget that overrides neither `minimum_size_hint` nor the base setters therefore
    /// reports exactly what it reported before: `min == pref`, `max == u32::MAX`. Once a
    /// caller sets a bound, the layout consumes it — `AxisHints` normalises
    /// `min <= pref <= max` by construction.
    fn hints(&self) -> crate::layout::Hints {
        let preferred = self.size_hint();
        let minimum = self.minimum_size_hint();
        let lower = self.base().min_size();
        let upper = self.base().max_size();
        let upper_width = upper.map(|size| size.width).unwrap_or(u32::MAX);
        let upper_height = upper.map(|size| size.height).unwrap_or(u32::MAX);
        crate::layout::Hints {
            width: crate::layout::AxisHints::new(
                minimum.width.max(lower.map(|size| size.width).unwrap_or(0)),
                preferred.width.min(upper_width),
                upper_width,
            ),
            height: crate::layout::AxisHints::new(
                minimum.height.max(lower.map(|size| size.height).unwrap_or(0)),
                preferred.height.min(upper_height),
                upper_height,
            ),
        }
    }

    /// The full [`ChildInfo`](crate::layout::ChildInfo) a parent layout consumes for this widget.
    ///
    /// `hints()` answers the size question and `default_layout_params()` the treatment question;
    /// a consumer that has a live widget should not have to remember both, and the composite
    /// builder's `add_auto` is the first production caller (W5-41).
    fn layout_child_info(&self, id: ObjectId) -> crate::layout::ChildInfo {
        crate::layout::ChildInfo::new(id, self.hints()).with_params(self.default_layout_params())
    }

    /// The smallest size this widget's **content** can take without breaking.
    ///
    /// This is the 参考工具包 `minimumSizeHint` distinction: `size_hint` is the preferred size,
    /// while this is the floor a layout may compress to. The default returns
    /// [`Widget::size_hint`], so a widget that does not override it keeps exactly the old
    /// layout behaviour (its preferred size is also its floor). Controls with genuinely
    /// elastic content — text that can wrap, lists that can scroll — override it with a
    /// smaller value.
    fn minimum_size_hint(&self) -> Size {
        self.size_hint()
    }

    /// How this widget wants its parent's layout to treat it by default.
    ///
    /// # Why a control declares its own default
    ///
    /// "Should I be stretched across the available room?" is not derivable from size: a
    /// slider and a button can report the same `pref` and want opposite answers. A
    /// control therefore states its own default policy — this is what the standard
    /// toolkits call the item's `sizePolicy` — and a caller that wants something else overrides it per child.
    ///
    /// The default is "do not stretch", which is the conservative answer: a widget that
    /// silently absorbed free space would reflow every existing layout. Controls that
    /// genuinely want to grow (sliders, fields, progress bars) override it.
    fn default_layout_params(&self) -> crate::layout::LayoutParams {
        crate::layout::LayoutParams::new()
    }

    /// Apply CSS styles to this widget. The `css` text is parsed and rules matching
    /// the widget's kind and optional class/id are applied to the widget's style.
    fn apply_css(&mut self, css: &str, class: Option<&str>) -> Result<(), String> {
        self.apply_css_in(css, class, None, &[])
    }

    /// [`Widget::apply_css`] with the element's id and ancestor chain.
    ///
    /// Inline CSS is a stylesheet like any other, so a descendant or child combinator written in
    /// it is only answerable when the caller knows the tree. The JSON loader passes the chain it
    /// built while instantiating the node (STY-002); a caller that has no chain keeps using
    /// [`Widget::apply_css`], whose rules match against the element alone.
    fn apply_css_in(
        &mut self,
        css: &str,
        class: Option<&str>,
        id: Option<&str>,
        ancestors: &[crate::style::ElementRef<'_>],
    ) -> Result<(), String> {
        let mut style = self.style().clone();
        // STY-002: the inline entry is a production consumer too, so it passes the control's
        // current interaction state rather than `None`. Without this, `:hover`/`:focus` rules in
        // an element's own `css` text were unreachable for the same reason the app-wide sheet's
        // were.
        let element = crate::style::ElementRef {
            kind: self.kind(),
            class,
            id,
            state: Some(self.widget_state()),
        };
        CssParser::parse_and_apply_in(css, element, ancestors, &mut style)?;
        self.set_style(style);
        Ok(())
    }

    /// Checks whether the given point falls within this widget's interactive area.
    ///
    /// By default, this respects the touch-target expansion set via
    /// `WidgetStyle::with_touch_target()`, so that small widgets remain
    /// easily tappable on touch devices.
    fn contains_point(&self, point: Point) -> bool {
        self.base().contains_point_with_touch_expansion(point)
    }

    /// Whether keyboard focus can be given to this widget.
    ///
    /// Focusable controls are the ones a user can reach by pressing Tab, and the
    /// ones that receive key events. The registry asks each widget as it mounts
    /// (see `crate::widget::runtime::register`), so a control declares this itself
    /// rather than being looked up in a kind table — a third-party widget the
    /// library has never heard of joins the tab order by answering `true`.
    ///
    /// The default is derived from the kind: the interaction controls listed by
    /// [`WidgetKind::wants_keyboard_focus`](crate::widget::WidgetKind::wants_keyboard_focus)
    /// answer `true`, everything else `false`. Before this derivation the default was a flat
    /// `false`, which made every control invisible to both the tab order and the pointer's
    /// focus path — a field could be clicked and typed into by a test yet never became the
    /// router's focus owner. A control whose kind is not enough still overrides this method.
    /// Enabled state is *not* consulted here — a
    /// disabled-but-focusable control must stay in the tab order so a user can move
    /// past it (the router skips disabled controls when delivering, not when
    /// ordering).
    fn is_focusable(&self) -> bool {
        self.kind().wants_keyboard_focus()
    }

    /// Whether this control's own event handler consumes IME preedit/commit events.
    ///
    /// The platform asks this before routing composition text to the focus owner. The
    /// default derives the answer from the kind
    /// ([`WidgetKind::accepts_ime_input`](crate::widget::WidgetKind::accepts_ime_input)); a
    /// control whose kind is shared with non-text controls (a companion that edits text while
    /// its kind says `Panel`) overrides it rather than being left out of the whitelist.
    fn accepts_ime_input(&self) -> bool {
        self.kind().accepts_ime_input()
    }
}

#[cfg(all(test, full_widgets))]
mod tests {
    use super::{humanize_variant_name, Widget};
    use crate::compat::{MiniToString, String};
    use crate::core::{Point, Rect, Size};
    use crate::event::{mouse_button, Event, EventHandler};
    use crate::widget::base_widgets::button::Button;
    use crate::widget::display_widgets::slider::Slider;
    use crate::widget::input_widgets::text_entry::lineedit::LineEdit;
    use crate::widget::view_widgets::list_view::ListView;

    #[test]
    fn widget_accessible_name_prefers_the_label_then_the_tooltip() {
        let mut button = Button::new("Open".to_string(), Rect::new(0, 0, 100, 32));
        // The control's own label is what a screen-reader user expects to hear, so
        // it wins over the kind name. Reporting `"Button"` for a labelled control
        // was the old behaviour and told the user nothing about which button it is.
        assert_eq!(button.accessible_name(), "Open");

        // An explicit tooltip is a better description than the label, so it wins
        // when present.
        button.set_tooltip("Open file".to_string());
        assert_eq!(button.accessible_name(), "Open file");
    }

    /// An unlabelled control still gets a non-empty name.
    #[test]
    fn widget_accessible_name_falls_back_to_the_kind() {
        let button = Button::new(String::new(), Rect::new(0, 0, 100, 32));
        assert_eq!(button.accessible_name(), "Button");
    }

    #[test]
    fn widget_accessible_description_reflects_state_flags() {
        let mut button = Button::new("Open".to_string(), Rect::new(0, 0, 100, 32));
        assert_eq!(button.accessible_description(), "Button");

        button.set_enabled(false);
        button.hide();
        assert_eq!(button.accessible_description(), "Button (disabled, hidden)");
    }

    /// The catalogue's `a11y.state.*` words are consumed here (W7-04), so the
    /// announcement follows the active language instead of a hard-coded token.
    #[test]
    fn a_checkable_control_announces_its_state_from_the_catalogue() {
        use crate::widget::base_widgets::checkbox::CheckBox;
        let mut check = CheckBox::new(Rect::new(0, 0, 100, 24));
        check.set_checked(false);
        let unchecked = check.accessible_description();
        check.set_checked(true);
        let checked = check.accessible_description();
        assert_ne!(checked, unchecked, "the checked state must reach the description");
        assert!(
            checked.contains('('),
            "the state word is part of the parenthesised list: {checked}"
        );
    }

    #[test]
    fn widget_structure_button_exposes_expected_kind_and_geometry() {
        let button = Button::new("Run".to_string(), Rect::new(10, 20, 120, 36));
        assert_eq!(button.kind(), crate::widget::WidgetKind::Button);
        assert_eq!(button.geometry(), Rect::new(10, 20, 120, 36));
    }

    /// Elastic controls state a content floor independent of their current content, and declare
    /// that they absorb free room. Before W5-41 both answers were the trait default, so a long
    /// value made a field's floor its full measured width and no control stretched by default.
    #[test]
    fn elastic_controls_declare_a_floor_and_a_stretch_policy() {
        use crate::widget::metrics::dimensions;

        let mut line = LineEdit::new(Rect::new(0, 0, 400, 24));
        line.set_text("a value long enough that its preferred width is not a sane floor");
        assert_eq!(
            line.minimum_size_hint(),
            Size::new(dimensions::TEXT_FIELD_MIN_WIDTH, line.size_hint().height),
            "the field's floor is the chrome, not the current value"
        );
        assert!(line.default_layout_params().fill, "a field absorbs free room");

        let slider = Slider::new(Rect::new(0, 0, 400, 20));
        assert_eq!(slider.minimum_size_hint().width, dimensions::BAR_MIN_EXTENT);
        assert!(slider.default_layout_params().fill, "a slider absorbs free room");

        let list = ListView::new(Rect::new(0, 0, 400, 300));
        assert_eq!(
            list.minimum_size_hint(),
            Size::new(dimensions::ELASTIC_MIN_WIDTH, dimensions::ELASTIC_MIN_HEIGHT),
            "a scrolling list may be squeezed to a gesture-sized box"
        );
        assert!(list.default_layout_params().fill, "a list absorbs free room");

        let button = Button::new(String::from("Run"), Rect::new(0, 0, 80, 32));
        assert!(!button.default_layout_params().fill, "a button keeps its preferred size");
    }

    /// `layout_child_info` joins the two channels a layout consumes, and a control's own default
    /// treatment flows through it (W5-41).
    #[test]
    fn layout_child_info_carries_the_widgets_own_policy() {
        let slider = Slider::new(Rect::new(0, 0, 200, 20));
        let info = slider.layout_child_info(7);
        assert_eq!(info.id, 7);
        assert_eq!(info.hints, slider.hints());
        assert!(info.params.fill);
    }

    /// `hints()` is the single bridge from a widget's own floor/ceiling to the layout.
    #[test]
    fn hints_report_the_base_size_bounds() {
        let mut button = Button::new("Run".to_string(), Rect::new(0, 0, 120, 36));
        let preferred = button.size_hint();
        let unbounded = button.hints();
        assert_eq!(unbounded.width.min, preferred.width, "the default floor is the size hint");
        assert_eq!(unbounded.height.min, preferred.height);
        assert_eq!(unbounded.width.max, u32::MAX, "no declared ceiling means unbounded");
        assert_eq!(unbounded.height.max, u32::MAX);

        button.set_min_size(Some(Size::new(200, 50)));
        button.set_max_size(Some(Size::new(300, 80)));
        let bounded = button.hints();
        assert_eq!(bounded.width.min, 200);
        assert_eq!(bounded.height.min, 50);
        assert_eq!(bounded.width.max, 300);
        assert_eq!(bounded.height.max, 80);
    }

    /// A declared ceiling lowers the preferred hint instead of being raised to it.
    ///
    /// # The defect this pins
    ///
    /// `hints()` passed the raw `size_hint` as `pref`, and `AxisHints::new` anchors on `pref` and
    /// raises `max` up to it. A control that measured 300 px and then declared `max = 120`
    /// therefore reported `{min, 300, 300}` to the layout while `set_geometry` stored 120: a row
    /// reserved 300 px for a control that painted 120. The two numbers must be the same store, so
    /// the ceiling has to win.
    #[test]
    fn a_declared_ceiling_lowers_the_preferred_hint_instead_of_being_raised() {
        let mut button = Button::new(
            "A label that is certainly wider than the declared ceiling".to_string(),
            Rect::new(0, 0, 300, 40),
        );
        assert!(
            button.size_hint().width > 120,
            "the fixture must prefer more than the ceiling, got {}",
            button.size_hint().width
        );
        button.set_max_size(Some(Size::new(120, 40)));
        let width = button.hints().width;
        assert_eq!(width.max, 120, "the declared ceiling must not be raised to the measurement");
        assert_eq!(width.pref, 120, "the preferred size is lowered to the ceiling");
        assert!(width.min <= width.pref, "the floor is narrowed to keep min <= pref <= max");
    }

    /// Disabling a control ends a gesture that was in flight, so re-enabling does not
    /// resurrect the stale `Pressed`/`Hover` state.
    ///
    /// # The defect this pins
    ///
    /// `set_enabled` cleared keyboard focus but left `pressed`, `grabbed` and `hovered` alone.
    /// Only a release or a grabbed move clears those, and a disabled control receives neither —
    /// so press, disable, re-enable with no pointer event left `is_pressed()` true and
    /// `widget_state()` reporting `Pressed` forever. `LineEdit` is used because it inherits the
    /// trait default (`Button` cancels its gesture in its own override).
    #[test]
    fn disabling_a_control_clears_a_gesture_in_flight() {
        let mut edit = LineEdit::new(Rect::new(0, 0, 100, 32));
        edit.handle_event(&Event::MouseEnter { pos: Point::new(5, 5) });
        edit.handle_event(&Event::MousePress {
            pos: Point::new(5, 5),
            button: mouse_button::PRIMARY,
            modifiers: 0,
        });
        assert!(edit.base().is_pressed(), "the press arms the gesture");
        assert!(edit.base().is_grabbed());
        assert!(edit.base().is_hovered());

        edit.set_enabled(false);
        assert!(!edit.base().is_pressed(), "a disabled control cannot keep painting pressed");
        assert!(!edit.base().is_grabbed(), "the gesture has no owner to deliver a release to");
        assert!(!edit.base().is_hovered(), "a disabled control is not hovered");

        edit.set_enabled(true);
        assert_eq!(
            edit.widget_state(),
            crate::style::WidgetState::Normal,
            "re-enabling recomputes the state instead of restoring the stale one"
        );
    }

    #[test]
    fn widget_structure_button_has_distinct_object_ids() {
        let a = Button::new("A".to_string(), Rect::new(0, 0, 80, 24));
        let b = Button::new("B".to_string(), Rect::new(0, 0, 80, 24));
        assert_ne!(a.id(), b.id());
    }

    /// A control without a text insertion point inherits the trait's `None`.
    ///
    /// The default is what makes the query backward compatible: a button, a slider or any
    /// control that never opts in reports no IME anchor rather than a fabricated rectangle.
    #[test]
    fn a_widget_without_an_insertion_point_reports_no_ime_anchor() {
        let button = Button::new("Open".to_string(), Rect::new(0, 0, 100, 32));
        assert!(button.input_method_query().is_none());
    }

    // ── The announced value (BLUE21 P2-8) ──────────────────────────────

    /// A value-bearing control announces where it stands, and a control without a value
    /// concept announces nothing.
    ///
    /// # The defect this pins
    ///
    /// Every control was announced by name only, so assistive technology could say *what* a
    /// slider was but never *where its handle sat* — and a slider, a progress bar and a rating are
    /// exactly the controls whose entire purpose is to communicate a magnitude. The value was
    /// reachable through the property contract all along; nothing carried it to the a11y layer.
    ///
    /// # Why both directions are asserted
    ///
    /// "A slider announces 40" is only half the contract. The other half is that a plain button
    /// announces *no* value: a resolver that fell back to any property it could find would announce
    /// the button's own label as its value, and a screen reader would then read "Open, button,
    /// Open". The negative case is what keeps a label and a value from being conflated.
    #[test]
    fn a_value_bearing_control_announces_its_value_and_a_plain_one_does_not() {
        use crate::widget::display_widgets::progressbar::ProgressBar;
        use crate::widget::display_widgets::slider::Slider;

        let mut slider = Slider::new(Rect::new(0, 0, 200, 24));
        slider.set_range(0, 100);
        slider.set_value(40);
        assert!(
            slider.accessible_value().contains("40"),
            "a slider must announce where its handle sits, got {:?}",
            slider.accessible_value()
        );

        // Moving the control must move what is announced; a value baked in at construction would
        // pass the assertion above and still be useless.
        slider.set_value(75);
        assert!(
            slider.accessible_value().contains("75"),
            "the announcement must track the control, got {:?}",
            slider.accessible_value()
        );

        let mut bar = ProgressBar::new(Rect::new(0, 0, 200, 8));
        bar.set_range(0, 100);
        bar.set_value(25);
        assert!(
            bar.accessible_value().contains("25"),
            "a progress bar announces its progress, got {:?}",
            bar.accessible_value()
        );
        assert!(!bar.accessible_value().is_empty(), "a progress bar announces its progress");

        // A button has a label but no value, and must not announce its label twice.
        let button = Button::new("Open".to_string(), Rect::new(0, 0, 100, 32));
        assert_eq!(button.accessible_value(), "", "a button has no value; its label is its name");
    }

    /// A control that publishes a value announces it through the contract, not a per-kind table.
    ///
    /// The resolver walks [`crate::control_backend::custom::VALUE_PROPERTY_NAMES`], so this checks
    /// the property the walk settles on is one the control genuinely answers — the mechanism that
    /// lets a control added later be announced without editing the trait method.
    #[test]
    fn the_announced_value_comes_from_the_property_contract() {
        use crate::widget::display_widgets::rating::Rating;

        let mut rating = Rating::new(Rect::new(0, 0, 120, 24));
        rating.set_rating(3);

        // The value must be rendered the way a person reads it: a whole number, not `3.0`.
        assert_eq!(rating.accessible_value(), "3", "an integral rating is announced as an integer");

        let properties = rating.properties_dyn().expect("rating publishes a contract");
        let resolved = crate::control_backend::custom::widget_value_property_name(properties);
        assert!(
            resolved.is_some_and(|name| properties.get(name).is_ok()),
            "the resolved name must be one the control actually answers"
        );
    }
    #[test]
    fn the_accessibility_fallback_humanises_variant_spellings() {
        assert_eq!(humanize_variant_name("CheckBox"), "Check Box");
        assert_eq!(humanize_variant_name("LCDNumber"), "LCD Number");
        assert_eq!(humanize_variant_name("WebEngineView"), "Web Engine View");
        assert_eq!(humanize_variant_name("Button"), "Button");
        assert_eq!(humanize_variant_name("SpinBox2"), "Spin Box2");
    }

    #[test]
    fn a_dialog_checkbox_state_is_announced_through_its_own_property_spelling() {
        use crate::widget::dialog::alert_dialogs::AlertDialog;

        let mut dialog = AlertDialog::new("Delete", "Remove the file?", Rect::new(0, 0, 320, 160));
        let unchecked = dialog.accessible_description();
        dialog.set_check_box_checked(true);
        let checked = dialog.accessible_description();
        assert_ne!(
            unchecked, checked,
            "`check_box_checked` must reach the description, not be dropped"
        );
        assert!(checked.contains('('), "a state word is appended: {checked}");
    }
}
