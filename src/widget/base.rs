// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Base widget state — shared struct used by all concrete controls.

use super::WidgetKind;
use crate::core::{ObjectId, Point, Rect, Size};
use crate::event::{Event, EventHandler, FocusReason};
use crate::object::Object;
use crate::signal::{ConnectionScope, GenericSignal, Signal1};
use crate::style::WidgetStyle;

/// Distance, in logical pixels, from the eye to a pseudo-3D item's plane.
///
/// The item API is a deliberate **pseudo** 3D: there is no scene camera, no depth buffer and no
/// perspective for the children of a control. A single fixed viewing distance is enough to make a
/// turned card read as turned, and a constant keeps the API reproducible: the same angle always
/// produces the same picture regardless of the control's size. Larger values flatten the effect,
/// smaller ones exaggerate it.
#[cfg(feature = "3d")]
pub const ITEM_PERSPECTIVE_DISTANCE: f32 = 1024.0;

/// Composes the affine item transform and the optional pseudo-3D rotation into the matrix the
/// control pushes as a projective transform.
///
/// The order is fixed and documented on the setters: the affine is applied first, then the
/// rotation about `origin`, both in the control's local coordinates. With no rotation the result
/// is exactly the affine embedded in a homogeneous matrix, so a flat control takes the existing
/// `FillQuad` path and maps its corners identically.
#[cfg(feature = "3d")]
fn item_projective_matrix(
    affine: crate::render::math3d::Mat3,
    rotation: Option<(crate::render::math3d::Axis, f32, Point)>,
) -> crate::render::math3d::Mat4 {
    use crate::render::math3d::{Mat3, Mat4};

    let affine = Mat4::from_affine(affine);
    let Some((axis, angle, origin)) = rotation else {
        return affine;
    };
    // A zero turn is the affine, bit for bit. Composing the perspective anyway would leave a
    // homogeneous matrix that is mathematically the affine but not equal to it, which would send
    // a flat control down the projective raster path (and make "identity leaves pixels unchanged"
    // false by a rounding step).
    if angle == 0.0 {
        return affine;
    }
    let distance = ITEM_PERSPECTIVE_DISTANCE;
    let origin_x = origin.x as f32;
    let origin_y = origin.y as f32;
    // Translate the pivot to zero, turn about it, move the plane in front of the eye, project,
    // scale the normalised projection back to pixels, and put the pivot back where it was.
    let projective = Mat4::translation(-origin_x, -origin_y, 0.0)
        .then(&Mat4::rotation(axis, angle))
        .then(&Mat4::translation(0.0, 0.0, -distance))
        .then(&Mat4::perspective(core::f32::consts::FRAC_PI_2, 1.0, distance * 0.5, distance * 4.0))
        .then(&Mat4::from_affine(Mat3::scaling(distance, distance)))
        .then(&Mat4::translation(origin_x, origin_y, 0.0));
    affine.then(&projective)
}

/// Shared widget state and signals used by concrete controls.
///
/// Every widget in the crate embeds one of these and exposes it through
/// [`crate::widget::Widget::base`] / `base_mut`, so this is the set of
/// capabilities every control inherits:
///
/// * identity — [`Self::id`] and [`Self::kind`]
/// * geometry — [`Self::geometry`] plus optional [`Self::min_size`] and
///   [`Self::max_size`] hints, which the widget itself never enforces
/// * a parent/child tree of [`ObjectId`]s — a *declaration* of nesting, not
///   ownership; nothing here keeps the referenced widgets alive and nothing
///   updates the links when a widget is destroyed
/// * visibility and enablement flags, which this type only stores and reports
///   — [`Self::handle_event`] does not consult them
/// * tooltip text, DPI scale factor, and a [`WidgetStyle`]
/// * the standard signals listed below, emitted by [`Self::handle_event`]
///
/// Construct with [`Self::new`]. The only invariants this type keeps are that the
/// DPI scale is at least `0.1`, that an id is unique per instance, and that
/// [`Self::remove_child`] removes all occurrences of the given id; everything
/// else is plain state the owner is responsible for keeping consistent.
pub struct BaseWidget {
    pub(crate) object: Object,
    pub(crate) kind: WidgetKind,
    pub(crate) geometry: Rect,
    /// The rectangle this control's **own paint and its whole subtree** is confined to, or `None`.
    ///
    /// [`crate::Widget::children_clip`] confines a container's descendants to a viewport, but the
    /// node itself still paints wherever its draw calls reach. A surface has the stronger
    /// guarantee: the platform rasterises it into a buffer of its own rectangle, so nothing it
    /// paints can land outside that box. When a backend cannot host a surface and
    /// [`crate::mount_surface`] adopts the widget into the window tree instead, that guarantee has
    /// to survive, or a control with an open popup paints over a neighbour.
    ///
    /// `None` on every control that was never adopted, so ordinary tree children keep painting
    /// their popups outside their geometry exactly as before.
    pub(crate) paint_clip: Option<Rect>,
    /// Settled item-level affine matrix, compiled only with the `3d` feature.
    ///
    /// The matrix is the transform applied to this control's own drawing, not to its
    /// children or its hit-test rectangle. It is stored in the same representation the batch
    /// replay stack accepts, so a control can record it as `PushTransform` without a second
    /// conversion.
    #[cfg(feature = "3d")]
    pub(crate) item_transform: crate::render::math3d::Mat3,
    /// Settled pseudo-3D rotation, or `None` when the control is flat.
    ///
    /// Kept beside the affine rather than folded into it because the two are independent
    /// setters: [`BaseWidget::set_item_transform`] leaves this untouched and
    /// [`BaseWidget::set_rotation`] leaves the affine untouched. The composite both produce is
    /// [`BaseWidget::item_projective_transform`].
    #[cfg(feature = "3d")]
    pub(crate) item_rotation: Option<(crate::render::math3d::Axis, f32, Point)>,
    /// The composed affine + pseudo-3D matrix.
    ///
    /// Identity until either setter is called. This is what a control records as a projective
    /// push when the rotation is not the identity; the affine-only path keeps using
    /// [`Self::item_transform`].
    #[cfg(feature = "3d")]
    pub(crate) item_projective: crate::render::math3d::Mat4,
    /// The mesh this control draws through [`Self::camera_3d`], or `None` when it draws none.
    #[cfg(feature = "3d")]
    pub(crate) mesh_3d: Option<crate::render::mesh3d::Mesh3D>,
    /// Model matrix applied to [`Self::mesh_3d`].
    #[cfg(feature = "3d")]
    pub(crate) model_3d: crate::render::math3d::Mat4,
    /// The camera [`Self::mesh_3d`] is drawn through, or `None` until one is set.
    #[cfg(feature = "3d")]
    pub(crate) camera_3d: Option<crate::render::mesh3d::Camera>,
    /// Authoritative minimum size bound (G-301).
    ///
    /// Enforced by [`BaseWidget::set_geometry`], reported through `Widget::hints`, and the
    /// single store [`crate::widget::Window::set_min_size`] forwards into. There is no parallel
    /// window-level copy to keep in sync.
    pub(crate) min_size: Option<Size>,
    /// Authoritative maximum size bound (G-301); see [`BaseWidget::min_size`].
    pub(crate) max_size: Option<Size>,
    pub(crate) parent: Option<ObjectId>,
    /// Child widget IDs. Under mini, this is a fixed-capacity `MiniVec<ObjectId, 64>`
    /// (compile-time known size, no heap alloc). Under desktop, `alloc::vec::Vec`.
    pub(crate) children: crate::compat::MiniVec<ObjectId>,
    /// How many additions were refused because `children` was at its fixed capacity.
    ///
    /// Always zero on desktop builds, where the list is unbounded. On the mini profile it is the
    /// only trace of a child that could not be stored: the failing `push` result used to be
    /// discarded outright.
    pub(crate) child_overflow_count: usize,
    pub(crate) visible: bool,
    pub(crate) enabled: bool,
    pub(crate) mouse_pressed: bool,
    pub(crate) tooltip: crate::compat::MiniString,
    pub(crate) dpi_scale: f32,
    pub(crate) style: WidgetStyle,
    pub(crate) connection_scope: ConnectionScope,
    /// Emitted when a click-like interaction is received.
    pub clicked: GenericSignal,
    /// Emitted when hover/move interaction is observed.
    pub hover: Signal1<Point>,
    /// Emitted when mouse/pointer button is pressed.
    pub mouse_down: Signal1<(Point, u32)>,
    /// Emitted when mouse/pointer button is released.
    pub mouse_up: Signal1<(Point, u32)>,
    /// Emitted when keyboard key is pressed.
    pub key_down: Signal1<(u32, u32)>,
    /// Emitted when keyboard key is released.
    pub key_up: Signal1<(u32, u32)>,
    /// Emitted when focus-like state is gained.
    pub focus_gained: GenericSignal,
    /// Emitted when focus-like state is lost.
    pub focus_lost: GenericSignal,
    /// Emitted when redraw is requested.
    pub redraw_requested: GenericSignal,
    /// Emitted when layout is requested.
    pub layout_requested: GenericSignal,
    /// Emitted when a stateful value changes (e.g., slider value, checkbox state).
    pub changed: GenericSignal,
    /// Emitted when this control is **closed** or dismissed as a lifecycle fact.
    ///
    /// # Why this lives on `BaseWidget`
    ///
    /// Controls that can be closed (`Window`, `Dialog`, `PopupWindow`, `NavigationDrawer`, a
    /// snackbar/bottom-sheet dismissal) each declared their **own** `closed`/`dismissed` signal, so
    /// there was no one signal the handle layer could connect `on_close` to. The published `closed`
    /// event therefore had no producer reachable from the handle/JSON route, which is why
    /// `JsonTriggerMarker::Closed` had to refuse `on_close` outright. One base signal makes the
    /// meaning uniform: a control emits *this* when it closes, and a control-specific signal (where
    /// one exists) is emitted alongside it for its own listeners.
    ///
    /// Not emitted for a mere visibility toggle — closing is the lifecycle transition, and
    /// `BaseWidget::set_visible` is a rendering concern.
    pub closed: GenericSignal,
    /// Whether [`Self::request_redraw`] has ever been called on this widget.
    ///
    /// Set once and never cleared, because it answers a question about the control's
    /// whole life rather than about the current frame: "does this control ever ask to be
    /// repainted?". A surface that never asks keeps `RepaintMode::Full` and pays no
    /// bookkeeping, which is the trade-off `widget::runtime::should_track_damage`
    /// makes.
    ///
    /// A `Cell` rather than a plain `bool` because [`Self::request_redraw`] takes
    /// `&self`: the flag has to be written from a shared borrow, and the alternative —
    /// threading `&mut self` through ~1000 call sites — is exactly the churn the single
    /// chokepoint exists to avoid. Only this one bit is interior-mutable; a write is a
    /// non-atomic store that cannot tear, so no data race is introduced.
    ///
    /// Read back by `widget::runtime::should_track_damage` — a plain code span rather
    /// than a link because that module is not compiled on `mini`, and a doc link that
    /// resolves only on some profiles fails the doc build on the others.
    pub(crate) ever_requested_redraw: core::cell::Cell<bool>,
    /// Whether this control declared that it drives its own animation frames.
    ///
    /// Set by [`Self::declare_self_driving_animation`] and read through
    /// [`crate::widget::Widget::manages_own_repaint`], which is how
    /// [`crate::widget::draw_bridge::draw_of`] avoids advancing a self-driving animation on every
    /// paint. Deliberately **separate** from [`Self::ever_requested_redraw`]: that one is `true`
    /// for almost every control (constructors ask for a first frame) and is already used by
    /// `runtime::should_track_damage`, so one flag could not answer both questions.
    ///
    /// A `Cell` for the same reason as the flag above — the declaration is made from inside
    /// `Draw::draw`, which has only `&mut self` but not a route back through the trait object's
    /// owner.
    pub(crate) self_driving_animation: core::cell::Cell<bool>,
    /// Whether the pointer is currently over this widget.
    ///
    /// # Why this lives here and not in each control
    ///
    /// The runtime already decides *which* control the pointer is over —
    /// `widget::runtime::dispatch_hover_transition` synthesises exactly one
    /// `MouseEnter`/`MouseLeave` pair as the pointer crosses a boundary — so "am I
    /// hovered?" is a fact the base class can record once. Controls that each
    /// re-derive it from `MouseMove` coordinates (as `Button` used to) get a
    /// different answer from the one the runtime already committed to, and the rest
    /// never answer at all. Recording it here is what makes `widget_state()` able to
    /// report `Hover` for a control that overrides nothing.
    pub(crate) hovered: bool,
    /// Whether a *gesture* is live on this widget, and the widget should paint
    /// pressed.
    ///
    /// Distinct from [`Self::grabbed`]: this one answers "should I look held", and a
    /// pointer that drags off the control clears it while the grab stays. A control
    /// that tracked only this bit could not tell "the pointer wandered off" from "the
    /// gesture ended", which is why the pair exists (see [`Self::grabbed`]).
    pub(crate) pressed: bool,
    /// Whether this widget currently owns the pointer gesture.
    ///
    /// Set on a press that resolves to this widget and cleared on release or ungrab.
    /// A widget that owns the grab keeps receiving move/release events even after the
    /// pointer leaves its rectangle, which is what lets a drag start inside and finish
    /// outside — and is exactly why `pressed` and `grabbed` cannot be one flag.
    pub(crate) grabbed: bool,
    /// Why this widget has keyboard focus, or `None` when it does not.
    ///
    /// The reason is stored, not just the fact, because it answers a *second* question
    /// at paint time: whether to draw the focus ring. A pointer press focuses a control
    /// without a ring; `Tab` and shortcuts focus it with one
    /// ([`FocusReason::draws_focus_ring`]). Storing the reason is therefore the one
    /// derivation both [`crate::widget::Widget::widget_state`] and a draw path need.
    pub(crate) focus_reason: Option<FocusReason>,
    /// Paint order among siblings, and hit-test priority (the sibling ordering `raise()`/`lower()`
    /// expresses in pointer-driven toolkits).
    ///
    /// Siblings are painted in ascending order and hit-tested in descending order, so a higher
    /// value is both "paints on top" and "receives the pointer first". The default `0` keeps
    /// declaration order for every control that never sets it, which is why the three callers in
    /// `runtime` only re-sort when a sibling actually declares a non-zero value.
    pub(crate) z_index: i32,
}

/// Why a DPI scale was refused.
///
/// Returned by [`BaseWidget::try_set_dpi_scale`]. The only refusal is a non-finite value:
/// a positive scale below the floor is clamped rather than refused, and an unchanged value
/// is a successful no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpiScaleError {
    /// The argument was `NaN` or an infinity, so no finite scale could be derived from it.
    NonFinite,
}

impl core::fmt::Display for DpiScaleError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NonFinite => formatter.write_str("the DPI scale must be finite"),
        }
    }
}

impl core::error::Error for DpiScaleError {}

impl BaseWidget {
    /// Create base widget state and core signals.
    ///
    /// Starts visible and enabled, with no parent or children, an empty tooltip,
    /// DPI scale `1.0` (i.e. unscaled pixels), a default [`WidgetStyle`], and all
    /// signals unconnected. The widget's [`ObjectId`] is freshly allocated, as is
    /// the object name `class_name`, which is used for debugging and object
    /// lookup rather than for behaviour.
    pub fn new(kind: WidgetKind, geometry: Rect, class_name: &'static str) -> Self {
        Self {
            object: Object::new(class_name),
            kind,
            geometry,
            paint_clip: None,
            #[cfg(feature = "3d")]
            item_transform: crate::render::math3d::Mat3::IDENTITY,
            #[cfg(feature = "3d")]
            item_rotation: None,
            #[cfg(feature = "3d")]
            item_projective: crate::render::math3d::Mat4::IDENTITY,
            #[cfg(feature = "3d")]
            mesh_3d: None,
            #[cfg(feature = "3d")]
            model_3d: crate::render::math3d::Mat4::IDENTITY,
            #[cfg(feature = "3d")]
            camera_3d: None,
            min_size: None,
            max_size: None,
            parent: None,
            children: crate::compat::MiniVec::new(),
            child_overflow_count: 0,
            visible: true,
            enabled: true,
            mouse_pressed: false,
            tooltip: crate::compat::MiniString::new(),
            dpi_scale: 1.0,
            style: WidgetStyle::default(),
            connection_scope: ConnectionScope::new(),
            clicked: GenericSignal::new(),
            hover: Signal1::new(),
            mouse_down: Signal1::new(),
            mouse_up: Signal1::new(),
            key_down: Signal1::new(),
            key_up: Signal1::new(),
            focus_gained: GenericSignal::new(),
            focus_lost: GenericSignal::new(),
            redraw_requested: GenericSignal::new(),
            layout_requested: GenericSignal::new(),
            changed: GenericSignal::new(),
            closed: GenericSignal::new(),
            ever_requested_redraw: core::cell::Cell::new(false),
            self_driving_animation: core::cell::Cell::new(false),
            hovered: false,
            pressed: false,
            grabbed: false,
            focus_reason: None,
            z_index: 0,
        }
    }
    // -- Base accessors --
    /// The widget's unique identifier, shared with its backing [`Object`].
    pub fn id(&self) -> ObjectId {
        self.object.id()
    }
    /// The kind of control this widget is; fixed at construction.
    pub fn kind(&self) -> WidgetKind {
        self.kind
    }
    /// The widget's rectangle in parent-relative coordinates, in logical pixels.
    ///
    /// The stored value is the last rectangle this widget accepted: for an explicit
    /// [`Self::set_geometry`] it is the clamped extent, and for a layout write it is the
    /// rectangle the layout assigned. No clipping against the parent is performed.
    pub fn geometry(&self) -> Rect {
        self.geometry
    }
    /// Replaces the widget's rectangle, clamped to its declared size bounds.
    ///
    /// `min_size`/`max_size` are no longer advisory (C11=A): the layout's
    /// [`crate::widget::Widget::hints`] reports them, and this setter enforces the same
    /// bounds on direct writes so a programmatic resize cannot bypass them. The position
    /// is never clamped — only the extent.
    ///
    /// # Repaint
    ///
    /// A rectangle that differs from the stored one requests a redraw and a layout pass,
    /// because geometry is a pixel-visible fact: the control occupies a different area and
    /// its children are positioned from it. A call that clamps to the value already stored
    /// is a no-op, so a layout pass that reasserts the same rectangle every frame does not
    /// enqueue work.
    pub fn set_geometry(&mut self, geometry: Rect) {
        let mut geometry = geometry;
        if let Some(min) = self.min_size {
            geometry.width = geometry.width.max(min.width);
            geometry.height = geometry.height.max(min.height);
        }
        if let Some(max) = self.max_size {
            // A contradictory declaration is a caller bug, not a value to silently choose
            // between: report it in debug builds and let the maximum win in release so a
            // widget can never be forced to an impossible size.
            debug_assert!(
                self.min_size.map(|min| min.width <= max.width && min.height <= max.height)
                    != Some(false),
                "min_size must not exceed max_size"
            );
            geometry.width = geometry.width.min(max.width);
            geometry.height = geometry.height.min(max.height);
        }
        if geometry == self.geometry {
            return;
        }
        self.geometry = geometry;
        self.request_layout();
        self.request_redraw();
    }

    /// The rectangle this control's own paint and subtree are confined to, or `None`.
    ///
    /// See the `paint_clip` field for why the distinction from
    /// [`crate::Widget::children_clip`] exists. This is an *external* constraint imposed by the
    /// host that mounted the control (see [`crate::mount_surface`]), not a control's own layout
    /// decision, which is why it lives in the base state rather than in each control.
    pub fn paint_clip(&self) -> Option<Rect> {
        self.paint_clip
    }

    /// Sets the rectangle this control's own paint and subtree are confined to.
    ///
    /// A change requests a redraw: the constraint is pixel-visible, since it decides which of the
    /// control's paint calls survive.
    pub fn set_paint_clip(&mut self, clip: Option<Rect>) {
        if self.paint_clip == clip {
            return;
        }
        self.paint_clip = clip;
        self.request_redraw();
    }

    /// Sets the item-level affine used by the control's own drawing (`3d` feature only).
    ///
    /// `origin` is the rotation/scale centre in the control's local pixel coordinates.
    /// Rotation is in radians; a positive angle turns the local x axis toward the local y
    /// axis, which reads as clockwise in the render coordinate system (y grows downward).
    /// A negative scale mirrors that axis.
    ///
    /// # Reduced motion
    ///
    /// The matrix is installed as the **settled** state in the same call; there is no
    /// in-between value in this API. That is precisely the reduced-motion contract, so a
    /// first frame under [`crate::style::environment::EnvironmentSnapshot::prefers_reduced_motion`]
    /// already shows the final transform. A caller that animates towards a transform must
    /// interpolate its own parameters and call this once with the final values when reduced
    /// motion is on.
    ///
    /// # Reachability
    ///
    /// The `3d` feature is an **enabling API with no in-crate consumer**:
    /// [`Self::set_item_transform`], [`Self::set_rotation`], [`Self::set_mesh_3d`] and
    /// [`Self::mesh_3d_command`] are called nowhere outside this file (verified by grep, G-228 /
    /// T3-35). The renderer's projective-transform stack and mesh replay are wired and tested, so
    /// a host can drive them today; nothing in the library, the demos or the examples does. That
    /// is stated here rather than presenting the feature as exercised by the shipped controls.
    #[cfg(feature = "3d")]
    pub fn set_item_transform(&mut self, rotation_radians: f32, scale: (f32, f32), origin: Point) {
        // A non-finite parameter would poison every mapped point (and a NaN rectangle draws
        // nothing), so it is replaced by the identity value for that parameter rather than
        // stored as-is.
        let rotation = if rotation_radians.is_finite() { rotation_radians } else { 0.0 };
        let scale_x = if scale.0.is_finite() { scale.0 } else { 1.0 };
        let scale_y = if scale.1.is_finite() { scale.1 } else { 1.0 };
        let origin_x = origin.x as f32;
        let origin_y = origin.y as f32;

        // Translate the origin to zero, scale and rotate there, then translate it back.
        self.item_transform = crate::render::math3d::Mat3::translation(-origin_x, -origin_y)
            .then(&crate::render::math3d::Mat3::scaling(scale_x, scale_y))
            .then(&crate::render::math3d::Mat3::rotation(rotation))
            .then(&crate::render::math3d::Mat3::translation(origin_x, origin_y));
        self.item_projective = item_projective_matrix(self.item_transform, self.item_rotation);
    }

    /// Sets a settled pseudo-3D rotation of the control's own drawing (`3d` feature only).
    ///
    /// `axis` is the local axis the control turns about, `angle_radians` is the angle, and
    /// `origin` is the pivot in the control's local pixel coordinates. A rotation about `Y`
    /// turns the control like a card; about `X` like a flap; about `Z` is the same plane
    /// rotation [`Self::set_item_transform`] already offers, routed through the projective path so
    /// a caller can mix the two APIs without two conventions.
    ///
    /// # Perspective
    ///
    /// The control's plane is placed [`ITEM_PERSPECTIVE_DISTANCE`] pixels in front of the eye and
    /// projected with a 90° vertical field of view. The corners of the item are then
    /// **perspective-divided**, which is what makes the far edge of a turned card shorter than
    /// the near edge rather than scaling the two equally.
    ///
    /// # Composition with [`Self::set_item_transform`]
    ///
    /// The affine is applied **first**, then this rotation about `origin`, both in the control's
    /// local coordinate system: `P = rotate(origin) * affine`. Each setter leaves the other's
    /// parameter untouched and recomputes the composite, so the last call does not erase the
    /// previous one. The order is fixed by this method, not by call order.
    ///
    /// # Reduced motion
    ///
    /// Like [`Self::set_item_transform`], the value is installed as the settled state; a caller
    /// that animates a turn interpolates the angle itself and calls this once with the final
    /// value when reduced motion is on.
    #[cfg(feature = "3d")]
    pub fn set_rotation(
        &mut self,
        axis: crate::render::math3d::Axis,
        angle_radians: f32,
        origin: Point,
    ) {
        let angle = if angle_radians.is_finite() { angle_radians } else { 0.0 };
        self.item_rotation = Some((axis, angle, origin));
        self.item_projective = item_projective_matrix(self.item_transform, self.item_rotation);
        self.request_redraw();
    }

    /// The settled pseudo-3D rotation, or `None` when the control is flat.
    ///
    /// Returns the exact `(axis, angle, origin)` last passed to [`Self::set_rotation`].
    #[cfg(feature = "3d")]
    pub fn item_rotation(&self) -> Option<(crate::render::math3d::Axis, f32, Point)> {
        self.item_rotation
    }

    /// The composed affine + pseudo-3D matrix, ready to push as a projective transform.
    ///
    /// It is the affine alone when no rotation is set, so the identity case maps every point to
    /// itself exactly.
    #[cfg(feature = "3d")]
    pub fn item_projective_transform(&self) -> crate::render::math3d::Mat4 {
        self.item_projective
    }

    /// The settled item matrix, in the affine representation.
    ///
    /// Applying it to every primitive maps the control's own rotation and scale onto the drawing.
    /// It is the identity until [`Self::set_item_transform`] is called.
    #[cfg(feature = "3d")]
    pub fn item_transform(&self) -> crate::render::math3d::Mat3 {
        self.item_transform
    }

    /// Sets the triangle mesh this control draws through its 3D camera (`3d` feature only).
    ///
    /// `model` places the mesh in world space; [`Self::set_camera_3d`] supplies the eye and the
    /// projection. The control's own [`Self::geometry`] is the viewport the camera projects into, so
    /// the mesh occupies the rectangle the control reports — the command it produces is
    /// [`Self::mesh_3d_command`].
    ///
    /// A control draws nothing three-dimensional until both a mesh and a camera are set. An
    /// identical mesh and model leave the stored state and the redraw state untouched.
    #[cfg(feature = "3d")]
    pub fn set_mesh_3d(
        &mut self,
        mesh: crate::render::mesh3d::Mesh3D,
        model: crate::render::math3d::Mat4,
    ) {
        if self.mesh_3d.as_ref() == Some(&mesh) && self.model_3d == model {
            return;
        }
        self.mesh_3d = Some(mesh);
        self.model_3d = model;
        self.request_redraw();
    }

    /// Removes the control's mesh, so it draws no 3D geometry (`3d` feature only).
    ///
    /// The camera is kept: setting a mesh again reuses it. Clearing an already-empty mesh is a
    /// no-op.
    #[cfg(feature = "3d")]
    pub fn clear_mesh_3d(&mut self) {
        if self.mesh_3d.take().is_some() {
            self.request_redraw();
        }
    }

    /// The control's mesh, or `None` when it draws no 3D geometry (`3d` feature only).
    #[cfg(feature = "3d")]
    pub fn mesh_3d(&self) -> Option<&crate::render::mesh3d::Mesh3D> {
        self.mesh_3d.as_ref()
    }

    /// The model matrix applied to [`Self::mesh_3d`] (`3d` feature only).
    #[cfg(feature = "3d")]
    pub fn model_3d(&self) -> crate::render::math3d::Mat4 {
        self.model_3d
    }

    /// Sets the camera the control's mesh is drawn through (`3d` feature only).
    ///
    /// The camera is plain data and is sanitised by the projection itself, so an inconsistent eye, a
    /// zero field of view or an inverted clip range still produces a defined picture. The call
    /// requests a redraw only when the camera actually changes.
    #[cfg(feature = "3d")]
    pub fn set_camera_3d(&mut self, camera: crate::render::mesh3d::Camera) {
        if self.camera_3d == Some(camera) {
            return;
        }
        self.camera_3d = Some(camera);
        self.request_redraw();
    }

    /// The control's 3D camera, or `None` until [`Self::set_camera_3d`] is called (`3d` feature only).
    #[cfg(feature = "3d")]
    pub fn camera_3d(&self) -> Option<crate::render::mesh3d::Camera> {
        self.camera_3d
    }

    /// Builds the storable command that draws this control's mesh, if it has both a mesh and a
    /// camera (`3d` feature only).
    ///
    /// The viewport is [`Self::geometry`]. A control nested inside a container is drawn at its
    /// parent's origin, which this type does not know; a caller that records the command for a
    /// nested control offsets the viewport itself, exactly as it does for any other primitive.
    #[cfg(feature = "3d")]
    pub fn mesh_3d_command(&self) -> Option<crate::render::RenderCommand> {
        let mesh = self.mesh_3d.as_ref()?;
        let camera = self.camera_3d?;
        Some(crate::render::RenderCommand::DrawMesh3D {
            mesh: mesh.clone(),
            model: self.model_3d,
            camera,
            viewport: self.geometry,
        })
    }
    /// The minimum size, or `None` when unset. Enforced by `set_geometry` and reported
    /// through [`crate::widget::Widget::hints`].
    ///
    /// This is the authoritative bound store (G-301): [`crate::widget::Window`]'s
    /// `min_size`/`set_min_size` read and write the same value rather than keeping a parallel
    /// copy.
    pub fn min_size(&self) -> Option<Size> {
        self.min_size
    }
    /// The maximum size, or `None` when unset. Enforced by `set_geometry` and reported
    /// through [`crate::widget::Widget::hints`].
    ///
    /// Authoritative, for the same reason as [`BaseWidget::min_size`] (G-301).
    pub fn max_size(&self) -> Option<Size> {
        self.max_size
    }
    /// Sets the minimum size; `None` clears it.
    ///
    /// The bound is enforced by [`Self::set_geometry`] and consumed by
    /// `Widget::hints`, so a layout is told the same floor the widget enforces itself.
    /// A changed bound requests a layout pass, because the extent the layout may assign
    /// has changed.
    pub fn set_min_size(&mut self, min_size: Option<Size>) {
        if self.min_size == min_size {
            return;
        }
        self.min_size = min_size;
        self.request_layout();
    }
    /// Sets the maximum size; `None` clears it.
    ///
    /// The bound is enforced by [`Self::set_geometry`] and consumed by
    /// `Widget::hints`, so a layout is told the same ceiling the widget enforces itself.
    /// A changed bound requests a layout pass for the same reason as
    /// [`Self::set_min_size`].
    pub fn set_max_size(&mut self, max_size: Option<Size>) {
        if self.max_size == max_size {
            return;
        }
        self.max_size = max_size;
        self.request_layout();
    }
    /// The parent's id, or `None` for a root widget. Stored as-is.
    pub fn parent(&self) -> Option<ObjectId> {
        self.parent
    }
    /// Sets the parent id; `None` detaches the widget.
    ///
    /// This does *not* update the old or new parent's child list, so the two
    /// directions must be kept in sync by the caller.
    pub fn set_parent(&mut self, parent: Option<ObjectId>) {
        self.parent = parent;
    }
    /// The ids of this widget's children, in insertion order.
    ///
    /// The list can contain ids of widgets that no longer exist; this type never
    /// validates or reclaims entries.
    ///
    /// # Traversal obligation (G-304)
    ///
    /// A caller walking this list **must** skip entries that no longer resolve to a mounted
    /// widget and **must** tolerate the same id appearing more than once: [`BaseWidget::add_child`]
    /// does not reject duplicates, and a destroyed child is not guaranteed to have been removed
    /// from this list. The live/dead check belongs to the walker because `BaseWidget` holds only
    /// ids and cannot consult the registry; use `crate::widget::runtime::with_widget` (or a
    /// registry lookup) before descending into an id. Iteration order is insertion order and is
    /// not changed by this obligation.
    pub fn children(&self) -> &[ObjectId] {
        &self.children
    }

    #[cfg(not(alloc_frugal))]
    fn submit_a11y_children_changed(&self) {
        if let Some(id) = crate::widget::runtime::registry_id_of(self.id()) {
            crate::widget::a11y_submit::submit_structure_changed(id);
        }
    }
    /// Appends `child` to the child list, without touching the child's own parent
    /// link.
    ///
    /// Duplicates are *not* rejected, so adding the same id twice requires two
    /// removals to undo.
    ///
    /// # Capacity
    ///
    /// On desktop builds the list grows without bound and this always succeeds. Under the
    /// `alloc_frugal` (mini) profile the list is a fixed-capacity `heapless::Vec<_, 64>`: an
    /// add past 64 is refused. Use [`BaseWidget::try_add_child`] when the caller must know, or
    /// [`BaseWidget::child_capacity`]/[`BaseWidget::child_overflow_count`] to observe it
    /// afterwards.
    pub fn add_child(&mut self, child: ObjectId) {
        let _ = self.try_add_child(child);
    }

    /// Links `child` under this widget in **both** directions, and reports whether it was stored.
    ///
    /// # Why this exists next to [`BaseWidget::add_child`]
    ///
    /// `add_child` appends to this widget's list and, by its own documentation, deliberately does
    /// not touch the child's parent link — and `set_parent` symmetrically does not update any child
    /// list. That is the right design *for `BaseWidget`*: it owns no registry, so it cannot reach
    /// the child to write the other half. The consequence, though, is that every host which puts a
    /// child on the tree has to remember both writes, and BLUE22 §B.6 rule 5 exists because eight
    /// of them did not:
    ///
    /// * `window`, `popup_window`, `tab_widget` (`add_tab`, `insert_tab`), `tool_box`
    ///   (`add_item`, `insert_item`), `mdi_area` (`add_sub_window`), `collapsible_pane`,
    ///   `stacked_widget` (`add_widget`, `insert_widget`) and `refresh_control` each wrote the
    ///   child list alone.
    ///
    /// The visible effect is that the child believes it has no parent, so no tree walk descending
    /// from the root — drawing, hit-testing, focus discovery, the accessibility submit — ever
    /// reaches it. The control is on screen and unreachable.
    ///
    /// This is that second write, named, so a host has one call to make instead of a rule to
    /// remember. It reports `false` when the child list refused the id (the mini profile's fixed
    /// capacity), and in that case it does **not** set the parent: a child whose parent claims it
    /// but whose name is in no list is the same orphan from the other side.
    ///
    /// # Why the child's previous parent is unlinked
    ///
    /// A child has exactly one parent, and adoption is ordinary: a control created under a window
    /// is then given to a dialog's content box, a tab page, a scroll area's viewport or a
    /// splitter's pane. Leaving it in the window's child list made the tree painter visit it
    /// twice — once under the window without the new container's clip, once in its container —
    /// and the unclipped copy is the one the user sees. The removal happens here, in the one
    /// primitive every container already calls, rather than in each of the eleven call sites.
    ///
    /// # Why the child is reached through the runtime
    ///
    /// `BaseWidget` holds only an `ObjectId`, so the parent half lives on the *child's own* base.
    /// The lookup is a no-op when the child is not mounted — a host built and linked before its
    /// children exist is a supported order, and it must not panic.
    ///
    /// # Why the alloc-frugal profile refuses rather than half-links
    ///
    /// `widget::runtime` is compiled out of the mini/embedded profiles, so there is no registry to
    /// reach a child through and the parent half of the link cannot be written at all. Recording
    /// the id in the child list anyway would produce exactly the state this method exists to
    /// prevent — a child that is on screen, in a list, and reachable by no walk — so the call
    /// reports `false` and writes nothing. Callers already treat `false` as "the link was not
    /// made" (the capacity arm returns it for the same reason), and those profiles pair children
    /// through the platform's own container APIs instead of this base.
    pub fn add_child_linked(&mut self, child: ObjectId) -> bool {
        if child == 0 || child == self.id() {
            return false;
        }
        #[cfg(alloc_frugal)]
        {
            // No registry to reach the child through — see the note above.
            let _ = child;
            false
        }
        #[cfg(not(alloc_frugal))]
        {
            // The parent link is written in the **registry** id space. A mounted widget has two
            // ids — the object's own and the registry's — and every tree walk (draw, hit test,
            // focus, accessibility) descends from the registry id. Writing the object id here
            // made `parent()` name an id the walk never visits.
            let parent =
                crate::widget::runtime::registry_id_of(self.id()).unwrap_or_else(|| self.id());
            if child == parent {
                return false;
            }
            // A child has exactly one parent. A control created under a window is in the
            // window's child list; adopting it into a dialog's content box, a tab page, a
            // scroll area's viewport or a splitter's pane has to take it out of that list.
            // Without the removal the tree painter draws it twice — once unclipped under the
            // window, once in its real container — and the unclipped copy is the one seen.
            let previous =
                crate::widget::runtime::with_widget(child, |child| child.parent()).flatten();
            if let Some(previous) = previous {
                if previous != parent {
                    crate::widget::runtime::with_widget_mut(previous, |old_parent| {
                        old_parent.base_mut().remove_child(child);
                    });
                }
            }
            // Already in this list: the link exists in both directions, so storing the id a
            // second time would paint the child twice and make one `remove_child` leave a
            // copy behind. Re-adoption is ordinary for the loader, which mounts a declared
            // child under its container and then lets the container's own content entry
            // (`ScrollArea::set_widget`, `StackedWidget::add_widget`, …) claim it.
            if self.children.contains(&child) {
                // Still write the parent half: the documented contract is *both* directions,
                // and a caller that reached the list through `add_child` (which deliberately
                // does not touch the child) relies on this call to finish the link.
                crate::widget::runtime::with_widget_mut(child, |child| {
                    child.set_parent(Some(parent));
                });
                self.request_layout();
                return true;
            }
            if !self.try_add_child(child) {
                return false;
            }
            crate::widget::runtime::with_widget_mut(child, |child| {
                child.set_parent(Some(parent));
            });
            // A new child changes the extent this container may assign. `add_child` requests a
            // layout and nine of the thirteen `add_child_linked` callers had to remember to do
            // it themselves; doing it here makes the two entry points agree (G-322).
            self.request_layout();
            true
        }
    }

    /// Unlinks `child` from both directions, mirroring [`BaseWidget::add_child_linked`].
    ///
    /// # Why the parent link is cleared to `None` rather than left alone
    ///
    /// A removed child that still names a parent is an orphan that claims a home: a walk that
    /// reaches it from anywhere else believes it is still attached, and `parent()` answers with a
    /// container whose child list no longer contains it. Clearing the link is what makes removal
    /// observable from both sides.
    ///
    /// The list half is written in every profile; only the parent half needs the registry, which
    /// the alloc-frugal profiles compile out. There the entry is removed and the child's link is
    /// left as it was — the best that profile can do, and stated here rather than silently skipped.
    ///
    /// Returns whether the child was in this widget's list.
    pub fn remove_child_linked(&mut self, child: ObjectId) -> bool {
        let removed = self.children().contains(&child);
        self.remove_child(child);
        #[cfg(not(alloc_frugal))]
        if removed {
            crate::widget::runtime::with_widget_mut(child, |child| {
                child.set_parent(None);
            });
        }
        removed
    }

    /// Swaps the child at `old`'s position for `new`, keeping the paint order (C-004).
    ///
    /// Removing and re-adding a child appends it, which moves it behind every sibling; a splitter
    /// that replaces one pane would then paint its panes in a different order from the one it
    /// lays out. This keeps the slot and updates both parent links, mirroring
    /// [`BaseWidget::add_child_linked`] / [`BaseWidget::remove_child_linked`].
    ///
    /// Returns `false` when `old` is not a child, when `new` is already a different slot's child,
    /// or when `new` is not a mountable id.
    pub fn replace_child_linked(&mut self, old: ObjectId, new: ObjectId) -> bool {
        if old == new {
            return self.children().contains(&old);
        }
        let Some(index) = self.children.iter().position(|child| *child == old) else {
            return false;
        };
        if new == 0 || new == self.id() {
            return false;
        }
        if self.children.iter().enumerate().any(|(slot, child)| slot != index && *child == new) {
            return false;
        }
        self.children[index] = new;
        #[cfg(not(alloc_frugal))]
        {
            let parent =
                crate::widget::runtime::registry_id_of(self.id()).unwrap_or_else(|| self.id());
            if new == parent {
                self.children[index] = old;
                return false;
            }
            crate::widget::runtime::with_widget_mut(old, |child| child.set_parent(None));
            let previous =
                crate::widget::runtime::with_widget(new, |child| child.parent()).flatten();
            if let Some(previous) = previous {
                if previous != parent {
                    crate::widget::runtime::with_widget_mut(previous, |old_parent| {
                        old_parent.base_mut().remove_child(new);
                    });
                }
            }
            crate::widget::runtime::with_widget_mut(new, |child| {
                child.set_parent(Some(parent));
            });
        }
        self.request_layout();
        #[cfg(not(alloc_frugal))]
        {
            crate::widget::runtime::note_structure_changed();
            self.submit_a11y_children_changed();
        }
        true
    }

    /// Appends `child`, reporting whether it was stored.
    ///
    /// Returns `true` on desktop builds (unbounded) and on the mini profile while the list has
    /// room. Returns `false` when the mini profile's fixed capacity is reached, so a caller can
    /// react instead of losing the child. [`BaseWidget::child_overflow_count`] also records it,
    /// so the loss is observable even through [`BaseWidget::add_child`].
    pub fn try_add_child(&mut self, child: ObjectId) -> bool {
        #[cfg(alloc_frugal)]
        {
            // `heapless::Vec::push` fails atomically once the buffer is full. Counting the
            // refusal is what keeps this from being the silent drop it used to be: nothing
            // else in the widget layer was watching the discarded `Result`.
            match self.children.push(child) {
                Ok(()) => true,
                Err(_) => {
                    self.child_overflow_count = self.child_overflow_count.saturating_add(1);
                    false
                }
            }
        }
        #[cfg(not(alloc_frugal))]
        {
            self.children.push(child);
            // A child-list change alters every ancestor's painted bounds, which the retained
            // `subtree_metrics` table records — so it is stale from here (RD3-02). One bump at the
            // primitive covers `add_child`, `Widget::add_child` and `add_child_linked`.
            crate::widget::runtime::note_structure_changed();
            self.submit_a11y_children_changed();
            true
        }
    }

    /// The maximum number of children this widget can hold, or `None` when unbounded.
    ///
    /// `None` on desktop builds, where the child list is a growable `Vec`. On the mini profile
    /// it is the fixed capacity, so a caller building a large container can check before adding
    /// rather than discovering the loss afterwards.
    pub fn child_capacity(&self) -> Option<usize> {
        #[cfg(alloc_frugal)]
        {
            Some(crate::compat::MINI_VEC_CAPACITY)
        }
        #[cfg(not(alloc_frugal))]
        {
            None
        }
    }

    /// How many additions this widget refused because it was at capacity.
    ///
    /// Non-zero only on the mini profile, and only after [`BaseWidget::add_child`] or
    /// [`BaseWidget::try_add_child`] hit the cap. The counter exists because the previous
    /// behaviour discarded the failing `push` result outright: a container that dropped half its
    /// children looked identical to one that was never given them.
    pub fn child_overflow_count(&self) -> usize {
        self.child_overflow_count
    }
    /// Removes every occurrence of `child` from the child list, keeping the
    /// relative order of the rest.
    ///
    /// Only edits this list: the removed child's parent link is left pointing
    /// back here. Does nothing if `child` is not present.
    pub fn remove_child(&mut self, child: ObjectId) {
        let before = self.children.len();
        self.children.retain(|&id| id != child);
        if self.children.len() != before {
            // The subtree's painted bounds changed; see `try_add_child` (RD3-02). A no-op removal
            // does not bump, so a repeat call stays free.
            #[cfg(not(alloc_frugal))]
            {
                crate::widget::runtime::note_structure_changed();
                self.submit_a11y_children_changed();
            }
        }
    }
    /// Makes the widget visible by setting its visibility flag.
    ///
    /// # The subtree
    ///
    /// Child flags are deliberately **not** rewritten: a child remembers whether it was
    /// hidden in its own right, and clearing that on a parent's `show` would lose the
    /// distinction between "hidden by its container" and "hidden itself". The subtree
    /// effect is achieved at render time — every tree walk (draw, hit test, focus,
    /// accessibility) skips a child whose own flag is clear, so an invisible parent's
    /// descendants are never painted and never receive input. See
    /// `widget::runtime`'s `collect_draw_order` and `hit_test`, which both consult
    /// `is_visible` before descending.
    ///
    /// A call that does not change the flag is a no-op; a real change requests a redraw
    /// and a layout pass, because the visible area of the surface has changed.
    pub fn show(&mut self) {
        if self.visible {
            return;
        }
        self.visible = true;
        // Visibility is an input `subtree_metrics` reads, so the cached table is stale even
        // though the control's own rectangle did not move (RD3-02).
        #[cfg(not(alloc_frugal))]
        crate::widget::runtime::note_structure_changed();
        self.request_layout();
        self.request_redraw();
    }
    /// Hides the widget by clearing its visibility flag.
    ///
    /// Like [`Self::show`] this does not rewrite child flags; the subtree disappears
    /// because every tree walk skips a hidden widget before descending, so hiding a
    /// container hides its contents on screen without destroying their own state.
    ///
    /// A call that does not change the flag is a no-op; a real change requests a redraw
    /// and a layout pass.
    pub fn hide(&mut self) {
        if !self.visible {
            return;
        }
        self.visible = false;
        // See `show`: a hidden node's painted bounds and popup contribution change with the flag.
        #[cfg(not(alloc_frugal))]
        crate::widget::runtime::note_structure_changed();
        // A control hidden while hovered used to keep its hover state and its hover animation
        // until the next pointer move, and a tooltip could still pop up over it (WG-02).
        #[cfg(not(alloc_frugal))]
        crate::widget::runtime::clear_hover_for(self.id());
        // B2-01: a control hidden while focused must hand focus back. Otherwise keys and IME input
        // keep flowing into a subtree that is no longer on screen. `clear_focus` is the existing
        // primitive: it clears the manager and announces the loss through the normal path. During a
        // mutation the FocusLost delivery resolves to the lender and is skipped, which is correct —
        // the control being hidden is the one running this code.
        //
        // A container (a form page, a tab page) is the case the equality check missed: the widget
        // holding focus is a **descendant**, so hiding the container left the keyboard typing into
        // an invisible field. `focus_is_in_subtree` walks up from the focused control and covers
        // both the direct and the nested case.
        #[cfg(not(alloc_frugal))]
        if crate::widget::runtime::focus_is_in_subtree(self.id()) {
            crate::widget::runtime::clear_focus();
        }
        self.request_layout();
        self.request_redraw();
    }
    /// Whether the visibility flag is set. True unless [`Self::hide`] was called.
    pub fn is_visible(&self) -> bool {
        self.visible
    }
    /// Sets the enabled flag, which controls whether the widget accepts input.
    ///
    /// This type only stores the flag; concrete widgets are expected to check
    /// [`Self::is_enabled`] in their own event handling, as `MessageBox` does.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }
    /// Whether the widget is enabled. True unless [`Self::set_enabled`] cleared it.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// A foreground colour that honours the enabled flag.
    ///
    /// # Deprecated: it cannot follow the appearance
    ///
    /// This substitutes a fixed `DISABLED_FOREGROUND` grey, which measures **5.84:1** on a
    /// dark panel and **2.48:1** on a light one. One value cannot serve both appearances,
    /// so on the light one a disabled label was *less* readable than an enabled one —
    /// "disabled" reading as "the text went away". Use [`Self::disabled_ink_on`] for
    /// text/icon ink (derive it from the surface it is painted on) and
    /// [`Self::disabled_surface_near`] for fills (recede toward the window).
    ///
    /// # Why it is kept rather than deleted
    ///
    /// It has no callers in this crate, but it is the named proof of the defect the two
    /// replacements exist for — `tests/disabled_surface_probe.rs` cites it to explain why
    /// `disabled_ink_on` cannot be used on a fill. Removing the name would leave that
    /// reasoning without its referent.
    ///
    /// Widgets whose disabled appearance needs more than a colour swap (a dimmed
    /// track, a suppressed hover highlight) should still branch on
    /// [`Self::is_enabled`] directly.
    #[deprecated(
        note = "cannot follow the appearance: 2.48:1 on a light panel, under the 4.5:1 body-text \
                floor. Use `disabled_ink_on` for ink and `disabled_surface_near` for fills."
    )]
    pub fn effective_foreground(&self, enabled_color: crate::core::Color) -> crate::core::Color {
        if self.enabled {
            enabled_color
        } else {
            crate::core::Color::DISABLED_FOREGROUND
        }
    }

    /// A fill colour that honours the enabled flag.
    ///
    /// The counterpart to [`Self::effective_foreground`] for backgrounds: a disabled
    /// surface is desaturated toward the shared disabled tint rather than left at its
    /// full-strength colour, so a disabled panel does not read as an active one.
    ///
    /// Implemented as a channel-wise mix toward `DISABLED_FOREGROUND` rather than a
    /// flat replacement, which keeps each widget's own hue recognisable while making
    /// the reduced emphasis visible.
    ///
    /// # Deliberately **not** deprecated
    ///
    /// Unlike [`Self::effective_foreground`], this does not hardcode a grey: it goes
    /// through [`crate::core::Color::disabled_variant_of`], which is the name the
    /// `Pattern C` (disabled/secondary rendition) entries in
    /// `tools/surface_style_allowlist.txt` are still to be routed through. Deleting it
    /// would abandon that recorded migration, so it stays as the destination of that
    /// work even while it has no callers yet.
    pub fn effective_fill(&self, enabled_color: crate::core::Color) -> crate::core::Color {
        if self.enabled {
            enabled_color
        } else {
            crate::core::Color::disabled_variant_of(enabled_color)
        }
    }

    /// Text ink that honours the enabled flag **and the surface it is painted on**.
    ///
    /// # Why this takes a surface and `effective_foreground` does not
    ///
    /// `effective_foreground` substitutes a fixed `DISABLED_FOREGROUND` grey, which measures
    /// **5.84:1** on a dark panel and **2.48:1** on a light one. A single value cannot serve both
    /// appearances: on the light one it is under the 4.5:1 body-text floor, so a disabled label
    /// was less readable than an enabled one -- "disabled" reading as "the text went away". That
    /// is the same defect `dimensions::DISABLED_VEIL_ALPHA` documents, and it is why a disabled
    /// ink has to be derived from the surface it sits on rather than picked once.
    ///
    /// So this steps the surface **toward its own contrast colour** by that shared weight, which
    /// is the only direction that reads as "receded" on both appearances. It uses the same
    /// constant as the disabled veil on `label`/`frame`, so a disabled label, a disabled frame
    /// and a disabled button recede by one amount instead of three.
    ///
    /// ```text
    /// let ink = self.base.disabled_ink_on(panel_ink, panel_fill);
    /// ```
    pub fn disabled_ink_on(
        &self,
        enabled_ink: crate::core::Color,
        surface: crate::core::Color,
    ) -> crate::core::Color {
        if self.enabled {
            enabled_ink
        } else {
            surface.blend(&surface.contrast_color(), Self::disabled_ink_weight())
        }
    }

    /// Paints the focus ring with a surface derived from this control's own style.
    ///
    /// The two-argument form for controls whose draw has no ready-made surface colour: the
    /// resolved background, else the palette's window fill. A control that already holds a more
    /// precise surface (a derived panel tone) uses
    /// [`draw_focus_ring_if_needed`](Self::draw_focus_ring_if_needed) directly.
    pub fn draw_focus_ring(
        &self,
        context: &mut crate::render::RenderContext,
        rect: crate::core::Rect,
        radius: u32,
    ) {
        let surface = self.style().background_color.unwrap_or_else(|| {
            crate::style::palette_shared()
                .map(|colors| colors.background)
                .unwrap_or(crate::core::Color::WHITE)
        });
        self.draw_focus_ring_if_needed(context, rect, radius, surface);
    }

    /// Paints this control's focus ring, when it should show one.
    ///
    /// # Why this is one call per draw rather than two lines per control
    ///
    /// The ring geometry, the "is the control too small to ring" guard, the ink rule and the
    /// reason gate (`draws_focus_ring`) are the same for every control. A control that keeps
    /// its own copy has to remember all four; thirty-two of them had **none** of it, so Tab
    /// moved focus with nothing visible (U3-04).
    ///
    /// `surface` is the fill the ring is drawn against, used to derive a contrasting ink.
    pub fn draw_focus_ring_if_needed(
        &self,
        context: &mut crate::render::RenderContext,
        rect: crate::core::Rect,
        radius: u32,
        surface: crate::core::Color,
    ) {
        if !self.draws_focus_ring() {
            return;
        }
        let ring = crate::widget::metrics::FocusRing::for_control(rect, radius);
        if !ring.is_drawable() {
            return;
        }
        context.draw_rounded_rect_stroke(
            ring.rect,
            ring.radius,
            crate::widget::metrics::focus_ring_color(surface.contrast_color()),
            crate::widget::metrics::FOCUS_RING_WIDTH,
        );
    }

    /// A surface colour that honours the enabled flag by **receding toward the page**.
    ///
    /// # Why this is not `disabled_ink_on`
    ///
    /// The two are opposites, and using the ink rule on a fill is what this exists to prevent.
    /// Ink recedes by stepping toward its surface's contrast colour — it gets *closer* to the
    /// surface's own tone so it stops shouting. A fill cannot do that: stepping a fill toward its
    /// own contrast colour makes it *stand out more* against the page behind it, which is the
    /// opposite of disabled. Several controls did exactly that by blending toward a fixed white,
    /// which made a dark field jump from `1.95:1` to `8.16:1` against the window when disabled.
    ///
    /// A fill recedes by moving toward the **window** it sits on, so a disabled panel sinks into
    /// the page. That is the same direction `collapsible_pane` derives its header with.
    pub fn disabled_surface_near(
        &self,
        enabled_surface: crate::core::Color,
        window_fill: crate::core::Color,
    ) -> crate::core::Color {
        if self.enabled {
            enabled_surface
        } else {
            enabled_surface.blend(&window_fill, Self::disabled_ink_weight())
        }
    }

    /// The weight [`Self::disabled_ink_on`] steps toward the surface's contrast colour.
    ///
    /// Exposed so a control that must derive a disabled ink for a colour it cannot pass through
    /// `self.base` (a track, a glyph, a chart series) uses the same value rather than restating
    /// it. It is `dimensions::DISABLED_VEIL_ALPHA` over 255, so the ink and the veil are one
    /// figure.
    pub fn disabled_ink_weight() -> f32 {
        crate::widget::metrics::dimensions::DISABLED_VEIL_ALPHA as f32 / 255.0
    }

    /// The overlay layers this control's own base state implies.
    ///
    /// The single entry a draw path should read: it folds `hovered`, `pressed`, the focus
    /// reason and `enabled` into one [`StateOverlay`](crate::style::StateOverlay), including the
    /// disabled layer the three-argument `from_base` cannot express (W5-03 extension). The two
    /// shared painters below consume it, so a control that calls them is wired without naming
    /// any individual flag.
    pub fn state_visual(&self) -> crate::style::StateOverlay {
        crate::style::StateOverlay::from_base_state(
            self.hovered,
            self.pressed,
            self.draws_focus_ring(),
            !self.enabled,
        )
    }

    /// Lays the shared disabled veil over `rect` when this control is disabled.
    ///
    /// # Why one call instead of a per-control tint
    ///
    /// A disabled control whose input gate closes but whose picture does not change is
    /// indistinguishable from an enabled one: the click is refused with no visible reason. The
    /// mechanisms were all in place (`disabled_ink_on`, `disabled_surface_near`, the theme's
    /// `<kind>:disabled` presets), but a draw path has to name its surface and its ink, so a
    /// control that simply forgot stayed silent (W5-03). This paints the veil the label, frame and
    /// color well already use, derived from the same `DISABLED_VEIL_ALPHA`, so every control that
    /// calls it recedes by one amount.
    ///
    /// Call it **after** the control has painted its content so the veil covers it. A control that
    /// already derives its disabled colours (`disabled_ink_on`/`disabled_surface_near`) must not
    /// call this as well: the two would compound.
    pub fn paint_disabled_veil(
        &self,
        context: &mut crate::render::RenderContext,
        rect: crate::core::Rect,
    ) {
        if !self.state_visual().disabled {
            return;
        }
        let surface = self
            .style()
            .background_color
            .or_else(|| crate::style::palette_shared().map(|colors| colors.background));
        let veil = match surface {
            Some(surface) => {
                surface.with_alpha(crate::widget::metrics::dimensions::DISABLED_VEIL_ALPHA)
            }
            // No surface to fade toward: the historical grey is the honest fallback.
            None => crate::core::Color::rgba(128, 128, 128, 60),
        };
        context.fill_rect(rect, veil);
    }

    /// Lays the shared hover state layer over `rect` when the pointer is over this control.
    ///
    /// # Why a layer instead of a per-control tint
    ///
    /// Most controls blend their own fill toward its contrast colour by
    /// [`HOVER_FILL_BLEND`](crate::style::HOVER_FILL_BLEND). A control whose draw has no single
    /// fill to blend — a chart's plot, a list's rows, a toolbar band — has nothing to blend, so it
    /// stayed completely still under the pointer even though its input gate opened (W5-04). This
    /// paints the same gesture as a layer over the control after its content, derived from the
    /// same weight, so every control answers a hover by the same amount.
    ///
    /// A control that already blends its fill must not call this as well: the two would
    /// compound.
    pub fn paint_hover_wash(
        &self,
        context: &mut crate::render::RenderContext,
        rect: crate::core::Rect,
    ) {
        let overlay = self.state_visual();
        if !overlay.hovered {
            return;
        }
        let surface = self
            .style()
            .background_color
            .or_else(|| crate::style::palette_shared().map(|colors| colors.background));
        let ink = surface.unwrap_or(crate::core::Color::WHITE).contrast_color();
        context
            .fill_rect(rect, ink.with_alpha(crate::widget::metrics::dimensions::HOVER_VEIL_ALPHA));
    }
    /// Replaces the tooltip text with an already-localised string.
    pub fn set_tooltip(&mut self, tooltip: crate::compat::MiniString) {
        if self.tooltip == tooltip {
            return;
        }
        self.tooltip = tooltip;
        #[cfg(not(alloc_frugal))]
        if let Some(id) = crate::widget::runtime::registry_id_of(self.id()) {
            crate::widget::a11y_submit::submit_name_changed(id);
        }
    }
    /// The current tooltip text; an empty string when none was set.
    pub fn tooltip(&self) -> &str {
        &self.tooltip
    }
    /// The device-pixel-ratio scale factor, never below `0.1`. Defaults to `1.0`.
    pub fn dpi_scale(&self) -> f32 {
        self.dpi_scale
    }
    /// Sets the DPI scale factor, clamping to the valid range.
    ///
    /// The stored value is always finite and at least `0.1`: a non-finite argument
    /// (`NaN` or infinity) is **refused**, and values below `0.1` are raised to `0.1`, so
    /// a degenerate scale cannot reach layout or glyph arithmetic. `NaN` is the dangerous
    /// one — every comparison against it is false, so `NaN.max(0.1)` used to store `NaN`
    /// and poison every size derived from it.
    ///
    /// # Rejection, not silent coercion
    ///
    /// A non-finite argument is a caller bug: it cannot be repaired by picking a scale,
    /// so the current value is kept rather than replaced by a guess. Use
    /// [`Self::try_set_dpi_scale`] to observe the refusal; this infallible form is what
    /// the property setters use, where a `Result` would have nowhere to go.
    ///
    /// A call that leaves the value unchanged performs no work.
    pub fn set_dpi_scale(&mut self, scale: f32) {
        let _ = self.try_set_dpi_scale(scale);
    }

    /// Sets the DPI scale factor, reporting a non-finite argument.
    ///
    /// The fallible form of [`Self::set_dpi_scale`]. A host that reads the scale from a
    /// device or a settings file can report a bad value instead of silently keeping the
    /// previous one; a value below `0.1` is still clamped rather than refused, because it
    /// is a legal scale that is simply too small to lay out against.
    pub fn try_set_dpi_scale(&mut self, scale: f32) -> Result<(), DpiScaleError> {
        if !scale.is_finite() {
            return Err(DpiScaleError::NonFinite);
        }
        let scale = scale.max(0.1);
        if scale == self.dpi_scale {
            return Ok(());
        }
        self.dpi_scale = scale;
        self.request_layout();
        self.request_redraw();
        Ok(())
    }
    /// Sets the tooltip by looking up a translation `key`.
    ///
    /// The key is resolved through the i18n catalogue whenever that capability is
    /// compiled in; without it `crate::translate_key` returns the key verbatim, which
    /// is convenient for debugging but must not be relied on to deliver real
    /// translations.
    ///
    /// # Why this does not name `crate::i18n` directly
    ///
    /// `i18n` is a **capability** feature, and the module only exists when it is on, so
    /// naming it here forces a `cfg`. An earlier revision used
    /// `#[cfg(feature = "desktop")]`, which is the *wrong* question: `tablet` and
    /// `mobile` enable `i18n` without `desktop` (see `Cargo.toml`, and
    /// `src/platform/profile.rs`'s note that "`feature = \"i18n\"` is a capability
    /// feature, not a profile gate"). Those profiles therefore compiled the
    /// untranslated branch into a build that had a working, initialised catalogue, and a
    /// tooltip read `common.button.cancel` instead of `Cancel`.
    ///
    /// `crate::translate_key` is the capability-correct entry point that keeps the
    /// `cfg` in one place.
    pub fn set_translated_tooltip(&mut self, key: &str) {
        self.tooltip = crate::compat::mini_string_from(crate::translate_key(key));
    }
    /// Borrows the widget's visual style (colours, padding, touch target, etc.).
    pub fn style(&self) -> &WidgetStyle {
        &self.style
    }
    /// Mutably borrows the widget's visual style, for in-place adjustment.
    ///
    /// A change made through this reference does not by itself trigger a redraw.
    pub fn style_mut(&mut self) -> &mut WidgetStyle {
        &mut self.style
    }
    /// Check if a point is within this widget's geometry, optionally expanded
    /// to meet the minimum touch target size set in `WidgetStyle.touch_target`.
    ///
    /// When `touch_target` is set and the widget's visual geometry is smaller
    /// than that target, the effective hit-test area is expanded outward while
    /// keeping the visual center unchanged.
    pub fn contains_point_with_touch_expansion(&self, point: Point) -> bool {
        let rect = match self.style.touch_target {
            Some(min_size) => self.geometry.expand_to_touch_target(min_size),
            None => self.geometry,
        };
        rect.contains_point(point)
    }
    /// Replaces the entire style with `style`.
    ///
    /// Unlike [`Self::style_mut`] this overwrites every field, discarding any
    /// previous customisations. No redraw is requested.
    pub fn set_style(&mut self, style: WidgetStyle) {
        self.style = style;
    }
    /// The scope that owns this widget's signal connections; dropping it
    /// disconnects them.
    ///
    /// Used to tie connection lifetime to the widget, so a widget that outlives
    /// its handlers does not keep them alive.
    pub fn connection_scope(&self) -> &ConnectionScope {
        &self.connection_scope
    }
    /// The hover signal, emitted with the pointer position. Same signal as the
    /// public `hover` field, exposed by reference.
    pub fn hover_signal(&self) -> &Signal1<Point> {
        &self.hover
    }
    /// The pointer-down signal, emitted with the position and the raw button
    /// number. Same signal as the public `mouse_down` field.
    pub fn mouse_down_signal(&self) -> &Signal1<(Point, u32)> {
        &self.mouse_down
    }
    /// The pointer-up signal, emitted with the position and the raw button
    /// number. Same signal as the public `mouse_up` field.
    pub fn mouse_up_signal(&self) -> &Signal1<(Point, u32)> {
        &self.mouse_up
    }
    /// The key-press signal, emitted with the platform key code and the modifier
    /// bitmask. Same signal as the public `key_down` field.
    pub fn key_down_signal(&self) -> &Signal1<(u32, u32)> {
        &self.key_down
    }
    /// The key-release signal, emitted with the platform key code and the modifier
    /// bitmask. Same signal as the public `key_up` field.
    pub fn key_up_signal(&self) -> &Signal1<(u32, u32)> {
        &self.key_up
    }
    /// The published event names every control inherits from its base state (W-302).
    ///
    /// These are the base signals that are also published capability events: a control resolves
    /// them by name through [`Widget::event_signal_dyn`] without declaring a signal of its own.
    /// The list lives beside the signals so the trait's default arm and the signals it returns
    /// cannot name different sets.
    ///
    /// [`Widget::event_signal_dyn`]: crate::widget::Widget::event_signal_dyn
    pub const PUBLISHED_EVENTS: &'static [&'static str] = &["focus_gained", "focus_lost"];

    /// The focus-gained signal. Same signal as the public `focus_gained` field.
    pub fn focus_gained_signal(&self) -> &GenericSignal {
        &self.focus_gained
    }
    /// The focus-lost signal. Same signal as the public `focus_lost` field.
    pub fn focus_lost_signal(&self) -> &GenericSignal {
        &self.focus_lost
    }
    /// The redraw-requested signal, emitted by [`Self::request_redraw`].
    pub fn redraw_requested_signal(&self) -> &GenericSignal {
        &self.redraw_requested
    }
    /// The layout-requested signal, emitted by [`Self::request_layout`].
    pub fn layout_requested_signal(&self) -> &GenericSignal {
        &self.layout_requested
    }
    /// Whether a pointer button is currently held on this widget.
    ///
    /// Tracked only if something calls [`Self::set_mouse_pressed`]; the default
    /// routing in [`Self::handle_event`] does not maintain it.
    pub fn is_mouse_pressed(&self) -> bool {
        self.mouse_pressed
    }
    /// Records whether a pointer button is held on this widget.
    ///
    /// Pure bookkeeping; it does not emit `mouse_down`/`mouse_up` nor request a
    /// redraw.
    pub fn set_mouse_pressed(&mut self, pressed: bool) {
        self.mouse_pressed = pressed;
    }

    // -- Interaction state -------------------------------------------------------
    //
    // The four facts below are maintained by `handle_event` for *every* widget, so a
    // control that overrides nothing still knows whether it is hovered, pressed or
    // focused. `Widget::widget_state` turns them into the single state a theme is
    // looked up by; draw paths that want the raw facts read them directly.

    /// Whether the pointer is currently over this widget.
    ///
    /// Set by the `MouseEnter` arm and cleared by `MouseLeave`, both synthesised by
    /// `widget::runtime::dispatch_hover_transition`. A host that has no hover concept
    /// can still state the fact through [`Self::set_hovered`].
    pub fn is_hovered(&self) -> bool {
        self.hovered
    }
    /// Sets the hovered flag without requesting a redraw.
    ///
    /// Prefer this over synthesising a `MouseEnter`/`MouseLeave` event when the caller
    /// is asserting a state rather than reporting input (a designer preview, a touch
    /// backend with no hover). `handle_event` uses the same field, so both spellings
    /// of the fact stay in one place.
    pub fn set_hovered(&mut self, hovered: bool) {
        self.hovered = hovered;
    }
    /// Whether a live gesture says this widget should paint pressed.
    ///
    /// Continuous, not an edge: dragging off the control clears it and dragging back
    /// restores it (the `MouseMove` arm re-resolves it against the pointer position).
    pub fn is_pressed(&self) -> bool {
        self.pressed
    }
    /// Records whether the widget should paint pressed. See `Self::pressed` for why
    /// this is separate from `Self::grabbed`.
    pub fn set_pressed(&mut self, pressed: bool) {
        self.pressed = pressed;
    }
    /// Whether this widget owns the pointer gesture.
    pub fn is_grabbed(&self) -> bool {
        self.grabbed
    }
    /// Takes or releases the pointer grab.
    ///
    /// The grab is the *ownership* half of a gesture and outlives `pressed`: a drag
    /// that wanders off the control keeps it so the release can still be routed here.
    pub fn set_grabbed(&mut self, grabbed: bool) {
        self.grabbed = grabbed;
    }
    /// Why this widget currently holds keyboard focus, or `None` when it does not.
    ///
    /// The *presence* of focus is [`Self::focus_reason`] being `Some`; there is no
    /// separate boolean, because the two could then disagree. Use
    /// [`Self::draws_focus_ring`] rather than matching on the reason at a draw site.
    pub fn focus_reason(&self) -> Option<FocusReason> {
        self.focus_reason
    }
    /// Whether a focus ring should be painted right now.
    ///
    /// One derivation for every control: a widget that is focused for a reason that
    /// does not warrant a ring (a pointer press) must not paint one.
    pub fn draws_focus_ring(&self) -> bool {
        self.focus_reason.is_some_and(FocusReason::draws_focus_ring)
    }
    /// Records the focus reason directly, without requesting a redraw.
    pub fn set_focus_reason(&mut self, reason: Option<FocusReason>) {
        self.focus_reason = reason;
    }
    /// This widget's paint order among its siblings; higher paints later and hit-tests first.
    pub fn z_index(&self) -> i32 {
        self.z_index
    }
    /// Sets the paint order among siblings.
    ///
    /// A change requests a repaint: z-order decides which sibling covers which, so the pixels
    /// under the moved control are wrong until the parent paints again. The parent's child list
    /// is not reordered — the painter sorts by this value — so a caller may raise and lower a
    /// child without touching the tree.
    pub fn set_z_index(&mut self, z_index: i32) {
        if self.z_index == z_index {
            return;
        }
        self.z_index = z_index;
        self.request_redraw();
    }
    /// Asks the host to repaint this widget, and records the damage.
    ///
    /// Takes `&self`, so it can be called from shared references. If nothing is
    /// connected to the signal the request is simply dropped — this does not queue
    /// a redraw by itself.
    ///
    /// # Why this also records damage
    ///
    /// This is the single point every appearance change converges on: the crate has
    /// ~1000 call sites, covering a control mutating its own state, an event handler
    /// reacting to input, and a programmatic property write. Recording the damage
    /// *here* rather than at each mutation site is what makes partial repaint correct
    /// by construction — there is no path that changes what a control looks like
    /// without coming through this function.
    ///
    /// The record is a no-op unless the widget has opted into damage tracking (see
    /// `RepaintMode` in `widget::runtime`), so a caller that never
    /// asked pays one thread-local lookup and nothing else. It is also a no-op for a
    /// widget that is not registered, which is the case for the transient controls
    /// tests build.
    ///
    /// Gated with the runtime: damage tracking lives in `widget::runtime`, which `mini`
    /// does not compile (it is `alloc_frugal` and paints whole frames by design). The
    /// call is skipped there rather than stubbed, because there is no tracker to record
    /// into and the signal below is what `mini` actually uses.
    pub fn request_redraw(&self) {
        // Record the request before anything else can observe it: an observer of the
        // signal below may re-enter the registry, and the whole point of the flag is to
        // answer "has this control ever asked?". The write is one non-atomic store, so
        // it is safe from a shared borrow.
        self.ever_requested_redraw.set(true);
        #[cfg(not(alloc_frugal))]
        crate::widget::runtime::mark_widget_damage(self.id(), self.geometry());
        // A control asking for a whole-control redraw is announcing a change to its own
        // appearance or structure (a hover, a popup opening, a visibility flip). The frame bus's
        // per-frame animation damage goes through `mark_dirty_rect` instead, so bumping the
        // structure generation here is what keeps animated frames served by the metrics cache
        // (RD3-02).
        #[cfg(not(alloc_frugal))]
        crate::widget::runtime::note_structure_changed();
        self.redraw_requested.emit();
    }

    /// Submits one **animation** frame as damage, without bumping the structure epoch.
    ///
    /// [`Self::request_redraw`] bumps the process-wide structure generation, which is what makes
    /// [`crate::widget::runtime::request_repaint_rect`]'s metrics cache (RD3-02) miss for every
    /// animated control on every frame. A `tick` frame changes pixels, not structure, so it must
    /// take this narrower route: the control's own box grown by
    /// [`DAMAGE_MARGIN`](crate::widget::metrics::DAMAGE_MARGIN), submitted through
    /// `request_repaint_rect` (which still falls back to a whole-control repaint in
    /// [`RepaintMode::Full`](crate::widget::runtime::RepaintMode::Full)).
    ///
    /// The redraw signal `request_redraw` emitted is kept, so a host-owned control observes the
    /// same event it did before. In `alloc_frugal` profiles, where damage tracking is not compiled
    /// in, this is exactly `request_redraw`.
    pub fn request_frame_repaint(&self) {
        #[cfg(not(alloc_frugal))]
        {
            if let Some(id) = crate::widget::runtime::registry_id_of(self.id()) {
                let narrow = crate::widget::runtime::repaint_mode(id)
                    != crate::widget::runtime::RepaintMode::Full;
                if narrow {
                    let damage = crate::widget::runtime::painted_box_with_damage_margin(id)
                        .unwrap_or_else(|| {
                            crate::widget::runtime::grow_by_damage_margin(self.geometry())
                        });
                    crate::widget::runtime::request_repaint_rect(id, damage);
                    self.redraw_requested.emit();
                    return;
                }
                // In `Full` mode a tick keeps the base signal: the animation sweep holds the
                // registry across `tick`, so the whole-control fallback would re-enter that
                // borrow. This mirrors the per-widget helpers already used by the display
                // controls. The signal is emitted without going through `request_redraw`, whose
                // `note_structure_changed` would make the metrics cache miss on every animated
                // frame even though a tick changes pixels, not structure (RD3-02).
                self.ever_requested_redraw.set(true);
                self.redraw_requested.emit();
                return;
            }
        }
        self.request_redraw();
    }

    /// Requests a repaint of `rect`, in the same coordinates [`Self::geometry`] uses.
    ///
    /// The damage tracker unions this rectangle with the control's other damage, so a control
    /// that changes one cell repaints that cell rather than the whole surface (ADV-001).
    /// [`Self::request_redraw`] remains the whole-widget entry, and the two share the flag and
    /// the signal so an observer cannot tell which form asked.
    pub fn request_redraw_in(&self, rect: Rect) {
        self.ever_requested_redraw.set(true);
        #[cfg(not(alloc_frugal))]
        crate::widget::runtime::mark_widget_damage(self.id(), rect);
        #[cfg(not(alloc_frugal))]
        crate::widget::runtime::note_structure_changed();
        #[cfg(alloc_frugal)]
        let _ = rect;
        self.redraw_requested.emit();
    }

    /// Declares that this control drives its **own** animation frames.
    ///
    /// # Why this is a separate flag rather than `request_redraw`
    ///
    /// [`crate::widget::Widget::manages_own_repaint`] answers "does this control decide when it
    /// is repainted?", and the answer is needed by
    /// [`crate::widget::draw_bridge::draw_of`] to keep a self-driving animation from being
    /// advanced on every paint — a feedback loop that never stops. Asking
    /// `Self::ever_requested_redraw` instead *looked* equivalent and was not: every widget whose
    /// constructor prepares its first frame calls [`Self::request_redraw`] while it is still being
    /// built, so "has ever asked" is `true` for essentially every control in the crate, including
    /// a plain `Button`. It is also already load-bearing for a different question —
    /// `runtime::should_track_damage` uses it to decide whether a control is worth damage
    /// tracking — so widening its meaning would silently disable regioned repaint for every
    /// control that ever asks.
    ///
    /// Two questions, two flags. This one is set at the point where the claim is true (the draw
    /// path of a control whose motion is always in progress) and is never cleared, because "this
    /// control animates by itself" is a property of the control, not of a moment.
    pub fn declare_self_driving_animation(&self) {
        self.self_driving_animation.set(true);
    }

    /// Whether [`Self::declare_self_driving_animation`] has been called on this widget.
    ///
    /// Read by [`crate::widget::Widget::manages_own_repaint`], which is what the frame bus asks.
    pub fn is_self_driving_animation(&self) -> bool {
        self.self_driving_animation.get()
    }
    /// Whether [`Self::request_redraw`] has ever been called on this widget.
    ///
    /// Read by `widget::runtime::should_track_damage` to tell a control that
    /// repaints itself from one that never will.
    pub fn has_ever_requested_redraw(&self) -> bool {
        self.ever_requested_redraw.get()
    }
    /// Asks the host to re-run layout for this widget by emitting the layout
    /// signal.
    ///
    /// Like [`Self::request_redraw`], it is only a request: with no listener the
    /// emit has no effect.
    pub fn request_layout(&self) {
        self.layout_requested.emit();
    }
}
/// Default event routing for every widget: forward each recognised input event to
/// the matching typed signal.
///
/// [`Event::MouseMove`] and [`Event::PointerMove`] emit `hover`;
/// `MousePress`/`MouseDown`/`PointerPress` emit `mouse_down`, and their release
/// counterparts emit `mouse_up`; `KeyPress`/`KeyDown` emit `key_down` and
/// `KeyRelease`/`KeyUp` emit `key_up`; `FocusGained`/`FocusLost` emit their
/// signals. Every other event is ignored.
///
/// This routing is unconditional: hit-testing, visibility and the enabled flag are
/// not consulted here, so an implementor that wants those checks must impose them
/// before or after delegating. Note that only bare events are handled —
/// `Event::Click` and `Event::Changed` do *not* emit `clicked` or `changed`, and
/// `mouse_pressed` is not maintained.
impl EventHandler for BaseWidget {
    /// Routes the *primitive* input events to this widget's base signals.
    ///
    /// # What this does and does not emit
    ///
    /// This is deliberately limited to signals whose meaning is fixed for every
    /// widget: pointer movement, press and release, key press and release, and focus
    /// changes. It emits [`BaseWidget::hover`], [`BaseWidget::mouse_down`],
    /// [`BaseWidget::mouse_up`], [`BaseWidget::key_down`], [`BaseWidget::key_up`],
    /// [`BaseWidget::focus_gained`] and [`BaseWidget::focus_lost`].
    ///
    /// It does **not** emit the *semantic* signals — [`BaseWidget::clicked`] or
    /// [`BaseWidget::changed`] — and that is intentional, not an omission. Whether a
    /// click happened depends on the widget: a `Button` needs a press *and* a release
    /// while still armed, a `CheckBox` toggles, a `Slider` changes its value on drag.
    /// Only the widget knows its own gesture, so each one emits these itself (17
    /// widgets emit `clicked`, 12 emit `changed`); see
    /// `base_widgets::button::Button::handle_event` for the pattern.
    ///
    /// Consequently, a widget that never emits `clicked` is not broken — it either
    /// has no click concept (`Label`, `Panel`) or drives a different signal
    /// (`Slider::value_changed`). Callers should read the concrete widget's own
    /// signals rather than expecting the base to supply one.
    fn handle_event(&mut self, event: &Event) {
        // Interaction state first: these four facts are what `Widget::widget_state`
        // reports, and every control inherits them without writing a line. Doing it
        // before the signal fan-out means a slot connected to `mouse_down` already sees
        // `is_pressed()` true, so a handler never has to re-derive the fact itself.
        self.record_interaction_state(event);
        // Default event routing: delegate to typed signals
        match event {
            Event::MouseMove { pos } => {
                self.hover.emit(*pos);
            }
            Event::MousePress { pos, button, .. } => {
                self.mouse_down.emit((*pos, *button));
            }
            Event::MouseRelease { pos, button, .. } => {
                self.mouse_up.emit((*pos, *button));
            }
            Event::MouseDown((pos, button)) => {
                self.mouse_down.emit((*pos, *button));
            }
            Event::MouseUp((pos, button)) => {
                self.mouse_up.emit((*pos, *button));
            }
            Event::PointerMove { pos, .. } => {
                self.hover.emit(*pos);
            }
            Event::PointerPress { pos, button, .. } => {
                self.mouse_down.emit((*pos, *button));
            }
            Event::PointerRelease { pos, button, .. } => {
                self.mouse_up.emit((*pos, *button));
            }
            Event::KeyPress { key, modifiers } => {
                self.key_down.emit((*key, *modifiers));
            }
            Event::KeyRelease { key, modifiers } => {
                self.key_up.emit((*key, *modifiers));
            }
            Event::KeyDown((key, modifiers)) => {
                self.key_down.emit((*key, *modifiers));
            }
            Event::KeyUp((key, modifiers)) => {
                self.key_up.emit((*key, *modifiers));
            }
            Event::FocusGained { .. } => {
                self.focus_gained.emit();
            }
            Event::FocusLost => {
                self.focus_lost.emit();
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}

impl BaseWidget {
    /// Maintains [`Self::hovered`], [`Self::pressed`], [`Self::grabbed`] and
    /// [`Self::focus_reason`] from the primitive input events.
    ///
    /// A stylus press (`PointerPress`) arms and clears this state exactly like a mouse press
    /// (`MousePress`) and its matching `PointerRelease` (D09-POINTER-01), so the state channel
    /// reports the same facts whichever device produced the gesture.
    ///
    /// # Why the base owns this
    ///
    /// These four are true of *every* control, and the events that report them are the
    /// ones the base already routes. A control that re-derived hover from `MouseMove`
    /// coordinates produced a second, possibly different, answer; one that never did
    /// reported `Normal` forever, which is why a `"button:hover"` theme entry was
    /// unreachable. Recording them once here is what makes the state channel real.
    ///
    /// # The move arm re-resolves `pressed` rather than clearing it
    ///
    /// `pressed` is continuous: a press that drags off the control stops painting
    /// pressed and a drag back restores it, but the *grab* survives both so the release
    /// can still be routed here. That is the whole reason the two are separate fields.
    ///
    /// # Why arming here does not silence a control's own signals
    ///
    /// The binary controls emit `pressed`/`released` on the *edge*, and this runs before
    /// their arm. They therefore keep a private signal latch (see `Button`'s
    /// `signaled_pressed`) rather than using this flag as their edge — the flag is the
    /// single source for what is *painted*, the latch for what has been *announced*.
    pub(crate) fn record_interaction_state(&mut self, event: &Event) {
        match event {
            Event::MouseEnter { .. } => {
                if !self.hovered {
                    self.hovered = true;
                    // Centralised so a control that paints its hover state does not also have to
                    // remember an event arm for the repaint. A control that paints nothing pays
                    // one frame on the transition, which is the cost of never having a hover
                    // state change without a frame (W5-04).
                    self.request_frame_repaint();
                }
            }
            Event::MouseLeave { .. } => {
                if self.hovered {
                    self.hovered = false;
                    self.request_frame_repaint();
                }
            }
            Event::MousePress { pos, button, .. } | Event::PointerPress { pos, button, .. } => {
                // Only a press the runtime actually routed here (or that hit-tests
                // inside) arms the gesture, and never on a disabled control: a disabled
                // control is inert, so its state channel must stay `Disabled` rather than
                // reporting pressed. A themed box that paints outside its rectangle would
                // otherwise look pressed for a click that landed elsewhere.
                //
                // `PointerPress` is treated exactly like `MousePress` here (D09-POINTER-01):
                // a stylus contact is a press like any other, and the base must arm the same
                // `grabbed`/`pressed` pair so a control's own gesture and the painted state
                // both work. Before this, only `mouse_down` was emitted, so a pen press armed
                // nothing and every later move/release was unrouteable.
                if self.enabled
                    && *button == crate::event::mouse_button::PRIMARY
                    && self.contains_point_with_touch_expansion(*pos)
                {
                    self.grabbed = true;
                    self.pressed = true;
                }
            }
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } if self.grabbed => {
                self.pressed = self.contains_point_with_touch_expansion(*pos);
            }
            Event::MouseRelease { .. } | Event::PointerRelease { .. } => {
                // The release half of the pair (`PointerRelease` included, D09-POINTER-01):
                // whichever device started the gesture, its release ends it. Guarding on
                // `grabbed` is unnecessary — clearing an unset flag is idempotent.
                self.grabbed = false;
                self.pressed = false;
            }
            Event::FocusGained { reason } => self.focus_reason = Some(*reason),
            Event::FocusLost => self.focus_reason = None,
            _ => { /* Other events carry no base-owned state */ }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::Vec;

    fn make_base() -> BaseWidget {
        BaseWidget::new(WidgetKind::Button, Rect::new(10, 20, 100, 30), "Button")
    }

    /// `state_visual` folds the base facts into the overlay, including the disabled layer.
    ///
    /// The three-argument `StateOverlay::from_base` cannot express "disabled" without a second
    /// constructor; this is the single entry the shared painters read, so a control that calls
    /// `paint_disabled_veil`/`paint_hover_wash` is wired without naming a flag (issue §8).
    #[test]
    fn state_visual_folds_hover_and_disabled() {
        let mut bw = make_base();
        bw.record_interaction_state(&crate::event::Event::MouseEnter {
            pos: crate::core::Point::new(5, 5),
        });
        let hovered = bw.state_visual();
        assert!(hovered.hovered);
        assert!(!hovered.disabled);
        assert_eq!(hovered.fill_blend(), crate::style::HOVER_FILL_BLEND);

        bw.set_enabled(false);
        let disabled = bw.state_visual();
        assert!(disabled.disabled);
        assert_eq!(disabled.fill_blend(), 0.0, "a disabled control has no hover fill");
        assert_eq!(disabled.disabled_blend(), crate::style::DISABLED_FILL_BLEND);
    }

    #[test]
    fn test_new_creates_widget_with_defaults() {
        let bw = make_base();
        assert_eq!(bw.kind(), WidgetKind::Button);
        assert_eq!(bw.geometry(), Rect::new(10, 20, 100, 30));
        assert!(bw.is_visible());
        assert!(bw.is_enabled());
        assert!(!bw.is_mouse_pressed());
        assert!(bw.tooltip().is_empty());
        assert!((bw.dpi_scale() - 1.0).abs() < 0.01);
    }

    /// The base routes primitive input to its signals.
    ///
    /// Pins the half of the contract that *is* the base's responsibility, so the
    /// documented split between primitive and semantic signals has a test behind it.
    #[test]
    fn base_routes_primitive_input_events_to_its_signals() {
        use std::sync::{Arc, Mutex};

        let mut bw = make_base();
        let hovers = Arc::new(Mutex::new(Vec::new()));
        let hovers_slot = Arc::clone(&hovers);
        bw.hover.connect(move |p| hovers_slot.lock().expect("lock").push(*p));

        let downs = Arc::new(Mutex::new(0usize));
        let downs_slot = Arc::clone(&downs);
        bw.mouse_down.connect(move |_| *downs_slot.lock().expect("lock") += 1);

        bw.handle_event(&Event::MouseMove { pos: Point::new(3, 4) });
        bw.handle_event(&Event::MousePress { pos: Point::new(3, 4), button: 1, modifiers: 0 });

        assert_eq!(*hovers.lock().expect("lock"), vec![Point::new(3, 4)], "hover is routed");
        assert_eq!(*downs.lock().expect("lock"), 1, "mouse_down is routed");
    }

    /// D09-POINTER-01: a stylus press arms `grabbed`/`pressed` exactly like a mouse press,
    /// so a control's gesture and its painted state both work from pen input.
    ///
    /// Before the fix only `mouse_down` was emitted for a `PointerPress`: the latch stayed
    /// unset, so the button's release arm (guarded on the grab) could never fire.
    #[test]
    fn base_pointer_press_arms_and_release_clears_the_interaction_state() {
        let mut bw = make_base();

        bw.handle_event(&Event::pointer_press(Point::new(20, 30), 1, 0.6, 0.0, 0.0));
        assert!(bw.is_grabbed(), "a PointerPress inside must take the grab");
        assert!(bw.is_pressed(), "a PointerPress inside must arm pressed");

        // A move while grabbed re-resolves `pressed` from whether the point is still inside.
        bw.handle_event(&Event::pointer_move(Point::new(400, 400), 0.6, 0.0, 0.0));
        assert!(!bw.is_pressed(), "dragging off clears the painted pressed state");
        assert!(bw.is_grabbed(), "the grab survives the drag");

        bw.handle_event(&Event::pointer_release(Point::new(400, 400), 1, 0.0));
        assert!(!bw.is_grabbed(), "a PointerRelease must drop the grab");
        assert!(!bw.is_pressed(), "a PointerRelease must clear pressed");
    }

    /// D09-POINTER-01: a `PointerPress` of a non-primary button (a barrel switch) is not a
    /// tip contact, so it must not arm the gesture — the same rule the mouse arm applies.
    #[test]
    fn base_pointer_press_with_a_non_primary_button_does_not_arm() {
        let mut bw = make_base();
        bw.handle_event(&Event::pointer_press(Point::new(20, 30), 2, 0.6, 0.0, 0.0));
        assert!(!bw.is_grabbed(), "a secondary button must not take the grab");
        assert!(!bw.is_pressed(), "a secondary button must not arm pressed");
    }

    /// The base must **not** invent a `clicked` signal.
    ///
    /// Whether a pointer release is a click depends on the widget's own gesture, so
    /// each widget emits it itself (17 do, 12 emit `changed`). If the base ever
    /// started emitting `clicked` unconditionally, every widget would double-emit —
    /// once from here and once from its own handler — so this asserts the absence.
    #[test]
    fn base_does_not_emit_semantic_signals() {
        use std::sync::{Arc, Mutex};

        let mut bw = make_base();
        let clicks = Arc::new(Mutex::new(0usize));
        let clicks_slot = Arc::clone(&clicks);
        bw.clicked.connect(move || *clicks_slot.lock().expect("lock") += 1);

        let changes = Arc::new(Mutex::new(0usize));
        let changes_slot = Arc::clone(&changes);
        bw.changed.connect(move || *changes_slot.lock().expect("lock") += 1);

        // A complete press/release pair, which is what a Button would turn into a
        // click in its own handler.
        bw.handle_event(&Event::MousePress { pos: Point::new(1, 1), button: 1, modifiers: 0 });
        bw.handle_event(&Event::MouseRelease { pos: Point::new(1, 1), button: 1, modifiers: 0 });

        assert_eq!(
            *clicks.lock().expect("lock"),
            0,
            "the base must leave `clicked` to the widget: emitting here would \
             double-emit for every control that also emits it"
        );
        assert_eq!(*changes.lock().expect("lock"), 0, "`changed` is likewise the widget's to emit");
    }

    #[test]
    fn test_id_unique_per_instance() {
        let a = make_base();
        let b = make_base();
        assert_ne!(a.id(), b.id());
    }

    #[test]
    fn test_set_geometry_updates() {
        let mut bw = make_base();
        bw.set_geometry(Rect::new(0, 0, 200, 50));
        assert_eq!(bw.geometry(), Rect::new(0, 0, 200, 50));
    }

    #[test]
    fn test_min_max_size() {
        let mut bw = make_base();
        assert!(bw.min_size().is_none());
        assert!(bw.max_size().is_none());

        bw.set_min_size(Some(Size::new(50, 20)));
        bw.set_max_size(Some(Size::new(500, 300)));
        assert_eq!(bw.min_size(), Some(Size::new(50, 20)));
        assert_eq!(bw.max_size(), Some(Size::new(500, 300)));
    }

    #[test]
    fn set_geometry_enforces_the_declared_bounds() {
        let mut bw = make_base();
        bw.set_min_size(Some(Size::new(50, 20)));
        bw.set_geometry(Rect::new(10, 10, 10, 5));
        assert_eq!(
            bw.geometry(),
            Rect::new(10, 10, 50, 20),
            "the minimum must win over a smaller direct write"
        );

        bw.set_max_size(Some(Size::new(100, 40)));
        bw.set_geometry(Rect::new(10, 10, 500, 500));
        assert_eq!(
            bw.geometry(),
            Rect::new(10, 10, 100, 40),
            "the maximum must win over a larger direct write"
        );
    }

    /// A geometry write repaints only when the clamped rectangle really moved.
    ///
    /// The signal is the observable half of the contract: layout reasserts a rectangle
    /// every pass, so a setter that emitted unconditionally would enqueue a redraw for a
    /// value that did not change — the loop the early return exists to break.
    #[test]
    fn set_geometry_requests_repaint_only_when_the_rectangle_changes() {
        let mut bw = make_base();
        let redraws = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let layouts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let r = redraws.clone();
        let l = layouts.clone();
        bw.redraw_requested.connect(move || {
            r.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        bw.layout_requested.connect(move || {
            l.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });

        bw.set_geometry(bw.geometry());
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 0, "same rect is a no-op");
        assert_eq!(layouts.load(std::sync::atomic::Ordering::SeqCst), 0);

        bw.set_geometry(Rect::new(10, 20, 120, 30));
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(layouts.load(std::sync::atomic::Ordering::SeqCst), 1);

        // A write that clamps back to the stored value reports nothing.
        bw.set_max_size(Some(Size::new(120, 30)));
        bw.set_geometry(Rect::new(10, 20, 500, 500));
        assert_eq!(bw.geometry(), Rect::new(10, 20, 120, 30));
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 1, "no second repaint");
    }

    /// A `Full`-mode animation frame keeps the redraw signal without bumping the structure
    /// epoch.
    ///
    /// # The defect this pins
    ///
    /// The `Full` arm of `request_frame_repaint` fell through to `request_redraw`, which calls
    /// `note_structure_changed`. `Full` is the default mode, so hovering a button bumped the
    /// process-wide structure epoch every frame and the metrics cache — keyed on that epoch —
    /// missed and recomputed the whole tree each time. A tick changes pixels, not structure.
    ///
    /// # Why this is `not(alloc_frugal)`
    ///
    /// The claim is about the widget **registry's** epoch, and `crate::widget::runtime` is compiled
    /// out under `alloc_frugal` (`mini`). Without this gate `cargo test --features mini` did not
    /// skip the test: the binary failed to compile on `crate::widget::runtime` and on the `Box` the
    /// registration needs.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn a_full_mode_frame_repaint_does_not_bump_the_structure_epoch() {
        use crate::widget::runtime::{register, structure_epoch, unregister, with_widget_mut};

        let id = register(Box::new(crate::widget::base_widgets::button::Button::new(
            crate::compat::String::from("Tick"),
            Rect::new(0, 0, 40, 20),
        )))
        .expect("a test thread has a registry");
        let before = structure_epoch();
        let redraws = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = redraws.clone();
        with_widget_mut(id, |widget| {
            let base = widget.base();
            base.redraw_requested_signal().connect(move || {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            });
            base.request_frame_repaint();
        });

        assert_eq!(
            structure_epoch(),
            before,
            "an animation frame must not invalidate the structure-keyed metrics cache"
        );
        assert_eq!(
            redraws.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the host still observes the redraw request"
        );
        unregister(id);
    }

    /// A changed size bound asks layout to run again, and an unchanged one does not.
    #[test]
    fn size_bound_setters_request_layout_only_on_change() {
        let mut bw = make_base();
        let layouts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let l = layouts.clone();
        bw.layout_requested.connect(move || {
            l.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });

        bw.set_min_size(None);
        bw.set_max_size(None);
        assert_eq!(layouts.load(std::sync::atomic::Ordering::SeqCst), 0, "None -> None is a no-op");

        bw.set_min_size(Some(Size::new(40, 20)));
        assert_eq!(layouts.load(std::sync::atomic::Ordering::SeqCst), 1);
        bw.set_min_size(Some(Size::new(40, 20)));
        assert_eq!(layouts.load(std::sync::atomic::Ordering::SeqCst), 1, "same bound is a no-op");
        bw.set_max_size(Some(Size::new(400, 200)));
        assert_eq!(layouts.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    /// Hiding and showing repaint, and neither rewrites a child's own flag.
    ///
    /// The subtree effect is a render-time skip (see `BaseWidget::hide`), so the flag is
    /// the only thing this type owns. A child's flag surviving the parent's toggle is what
    /// lets it keep its own hidden state across the container being shown again.
    #[test]
    fn visibility_toggles_repaint_and_leave_child_flags_alone() {
        let mut parent = make_base();
        let mut child = make_base();
        parent.add_child(child.id());
        child.hide();

        let redraws = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let r = redraws.clone();
        parent.redraw_requested.connect(move || {
            r.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });

        parent.show();
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 0, "already visible");
        parent.hide();
        assert!(!parent.is_visible());
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 1, "hiding repaints");
        parent.hide();
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 1, "already hidden");
        parent.show();
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 2, "showing repaints");

        assert!(!child.is_visible(), "a child keeps the visibility it chose for itself");
    }

    /// A non-finite DPI scale is refused instead of stored.
    ///
    /// `NaN.max(0.1)` is `NaN` (every NaN comparison is false), so the old setter stored
    /// it and every size derived from the scale became NaN.
    #[test]
    fn dpi_scale_refuses_non_finite_values() {
        let mut bw = make_base();
        assert_eq!(bw.try_set_dpi_scale(2.0), Ok(()));
        assert_eq!(bw.dpi_scale(), 2.0);
        assert_eq!(bw.try_set_dpi_scale(f32::NAN), Err(DpiScaleError::NonFinite));
        assert_eq!(bw.dpi_scale(), 2.0, "NaN leaves the last good scale in place");
        assert_eq!(bw.try_set_dpi_scale(f32::INFINITY), Err(DpiScaleError::NonFinite));
        assert_eq!(bw.dpi_scale(), 2.0, "infinity is refused too");
        // The infallible form keeps the refusal invisible but the value safe.
        bw.set_dpi_scale(f32::NAN);
        assert_eq!(bw.dpi_scale(), 2.0);
        bw.set_dpi_scale(0.0);
        assert_eq!(bw.dpi_scale(), 0.1, "a positive-but-degenerate value still clamps up");
    }

    #[test]
    fn test_parent_and_children() {
        let mut bw = make_base();
        assert!(bw.parent().is_none());
        assert!(bw.children().is_empty());

        bw.set_parent(Some(100));
        assert_eq!(bw.parent(), Some(100));

        bw.add_child(200);
        bw.add_child(300);
        assert_eq!(bw.children(), &[200, 300]);

        bw.remove_child(200);
        assert_eq!(bw.children(), &[300]);
    }

    #[test]
    fn test_show_hide_visibility() {
        let mut bw = make_base();

        bw.hide();
        assert!(!bw.is_visible());

        bw.show();
        assert!(bw.is_visible());
    }

    #[test]
    fn test_set_enabled() {
        let mut bw = make_base();
        assert!(bw.is_enabled());

        bw.set_enabled(false);
        assert!(!bw.is_enabled());

        bw.set_enabled(true);
        assert!(bw.is_enabled());
    }

    #[test]
    fn test_tooltip() {
        let mut bw = make_base();
        assert!(bw.tooltip().is_empty());

        bw.set_tooltip(crate::compat::into_mini("Help text"));
        assert_eq!(bw.tooltip(), "Help text");
    }

    /// Adding past the mini profile's capacity is reported, not silently dropped.
    ///
    /// `add_child` discarded the failing `push` result, so under `alloc_frugal` a container that
    /// had reached its 64-child cap lost every further child with no trace: `add_child` returns
    /// `()`, nothing logged, and the result was indistinguishable from a container that was never
    /// given them. The refusal is now counted and `try_add_child` returns it.
    #[test]
    fn add_child_reports_capacity_overflow() {
        let mut parent = make_base();
        assert_eq!(parent.child_overflow_count(), 0);

        let cap = parent.child_capacity();
        // Add well past any capacity the profile might have.
        let requested = cap.unwrap_or(0) + 10;
        for id in 1..=requested as u64 {
            parent.add_child(id);
        }

        match cap {
            Some(capacity) => {
                assert_eq!(parent.children().len(), capacity, "the list stops at capacity");
                assert_eq!(
                    parent.child_overflow_count(),
                    requested - capacity,
                    "every refused add must be counted"
                );
                // `try_add_child` reports the refusal directly.
                assert!(!parent.try_add_child(9999), "a full list must refuse");
                // Freeing a slot makes it usable again.
                parent.remove_child(1);
                assert!(parent.try_add_child(9999), "a freed slot must be usable");
            }
            None => {
                assert_eq!(parent.children().len(), requested, "desktop has no cap");
                assert_eq!(parent.child_overflow_count(), 0);
                assert!(parent.try_add_child(9999));
            }
        }
    }

    /// **The BLUE22 §B.6 rule-5 defect this closes.** A paired link must be paired.
    ///
    /// `add_child` appends to the parent's list and, by its own documentation, leaves the child's
    /// parent link alone; `set_parent` symmetrically does not walk back. A host that wrote one side
    /// only left a child believing it had no parent — so no tree walk descending from the root
    /// (drawing, hit-testing, focus, accessibility) could ever reach it. The control was on screen
    /// and unreachable.
    ///
    /// Eight hosts were in exactly that state (`window`, `popup_window`, `tab_widget`, `tool_box`,
    /// `mdi_area`, `collapsible_pane`, `stacked_widget`, `refresh_control`, plus `frame` and
    /// `dock_widget`), which is why the pairing is now one call rather than a rule to remember.
    ///
    /// This drives the real registry, so it also proves the runtime lookup the primitive makes is
    /// the one that finds the child.
    ///
    /// # Profile gate
    ///
    /// Gated with the runtime, exactly as the primitive it tests is: `add_child_linked` writes the
    /// child's parent link through `widget::runtime::with_widget_mut`, and the alloc-frugal profiles
    /// compile that module out. There the entry is a list operation only (see `add_child_linked`'s
    /// own note), so the second half of this assertion has nothing to observe — the test belongs on
    /// the profiles where the behaviour it describes exists, not to a silent skip that would let the
    /// pairing regress unnoticed everywhere.
    #[test]
    #[cfg(not(alloc_frugal))]
    fn adding_a_child_linked_writes_both_directions() {
        let parent_id = crate::widget::runtime::register(crate::compat::Box::new(
            crate::widget::Panel::new(crate::core::Rect::new(0, 0, 10, 10)),
        ))
        .expect("a widget runtime exists in this profile");
        let child_id = crate::widget::runtime::register(crate::compat::Box::new(
            crate::widget::Panel::new(crate::core::Rect::new(0, 0, 4, 4)),
        ))
        .expect("a widget runtime exists in this profile");

        let mut parent = make_base();
        // `add_child_linked` reaches the child through the runtime, so it must be told the real id.
        // The base under test is a standalone one, which is exactly the shape a host has before it
        // is mounted; the primitive must therefore work from any base, not only a mounted one.
        assert!(parent.add_child_linked(child_id), "the child list accepted the id");
        assert!(parent.children().contains(&child_id), "the parent lists the child");
        let reported = crate::widget::runtime::with_widget(child_id, |child| child.parent())
            .expect("the child is mounted");
        assert_eq!(
            reported,
            Some(parent.id()),
            "the child must name the parent, or a walk from the root cannot reach it"
        );

        // Removal must clear both sides too: an orphan that still names a parent is the same
        // defect from the other direction.
        assert!(parent.remove_child_linked(child_id));
        assert!(!parent.children().contains(&child_id));
        let after = crate::widget::runtime::with_widget(child_id, |child| child.parent())
            .expect("the child is mounted");
        assert_eq!(after, None, "a removed child must not still claim a parent");

        let _ = crate::widget::runtime::unregister(parent_id);
        let _ = crate::widget::runtime::unregister(child_id);
    }

    /// Adoption removes the child from its previous parent's list.
    ///
    /// # The defect this pins
    ///
    /// A control created under a window is in the window's child list. Adopting it into a
    /// dialog's content box (or a tab page, a scroll area's viewport, a splitter's pane) used
    /// to add the new link while leaving the old one: the tree painter then drew the child
    /// twice, and the copy under the window was **unclipped** — it escaped the viewport the
    /// new container was supposed to impose. One parent is the rule the painter relies on.
    #[test]
    #[cfg(not(alloc_frugal))]
    fn adopting_a_child_removes_it_from_its_previous_parent() {
        let panel = || {
            crate::compat::Box::new(crate::widget::Panel::new(crate::core::Rect::new(0, 0, 40, 30)))
        };
        let window = crate::widget::runtime::register(panel()).expect("mount the old parent");
        let first = crate::widget::runtime::register(panel()).expect("mount the child");
        let second = crate::widget::runtime::register(panel()).expect("mount the new parent");

        // A host links a new control under its window through this primitive.
        crate::widget::runtime::with_widget_mut(window, |host| {
            host.base_mut().add_child_linked(first);
        })
        .expect("the window is mounted");
        assert_eq!(crate::widget::runtime::children_of(window), vec![first]);

        crate::widget::runtime::with_widget_mut(second, |host| {
            host.base_mut().add_child_linked(first);
        })
        .expect("the new parent is mounted");

        assert!(
            crate::widget::runtime::children_of(window).is_empty(),
            "the old parent must stop listing an adopted child"
        );
        assert_eq!(crate::widget::runtime::children_of(second), vec![first]);
        assert_eq!(
            crate::widget::runtime::with_widget(first, |child| child.parent()).flatten(),
            Some(second),
            "the parent link names the registry id the tree walks use"
        );

        crate::widget::runtime::unregister(first);
        crate::widget::runtime::unregister(second);
        crate::widget::runtime::unregister(window);
    }

    /// A self-parent and the `0` sentinel are refused, so a link cannot make a cycle root.
    #[test]
    fn a_child_linked_cannot_be_zero_or_the_widget_itself() {
        let mut parent = make_base();
        assert!(!parent.add_child_linked(0), "0 addresses no widget");
        assert!(parent.children().is_empty());
        assert!(!parent.add_child_linked(parent.id()), "a widget cannot parent itself");
        assert!(parent.children().is_empty());
    }

    /// A tooltip longer than the buffer keeps a prefix rather than vanishing.
    ///
    /// `into_mini` used to return an empty string for anything over the capacity, so an
    /// over-long tooltip became indistinguishable from no tooltip at all. On desktop
    /// `MiniString` is unbounded, so the truncation half only applies to `alloc_frugal`.
    #[test]
    fn an_over_long_tooltip_keeps_a_prefix() {
        let mut bw = make_base();
        let long = "y".repeat(crate::compat::MINI_STRING_CAPACITY * 3);
        bw.set_tooltip(crate::compat::into_mini(&long));

        #[cfg(alloc_frugal)]
        assert_eq!(
            bw.tooltip().len(),
            crate::compat::MINI_STRING_CAPACITY,
            "an over-long tooltip must keep a full-capacity prefix"
        );
        #[cfg(not(alloc_frugal))]
        assert_eq!(bw.tooltip().len(), long.len(), "desktop keeps the whole string");

        assert!(!bw.tooltip().is_empty(), "an over-long tooltip must never become empty");
    }

    /// `set_translated_tooltip` must store the **translation**, not the key.
    ///
    /// Gated on `i18n` because it asserts catalogue contents; the no-`i18n` behaviour
    /// (key verbatim, plus a warning) is pinned by the test below, which runs in every
    /// profile.
    ///
    /// The `desktop`-gated revision compiled a key-verbatim fallback into every
    /// non-`desktop` build, including `tablet`/`mobile`, which enable the `i18n`
    /// capability and therefore have a working catalogue and an initialised one. The
    /// symptom was a tooltip reading `common.button.cancel` on a tablet build.
    #[cfg(feature = "i18n")]
    #[test]
    fn test_translated_tooltip_stores_the_translation_not_the_key() {
        let _lock = crate::i18n::global_i18n_test_lock();
        crate::i18n::init();
        let mut bw = make_base();
        bw.set_translated_tooltip("common.button.cancel");
        assert_eq!(bw.tooltip(), "Cancel");
        assert_ne!(
            bw.tooltip(),
            "common.button.cancel",
            "the catalogue key must not be what the user ends up reading"
        );
    }

    /// An unknown key still yields something displayable rather than an empty tooltip.
    #[test]
    fn test_translated_tooltip_falls_back_to_the_key_for_unknown_keys() {
        let mut bw = make_base();
        bw.set_translated_tooltip("no.such.key.exists");
        assert_eq!(bw.tooltip(), "no.such.key.exists");
    }

    #[test]
    fn test_dpi_scale_clamps_to_minimum() {
        let mut bw = make_base();

        bw.set_dpi_scale(2.0);
        assert!((bw.dpi_scale() - 2.0).abs() < 0.01);

        bw.set_dpi_scale(0.0); // should clamp to 0.1
        assert!((bw.dpi_scale() - 0.1).abs() < 0.01);
    }

    #[test]
    fn test_contains_point_without_touch_expansion() {
        let bw = make_base(); // Rect(10, 20, 100, 30)
        assert!(bw.contains_point_with_touch_expansion(Point::new(15, 25)));
        assert!(!bw.contains_point_with_touch_expansion(Point::new(0, 0)));
    }

    #[test]
    fn test_contains_point_with_touch_expansion() {
        let mut bw = make_base(); // Rect(10, 20, 100, 30)
        bw.style.touch_target = Some(Size::new(150, 50));

        // Inside expanded area but outside original rect
        assert!(bw.contains_point_with_touch_expansion(Point::new(5, 15)));
        assert!(bw.contains_point_with_touch_expansion(Point::new(115, 55)));

        // Far outside
        assert!(!bw.contains_point_with_touch_expansion(Point::new(-50, -50)));
    }

    #[test]
    fn test_mouse_pressed_state() {
        let mut bw = make_base();
        assert!(!bw.is_mouse_pressed());

        bw.set_mouse_pressed(true);
        assert!(bw.is_mouse_pressed());

        bw.set_mouse_pressed(false);
        assert!(!bw.is_mouse_pressed());
    }

    #[test]
    fn test_style_accessors() {
        let mut bw = make_base();
        let _style = bw.style();
        let _style_mut = bw.style_mut();
        // Just verify methods exist and don't panic
        bw.set_style(WidgetStyle::default());
    }

    #[test]
    fn test_signal_accessors_return_signals() {
        let bw = make_base();
        // All signal accessors should return Some (signal exists)
        let _ = bw.hover_signal();
        let _ = bw.mouse_down_signal();
        let _ = bw.mouse_up_signal();
        let _ = bw.key_down_signal();
        let _ = bw.key_up_signal();
        let _ = bw.focus_gained_signal();
        let _ = bw.focus_lost_signal();
        let _ = bw.redraw_requested_signal();
        let _ = bw.layout_requested_signal();
    }

    #[test]
    fn test_event_routing_mouse_move_emits_hover() {
        let mut bw = make_base();
        let hovered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let last_pos = std::sync::Arc::new(std::sync::Mutex::new(Point::new(0, 0)));
        let h = hovered.clone();
        let lp = last_pos.clone();
        bw.hover.connect(move |p| {
            h.store(true, std::sync::atomic::Ordering::SeqCst);
            *lp.lock().unwrap() = *p;
        });

        bw.handle_event(&Event::MouseMove { pos: Point::new(50, 25) });
        assert!(hovered.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(*last_pos.lock().unwrap(), Point::new(50, 25));
    }

    #[test]
    fn test_event_routing_key_down_emits_signal() {
        let mut bw = make_base();
        let emitted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let emitted_clone = emitted.clone();
        bw.key_down.connect(move |args| {
            let (key, _mods) = *args;
            if key == 65 {
                emitted_clone.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });

        bw.handle_event(&Event::KeyDown((65, 0)));
        assert!(emitted.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn modern_mouse_and_key_events_emit_base_signals() {
        let mut bw = make_base();
        let mouse_down = std::sync::Arc::new(std::sync::Mutex::new(None::<(Point, u32)>));
        let key_down = std::sync::Arc::new(std::sync::Mutex::new(None::<(u32, u32)>));
        let mouse_sink = mouse_down.clone();
        let key_sink = key_down.clone();
        bw.mouse_down.connect(move |args| {
            *mouse_sink.lock().unwrap() = Some(*args);
        });
        bw.key_down.connect(move |args| {
            *key_sink.lock().unwrap() = Some(*args);
        });

        bw.handle_event(&Event::MousePress { pos: Point::new(12, 34), button: 1, modifiers: 0 });
        bw.handle_event(&Event::KeyPress { key: 65, modifiers: 2 });

        assert_eq!(*mouse_down.lock().unwrap(), Some((Point::new(12, 34), 1)));
        assert_eq!(*key_down.lock().unwrap(), Some((65, 2)));
    }

    #[test]
    fn pointer_and_focus_events_emit_base_signals() {
        let mut bw = make_base();
        let hover = std::sync::Arc::new(std::sync::Mutex::new(None::<Point>));
        let released = std::sync::Arc::new(std::sync::Mutex::new(None::<(Point, u32)>));
        let focused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hover_sink = hover.clone();
        let release_sink = released.clone();
        let focus_sink = focused.clone();
        bw.hover.connect(move |pos| {
            *hover_sink.lock().unwrap() = Some(*pos);
        });
        bw.mouse_up.connect(move |args| {
            *release_sink.lock().unwrap() = Some(*args);
        });
        bw.focus_gained.connect(move || {
            focus_sink.store(true, std::sync::atomic::Ordering::SeqCst);
        });

        bw.handle_event(&Event::PointerMove {
            pos: Point::new(7, 9),
            pressure: 0.5,
            tilt_x: 0.0,
            tilt_y: 0.0,
        });
        bw.handle_event(&Event::PointerRelease {
            pos: Point::new(8, 10),
            button: 1,
            pressure: 0.0,
        });
        bw.handle_event(&Event::FocusGained { reason: FocusReason::Programmatic });

        assert_eq!(*hover.lock().unwrap(), Some(Point::new(7, 9)));
        assert_eq!(*released.lock().unwrap(), Some((Point::new(8, 10), 1)));
        assert!(focused.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn test_request_redraw_and_layout_emit_signals() {
        let bw = make_base();
        let redrawn = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let laid_out = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let r = redrawn.clone();
        let l = laid_out.clone();
        bw.redraw_requested.connect(move || r.store(true, std::sync::atomic::Ordering::SeqCst));
        bw.layout_requested.connect(move || l.store(true, std::sync::atomic::Ordering::SeqCst));

        bw.request_redraw();
        bw.request_layout();

        assert!(redrawn.load(std::sync::atomic::Ordering::SeqCst));
        assert!(laid_out.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// The base records hover from the pair the runtime synthesises.
    ///
    /// This is the reporting side of the state channel: before it existed, a control that
    /// did not track hover itself reported `Normal` no matter what the theme said.
    #[test]
    fn base_records_hover_from_enter_and_leave() {
        let mut bw = make_base();
        assert!(!bw.is_hovered());
        bw.handle_event(&Event::MouseEnter { pos: Point::new(1, 1) });
        assert!(bw.is_hovered(), "MouseEnter sets hovered");
        bw.handle_event(&Event::MouseLeave { pos: Point::new(1, 1) });
        assert!(!bw.is_hovered(), "MouseLeave clears hovered");
    }

    /// Press takes both the `pressed` paint flag and the grab; release drops both.
    #[test]
    fn base_records_press_and_release_with_the_grab() {
        let mut bw = make_base();
        // A press inside the widget's rectangle arms the gesture.
        bw.handle_event(&Event::MousePress { pos: Point::new(50, 30), button: 1, modifiers: 0 });
        assert!(bw.is_pressed());
        assert!(bw.is_grabbed());
        bw.handle_event(&Event::MouseRelease { pos: Point::new(50, 30), button: 1, modifiers: 0 });
        assert!(!bw.is_pressed());
        assert!(!bw.is_grabbed());
    }

    /// A press outside the rectangle must not arm the gesture.
    ///
    /// A themed control can paint outside its box; without the hit test its state
    /// channel would report pressed for a click that landed elsewhere.
    #[test]
    fn base_ignores_a_press_outside_its_rectangle() {
        let mut bw = make_base();
        bw.handle_event(&Event::MousePress { pos: Point::new(400, 400), button: 1, modifiers: 0 });
        assert!(!bw.is_pressed());
        assert!(!bw.is_grabbed());
    }

    /// `pressed` is continuous while the grab is not: a drag off clears the paint but
    /// keeps the ownership, and a drag back restores it.
    #[test]
    fn base_keeps_the_grab_while_a_drag_leaves_and_returns() {
        let mut bw = make_base();
        bw.handle_event(&Event::MousePress { pos: Point::new(50, 30), button: 1, modifiers: 0 });
        bw.handle_event(&Event::MouseMove { pos: Point::new(400, 400) });
        assert!(!bw.is_pressed(), "dragging off stops painting pressed");
        assert!(bw.is_grabbed(), "but the gesture is still ours");
        bw.handle_event(&Event::MouseMove { pos: Point::new(50, 30) });
        assert!(bw.is_pressed(), "dragging back re-commits the paint");
    }

    /// A focus ring is painted only for the reasons that warrant one.
    #[test]
    fn base_focus_reason_decides_the_ring() {
        let mut bw = make_base();
        assert!(!bw.draws_focus_ring(), "no focus, no ring");
        bw.handle_event(&Event::FocusGained { reason: FocusReason::Pointer });
        assert!(bw.focus_reason().is_some(), "focused");
        assert!(!bw.draws_focus_ring(), "a pointer press must not paint a ring");
        bw.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        assert!(bw.draws_focus_ring(), "Tab paints a ring");
        bw.handle_event(&Event::FocusLost);
        assert!(bw.focus_reason().is_none(), "FocusLost clears the reason");
    }

    #[cfg(feature = "3d")]
    #[test]
    fn item_transform_is_identity_until_set() {
        let bw = make_base();
        assert_eq!(bw.item_transform().map_point(Point::new(7, 3)), Point::new(7, 3));
    }

    /// The item transform is origin-centred: a quarter turn about `(10, 10)` moves the point
    /// `(20, 10)` to `(10, 20)` rather than rotating about the control's top-left corner.
    #[cfg(feature = "3d")]
    #[test]
    fn item_transform_rotates_and_scales_around_the_given_origin() {
        let mut bw = make_base();
        bw.set_item_transform(core::f32::consts::FRAC_PI_2, (1.0, 1.0), Point::new(10, 10));
        assert_eq!(bw.item_transform().map_point(Point::new(20, 10)), Point::new(10, 20));

        bw.set_item_transform(0.0, (2.0, 3.0), Point::new(0, 0));
        assert_eq!(bw.item_transform().map_point(Point::new(4, 5)), Point::new(8, 15));
    }

    /// A non-finite rotation or scale must not poison the stored matrix.
    #[cfg(feature = "3d")]
    #[test]
    fn item_transform_rejects_non_finite_parameters() {
        use crate::render::math3d::Mat3;

        let mut bw = make_base();
        bw.set_item_transform(f32::NAN, (1.0, 1.0), Point::new(0, 0));
        assert_eq!(bw.item_transform(), Mat3::IDENTITY);

        bw.set_item_transform(0.0, (f32::INFINITY, 1.0), Point::new(0, 0));
        assert_eq!(bw.item_transform(), Mat3::IDENTITY);
    }

    /// Under reduced motion the first call must already be the final transform.
    ///
    /// The setter has no intermediate state, so this is also the property an animating caller
    /// has to preserve: when the preference is on, it calls the setter once with the final
    /// parameters instead of scheduling frames.
    #[cfg(feature = "3d")]
    #[test]
    fn item_transform_lands_on_the_final_matrix_under_reduced_motion() {
        use crate::style::environment::{
            install_environment, uninstall_environment, EnvironmentProvider, MotionPreference,
        };

        struct ReduceMotion;
        impl EnvironmentProvider for ReduceMotion {
            fn motion_preference(&self) -> MotionPreference {
                MotionPreference::ReduceMotion
            }
        }

        let previous = install_environment(crate::compat::Box::new(ReduceMotion));
        let mut bw = make_base();
        bw.set_item_transform(core::f32::consts::FRAC_PI_2, (1.0, 1.0), Point::new(10, 10));
        let mapped = bw.item_transform().map_point(Point::new(20, 10));
        match previous {
            Some(previous) => {
                install_environment(previous);
            }
            None => {
                uninstall_environment();
            }
        }

        assert_eq!(mapped, Point::new(10, 20), "the first call must land on the final matrix");
    }

    /// A 45° turn about `Y` makes the far edge shorter than the near edge.
    ///
    /// The assertion is the perspective divide itself: with an orthographic (affine) rotation both
    /// vertical edges would have the same height. Reading the projected corner positions and
    /// comparing their distances is what proves the `w` term is being applied.
    #[cfg(feature = "3d")]
    #[test]
    fn item_rotation_maps_corners_with_a_perspective_divide() {
        use crate::render::math3d::Axis;

        let mut bw = make_base();
        let origin = Point::new(50, 50);
        bw.set_rotation(Axis::Y, core::f32::consts::FRAC_PI_4, origin);
        assert_eq!(
            bw.item_rotation(),
            Some((Axis::Y, core::f32::consts::FRAC_PI_4, origin)),
            "the settled rotation is readable back exactly"
        );

        let matrix = bw.item_projective_transform();
        let project = |x: f32, y: f32| {
            let (px, py, w) = matrix.project_row(x, y);
            assert!(w > 0.0, "a corner in front of the eye must have a positive divisor");
            (px / w, py / w)
        };
        // The control's local corners before the turn.
        let near_top = project(0.0, 0.0);
        let near_bottom = project(0.0, 100.0);
        let far_top = project(100.0, 0.0);
        let far_bottom = project(100.0, 100.0);
        let near_height = (near_top.1 - near_bottom.1).abs();
        let far_height = (far_top.1 - far_bottom.1).abs();
        assert!(
            near_height > far_height + 1.0,
            "the near edge ({near_height}) must be taller than the far edge ({far_height})"
        );
        assert!(
            (near_top.1 - far_top.1).abs() > 1.0,
            "the two top corners must not share a row once the card is turned"
        );
    }

    /// A zero rotation composes to exactly the affine transform.
    #[cfg(feature = "3d")]
    #[test]
    fn a_zero_item_rotation_is_exactly_the_affine_transform() {
        use crate::render::math3d::{Axis, Mat4};

        let mut bw = make_base();
        bw.set_item_transform(0.0, (2.0, 3.0), Point::new(4, 5));
        bw.set_rotation(Axis::Z, 0.0, Point::new(4, 5));
        assert_eq!(bw.item_projective_transform(), Mat4::from_affine(bw.item_transform()));
        let mapped = bw.item_transform().map_point(Point::new(7, 9));
        let (px, py, w) = bw.item_projective_transform().project_row(7.0, 9.0);
        assert_eq!((px / w).round() as i32, mapped.x);
        assert_eq!((py / w).round() as i32, mapped.y);
    }

    /// The two setters are independent and compose in the documented order.
    ///
    /// Calling one does not erase the other, and the affine stays the readable `Mat3` while the
    /// rotation stays the readable `(axis, angle, origin)` pair; the composite is the matrix the
    /// batch records.
    #[cfg(feature = "3d")]
    #[test]
    fn item_transform_and_rotation_compose_without_erasing_each_other() {
        use crate::render::math3d::{Axis, Mat4};

        let mut bw = make_base();
        bw.set_item_transform(0.0, (2.0, 2.0), Point::new(0, 0));
        bw.set_rotation(Axis::Y, 0.5, Point::new(10, 10));
        assert_eq!(
            bw.item_rotation(),
            Some((Axis::Y, 0.5, Point::new(10, 10))),
            "the rotation survives a later affine set"
        );

        bw.set_item_transform(0.0, (3.0, 3.0), Point::new(0, 0));
        assert_eq!(bw.item_rotation(), Some((Axis::Y, 0.5, Point::new(10, 10))));
        assert_eq!(bw.item_transform().m[0], 3.0, "the affine also survives the rotation set");
        assert_ne!(
            bw.item_projective_transform(),
            Mat4::from_affine(bw.item_transform()),
            "the composite must carry the rotation, not just the affine"
        );
    }

    /// A non-finite angle is treated as no turn, like the affine setter's parameters.
    #[cfg(feature = "3d")]
    #[test]
    fn item_rotation_rejects_a_non_finite_angle() {
        use crate::render::math3d::{Axis, Mat4};

        let mut bw = make_base();
        bw.set_rotation(Axis::X, f32::NAN, Point::new(0, 0));
        assert_eq!(
            bw.item_rotation(),
            Some((Axis::X, 0.0, Point::new(0, 0))),
            "a NaN angle must be stored as zero, not propagated"
        );
        assert_eq!(bw.item_projective_transform(), Mat4::IDENTITY);
    }

    /// A base widget draws no 3D geometry until both a mesh and a camera are set.
    #[cfg(feature = "3d")]
    #[test]
    fn mesh_3d_is_empty_until_a_mesh_and_a_camera_are_set() {
        use crate::core::Color;
        use crate::render::mesh3d::{Camera, Mesh3D, Vec3};

        let mut bw = make_base();
        assert!(bw.mesh_3d().is_none());
        assert!(bw.camera_3d().is_none());
        assert!(bw.mesh_3d_command().is_none());

        let cube = Mesh3D::cube(Vec3::ZERO, 2.0, [Color::RED; 6]);
        bw.set_mesh_3d(cube, crate::render::math3d::Mat4::IDENTITY);
        assert!(bw.mesh_3d().is_some());
        assert!(bw.mesh_3d_command().is_none(), "a mesh without a camera has no command");

        bw.set_camera_3d(Camera::new(
            Vec3::new(0.0, 0.0, 6.0),
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, 0.0),
        ));
        let command = bw.mesh_3d_command().expect("a mesh and a camera produce a command");
        match command {
            crate::render::RenderCommand::DrawMesh3D { mesh, viewport, .. } => {
                assert_eq!(mesh.triangle_count(), 12);
                assert_eq!(viewport, bw.geometry(), "the control's rectangle is the viewport");
            }
            other => panic!("expected DrawMesh3D, got {other:?}"),
        }

        bw.clear_mesh_3d();
        assert!(bw.mesh_3d().is_none());
        assert!(bw.mesh_3d_command().is_none());
    }

    /// Setting the same mesh or camera again is a no-op; a change requests one repaint.
    #[cfg(feature = "3d")]
    #[test]
    fn mesh_and_camera_setters_request_repaint_only_on_change() {
        use crate::core::Color;
        use crate::render::mesh3d::{Camera, Mesh3D, Vec3};

        let mut bw = make_base();
        let redraws = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let r = redraws.clone();
        bw.redraw_requested.connect(move || {
            r.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });

        let cube = Mesh3D::cube(Vec3::ZERO, 2.0, [Color::RED; 6]);
        bw.set_mesh_3d(cube.clone(), crate::render::math3d::Mat4::IDENTITY);
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 1);
        bw.set_mesh_3d(cube, crate::render::math3d::Mat4::IDENTITY);
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 1, "same mesh is a no-op");

        let camera = Camera::new(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        bw.set_camera_3d(camera);
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 2);
        bw.set_camera_3d(camera);
        assert_eq!(redraws.load(std::sync::atomic::Ordering::SeqCst), 2, "same camera is a no-op");
    }

    /// The whole path: a base widget's camera and mesh become a real cube on a surface.
    #[cfg(feature = "3d")]
    #[test]
    fn a_base_widget_draws_its_mesh_through_its_camera() {
        use crate::core::Color;
        use crate::render::mesh3d::{Camera, Mesh3D, Vec3};
        use crate::render::{PaintBackend, SoftwarePaintBackend};

        let mut bw = BaseWidget::new(WidgetKind::Button, Rect::new(0, 0, 120, 120), "Button");
        bw.set_mesh_3d(
            Mesh3D::cube(Vec3::ZERO, 2.0, [Color::rgb(200, 40, 40); 6]),
            crate::render::math3d::Mat4::IDENTITY,
        );
        bw.set_camera_3d(Camera::new(
            Vec3::new(3.0, 2.0, 6.0),
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, 0.0),
        ));
        let command = bw.mesh_3d_command().expect("a mesh and a camera produce a command");

        let mut backend = SoftwarePaintBackend::new(crate::core::Size::new(120, 120), 1.0);
        backend.begin_frame(Color::WHITE);
        backend.execute_command(&command);
        backend.end_frame();

        let painted = backend
            .frame_rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[0] != 255 || pixel[1] != 255 || pixel[2] != 255)
            .count();
        assert!(painted > 500, "the control's cube must paint a real area, got {painted}");
    }
}
