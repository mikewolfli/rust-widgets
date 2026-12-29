// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;
use core::fmt::{self, Formatter};

// Imports for the factory, which only exists where the full control set does.
#[cfg(widgets_unstripped)]
use crate::compat::HashMap;
use crate::compat::{String, Vec};

#[cfg(widgets_unstripped)]
use crate::core::Rect;
#[cfg(widgets_unstripped)]
use crate::widget::Widget;
use crate::widget::WidgetKind;

/// Runtime property value returned by capability-based reflection APIs.
///
/// This is the dynamically-typed counterpart of [`PropertyValueKind`]: the kind
/// says what a property *promises* to hold, and this holds it. Variants are kept
/// distinct even where the underlying type could collapse — `Int` and `UInt` are
/// separate, and both are separate from `Float` — so a written-back value keeps
/// the exact type the property declared it would.
#[derive(Debug, Clone, PartialEq)]
pub enum CapabilityValue {
    /// A present but empty value: "no selection", "not set". Distinct from
    /// [`CapabilityValue::Bool`]`(false)` and from an empty string.
    Null,
    /// A boolean, for properties whose [`PropertyValueKind`] is
    /// [`PropertyValueKind::Bool`].
    Bool(bool),
    /// A signed integer, for properties declared as
    /// [`PropertyValueKind::Int`].
    Int(i64),
    /// An unsigned integer, for indices, counts and lengths — properties
    /// declared as [`PropertyValueKind::UInt`]. Using the unsigned variant for a
    /// count is what lets a caller rely on it never being negative.
    UInt(u64),
    /// A floating-point number, for properties declared as
    /// [`PropertyValueKind::Float`]. Used even for values that happen to be
    /// whole numbers, so `1.0` and `1` are not interchangeable.
    Float(f64),
    /// A string, for text properties and for enumerated values, which travel as
    /// their token spelling (see [`PropertyValueKind::Enum`]).
    String(String),
    /// An RGBA colour.
    ///
    /// Colours used to travel as strings, which meant every caller had to agree on a
    /// spelling (`#rrggbbaa`? `rgb(..)`? a named colour?) and a typo became a silently
    /// wrong colour instead of a refused write. Carrying the parsed value makes the
    /// declared kind enforceable: a write of anything else is a `TypeMismatch`.
    Color(crate::core::Color),
    /// A rectangle in logical pixels.
    ///
    /// Geometry used to travel as a `"x,y,w,h"` string, which is worse than the
    /// colour case because it is not a type at all — the components had to be split
    /// and re-parsed by every consumer, and a malformed string was indistinguishable
    /// from a valid one until it was too late to report.
    ///
    /// # Scope
    ///
    /// A widget's *own* geometry is still read-only and still set through the
    /// dedicated geometry entry point, because a control's placement is the layout's
    /// business rather than a property. This variant exists for properties that are
    /// genuinely rectangles of their own — a plot area, a clipping region, a source
    /// image crop.
    Rect(crate::core::Rect),
    /// A structured icon descriptor suitable for persistence and declarative views.
    IconSpec(crate::widget::icon_source::IconSpec),
    /// An ordered group of values — the payload of an event whose shape the schema declares as a
    /// tuple (`(T, T)`, `(T, T, T)`, `(T, T, T, T)`), list (`Vec<T>`), or a mixed record.
    ///
    /// # Why this exists
    ///
    /// A composite event payload (`RangeSlider::range_changed` is `(f64, f64)`, `Grid::cell_clicked`
    /// is `(usize, usize)`, `CodeEditor::cursor_moved` is `(usize, usize)`) used to be flattened to
    /// its `Debug` spelling and delivered as [`Self::String`], so a subscriber that read the schema
    /// ("a pair of numbers") could not read the value as numbers at all — it got `"(25.0, 75.0)"`.
    /// That is the "declared shape vs delivered value" asymmetry BLUE19 (#95/#96) rules out. This
    /// variant carries the components **as their own [`CapabilityValue`]s**, so a tuple payload
    /// delivers a tuple and each part keeps its declared kind.
    ///
    /// # Ordering, and why it is a `Vec` and not a fixed arity
    ///
    /// The order is the payload's own order (a pair is `[first, second]`), which is the one thing a
    /// consumer can rely on. A `Vec` rather than `(a, b, c, d)` because the schema covers arities 2–4
    /// **and** a variable-length list: one variant with a length serves all of them, and the declared
    /// `EventPayloadShape` is what tells a consumer
    /// which arrangement to expect.
    Tuple(crate::compat::Vec<CapabilityValue>),
    /// An ordered, id-keyed list of records — the value of a collection property (BLUE26 B26.09).
    ///
    /// # Why a variant of its own rather than a `Tuple` of records
    ///
    /// A `Tuple` is positional and carries no schema: nothing in it says which field is the identity,
    /// which fields are required, or what a field's kind is. A designer handing a control a list of
    /// rows needs all three, and — because the list is *ordered* while an item's identity is not its
    /// position — it needs the identity question answered, not implied. The list therefore carries
    /// its own [`RecordList`](crate::widget::capability::records::RecordList), which carries the
    /// schema it is judged by.
    ///
    /// The alternative was to carry the list as its JSON spelling in [`Self::String`]. That is
    /// refused: a stringified list is accepted by any setter, so a typo in a field name would produce
    /// a control nothing like the document asked for, with no error anywhere.
    Records(crate::widget::capability::records::RecordList),
}

impl CapabilityValue {
    /// The text this value carries, or `None` when it is not a string.
    ///
    /// # Why this accessor had to be added (BLUE19 T-23)
    ///
    /// The generated code needs to read a `text`/`title` property out of a `Node`, and there was no
    /// way to ask a `CapabilityValue` for its string: the enum's variants are public, so the only
    /// route was a `match` at every call site. The T-23 round added this after a **compile failure**
    /// in generated code that called `as_str` — the method the API reads as if it existed.
    ///
    /// It is deliberately **narrow**: `Int`/`UInt`/`Bool` return `None` rather than a formatted
    /// string, because a caller that wants text out of a number is making a presentation decision
    /// that belongs at the call site (and `WireCompatibility::Converted` already documents that a
    /// number → text wire is a *conversion* rather than an identity).
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text.as_str()),
            _ => None,
        }
    }

    /// The boolean this value carries, or `None` when it is not one.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// The signed integer this value carries, or `None`.
    ///
    /// A `UInt` that fits returns `Some`, so a caller reading an index does not have to know which
    /// variant the property was declared as. A `UInt` that does **not** fit returns `None` rather
    /// than wrapping — a silent wrap would be a wrong value presented as a right one.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            Self::UInt(value) => i64::try_from(*value).ok(),
            _ => None,
        }
    }

    /// The unsigned integer this value carries, or `None`.
    ///
    /// The mirror of [`Self::as_i64`]: a non-negative `Int` returns `Some`, a negative one returns
    /// `None` because there is no unsigned value that means it.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::UInt(value) => Some(*value),
            Self::Int(value) => u64::try_from(*value).ok(),
            _ => None,
        }
    }

    /// Renders this value the way it would be announced to a person.
    ///
    /// # Why a presentation method lives on the value
    ///
    /// [`Self::as_str`] is deliberately narrow — it returns text only for a `String`, because
    /// inventing a rendering at each call site is how two call sites come to disagree. Accessibility
    /// needs the opposite: a slider holds a `Float` and a progress bar a `UInt`, and a screen reader
    /// must be told something for both. Putting the rendering here means one spelling for a number,
    /// shared by every caller that has to speak a value.
    ///
    /// A float is written without a trailing `.0` when it is integral, so a rating of 3 is announced
    /// as `3` rather than `3.0`, matching how the control itself draws it.
    /// `Null` renders as the empty string: the documented "not set" value has nothing to announce,
    /// and an empty announcement is what makes a caller treat it as absent.
    pub fn to_announcement_string(&self) -> alloc::string::String {
        match self {
            Self::Bool(value) => {
                if *value {
                    alloc::string::String::from("true")
                } else {
                    alloc::string::String::from("false")
                }
            }
            Self::Int(value) => alloc::format!("{}", value),
            Self::UInt(value) => alloc::format!("{}", value),
            Self::Float(value) => {
                if value.is_finite() && value.fract() == 0.0 {
                    // An integral float is announced as the integer it is.
                    alloc::format!("{}", *value as i64)
                } else {
                    alloc::format!("{}", value)
                }
            }
            Self::String(text) => text.clone(),
            // A colour and a rectangle are not announcements: they have no spoken form a person
            // could act on, and the roles that carry them (a swatch, a layout box) are already
            // named by their label. Rendering them as empty is deliberate, and it is spelled out
            // per variant rather than hidden behind a wildcard so a variant added later has to make
            // the same decision consciously.
            Self::Color(_) | Self::Rect(_) | Self::IconSpec(_) => alloc::string::String::new(),
            // A tuple is not a single announcement either. Announcing it would require joining the
            // parts and inventing a separator and a reading order, which is a presentation choice the
            // control that owns the value should make (see `RangeSlider::accessible_value`).
            Self::Tuple(_) => alloc::string::String::new(),
            // A record list is not an announcement of one thing: a chip group announces "3 selected
            // of 7" through its own label, and a list of rows has no spoken form that a single
            // string could carry honestly.
            Self::Records(_) => alloc::string::String::new(),
            Self::Null => alloc::string::String::new(),
        }
    }
}

#[cfg(test)]
mod announcement_tests {
    use super::CapabilityValue;

    /// Values are rendered the way a person reads them, and values with no spoken form render empty.
    ///
    /// # The two rules this pins
    ///
    /// An integral float is announced as an integer, because a rating of `3.0` is drawn as `3` and a
    /// screen reader saying "three point zero" would be describing a number the user never saw.
    /// A colour and a rectangle render empty, because inventing text for them would put noise into
    /// an announcement; `Null` is the documented "not set" and must be distinguishable from a
    /// genuine zero, which is why it renders empty rather than `"0"`.
    #[test]
    fn values_render_the_way_they_are_read() {
        assert_eq!(CapabilityValue::Int(40).to_announcement_string(), "40");
        assert_eq!(CapabilityValue::UInt(7).to_announcement_string(), "7");
        assert_eq!(CapabilityValue::Float(3.0).to_announcement_string(), "3");
        assert_eq!(CapabilityValue::Float(3.5).to_announcement_string(), "3.5");
        assert_eq!(CapabilityValue::Bool(true).to_announcement_string(), "true");
        assert_eq!(CapabilityValue::Bool(false).to_announcement_string(), "false");
        assert_eq!(CapabilityValue::String("Hello".into()).to_announcement_string(), "Hello");

        // Not set is not zero.
        assert_eq!(CapabilityValue::Null.to_announcement_string(), "");
        // These have no spoken form.
        assert_eq!(
            CapabilityValue::Color(crate::core::Color::rgb(1, 2, 3)).to_announcement_string(),
            ""
        );
        assert_eq!(
            CapabilityValue::Rect(crate::core::Rect::new(0, 0, 10, 10)).to_announcement_string(),
            ""
        );
    }
}

/// Why a capability-based property read or write did not happen.
///
/// The distinction that matters to a caller is between *"you asked for something
/// that does not exist"* and *"it exists but you cannot do that"*: the first
/// means the caller should look elsewhere, the second that it should stop
/// retrying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityAccessError {
    /// The id does not address a known widget. Returned for a stale id as well
    /// as for one that was never valid, so an id that used to work can start
    /// producing this.
    UnknownWidget,
    /// The widget exists but does not publish a property by that name. This is
    /// the honest "no" for an unsupported property — never a silent success.
    UnknownProperty,
    /// The property carries a persisted resource descriptor, but this write path has no resource
    /// resolver. Resolve it through an explicit project apply context before presenting it.
    ResourceResolutionRequired,
    /// The current icon is runtime-only geometry and cannot be represented by a persisted descriptor.
    IconSourceNotPersistable,
    /// The property was found but is not writable. A read of the same name
    /// still succeeds.
    ReadOnlyProperty,
    /// The property exists but the supplied [`CapabilityValue`] is not of its
    /// declared [`PropertyValueKind`]. No coercion is attempted, so a write must
    /// use the variant the property declares.
    TypeMismatch,
    /// The property is meaningful for other widget kinds but not this one. An
    /// operation the widget's interaction model cannot honour is reported here
    /// rather than being accepted and ignored.
    UnsupportedOnWidget,
    /// The property was found and the value was the right type, but the value itself
    /// addresses nothing — an index past the end of the collection, or a position that
    /// does not exist.
    ///
    /// # Why this is distinct from [`CapabilityAccessError::UnsupportedOnWidget`]
    ///
    /// The two say opposite things to the caller. `UnsupportedOnWidget` means "stop
    /// asking, this control will never do that", so a caller should not retry. This one
    /// means "this control does that, but not at *that* index", so the caller's mistake
    /// is the argument and the same call with a valid index succeeds.
    ///
    /// Reporting an out-of-range index as `UnsupportedOnWidget` sent callers to look for
    /// a different control when the real mistake was in their own argument, and it made
    /// the error indistinguishable from a genuine capability gap in logs.
    OutOfRange,
    /// The control has no command by that name.
    ///
    /// The counterpart of [`CapabilityAccessError::UnknownProperty`] for the imperative
    /// half of the contract, and deliberately not folded into it: a caller reading the
    /// error needs to know whether it named state or an action, because the two are
    /// discovered from different lists (`property_names()` versus
    /// `WidgetCapability::commands`).
    ///
    /// # Why this variant had to be added
    ///
    /// `WidgetProperties::command` needs a "no such command" answer, and the
    /// alternatives were both worse: returning `Ok(())` reports success for an action
    /// that did not happen, and returning `UnknownProperty` tells the caller to look in
    /// the property schema for a name that belongs to the command list. This error is
    /// also what makes the command list falsifiable — the test that calls every
    /// published command distinguishes "the control refuses it" from "the control ran
    /// it" by this variant.
    UnknownCommand,
    /// The property was found, was writable, and the value was the right type — but it violated a
    /// constraint the schema declares (BLUE26 B26.02).
    ///
    /// # Why this is distinct from [`CapabilityAccessError::OutOfRange`]
    ///
    /// `OutOfRange` is a *command* result meaning "the command exists but needs a payload this call
    /// did not carry". This is a *property* result meaning "the value you supplied is outside the
    /// range the schema declares". Folding them would make a caller that mistyped a number see the
    /// same error as one that called a command without its argument — two different mistakes with
    /// two different fixes.
    ///
    /// # Why the property name and the reason are carried
    ///
    /// The plan requires the error to contain the property name and the refusal reason, so a
    /// designer can point at the field and say why. A bare "constraint violated" would leave the
    /// caller to guess which of several constraints on the property it broke.
    ConstraintViolation {
        /// The property whose constraint was violated.
        property: crate::compat::String,
        /// Why the value was refused, in the validator's own words.
        reason: crate::compat::String,
    },
}

impl core::fmt::Display for CapabilityAccessError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownWidget => f.write_str("the id does not address a known widget"),
            Self::UnknownProperty => {
                f.write_str("the widget does not publish a property by that name")
            }
            Self::ResourceResolutionRequired => write!(
                f,
                "the property carries a persisted resource descriptor that must be resolved \
                 through a project apply context before it can be written"
            ),
            Self::IconSourceNotPersistable => write!(
                f,
                "the current icon is runtime-only geometry and cannot be represented by a \
                 persisted descriptor"
            ),
            Self::ReadOnlyProperty => f.write_str("the property exists but is not writable"),
            Self::TypeMismatch => write!(
                f,
                "the supplied value's type does not match the property's declared value kind"
            ),
            Self::UnsupportedOnWidget => {
                f.write_str("the property is not supported by this widget kind")
            }
            Self::OutOfRange => write!(
                f,
                "the supplied value addresses nothing: the index or position does not exist"
            ),
            Self::UnknownCommand => f.write_str("the control has no command by that name"),
            Self::ConstraintViolation { property, reason } => {
                write!(f, "property `{property}` violated its declared constraint: {reason}")
            }
        }
    }
}

impl core::error::Error for CapabilityAccessError {}

/// A runtime-enforced constraint on a property's value (BLUE26 B26.02).
///
/// # Why an enum rather than separate fields on the schema
///
/// Different kinds have different real constraints: an integer has a range, a float additionally
/// has a precision, a list has a length bound. Separate `Option<…>` fields on [`PropertySchema`]
/// would let a bool declare a range and a string declare a length, neither of which any validator
/// should honour. One enum whose variants are meaningful only for the kinds they apply to makes an
/// inapplicable constraint unrepresentable — and the validator only consults the variant that fits
/// the declared kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Constraint {
    /// The value must lie within an inclusive numeric range.
    ///
    /// Only declared for a property whose control **bounds** the value, so the bound is evidence
    /// about the control rather than a designer's wish: the control either refuses outside it or
    /// coerces the value to an end of it, either way the state a reader observes is always inside.
    /// The validator's answer is the same for both — a write outside the range is refused with the
    /// bound named — because silently accepting a value the control will move is how an editor ends
    /// up displaying something the control does not hold (`ProgressCircle::value` clamps to
    /// `[0.0, 1.0]`, and a designer that wrote `1.5` must learn it will not be stored as such).
    Range(RangeSpec),
    /// The number of decimal places a float is held to.
    ///
    /// A precision of `Some(n)` means the control rounds to `n` places; `None` means it stores the
    /// value verbatim. Only declared for a control that actually rounds.
    Precision {
        /// Decimal places, or `None` for "no rounding".
        places: Option<u8>,
    },
    /// The value may not be empty (a non-empty string, a non-empty list).
    Required,
}

/// An inclusive numeric range, as an editor and a validator both need it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeSpec {
    /// The lowest accepted value.
    pub minimum: f64,
    /// The highest accepted value.
    pub maximum: f64,
    /// The increment the control steps by, when it has one.
    ///
    /// `None` when the control accepts any value in the range — an editor shows a free slider rather
    /// than a stepped one, which is the honest rendering of a control that does not step.
    pub step: Option<f64>,
}

impl RangeSpec {
    /// Whether `value` lies within the range, inclusive.
    ///
    /// A non-finite value is never in range: `NaN` compares false against every bound, and an
    /// infinity is by definition outside a finite range. Reporting that as "in range" would let an
    /// editor accept a value the control would clamp to an end.
    pub fn contains(&self, value: f64) -> bool {
        value.is_finite() && value >= self.minimum && value <= self.maximum
    }
}

/// The outcome of validating a value against a property's constraints (BLUE26 B26.02).
#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintViolation {
    /// A numeric value fell outside its declared range.
    OutOfRange {
        /// The property the value was for.
        property: String,
        /// The offending value.
        value: f64,
        /// The declared range.
        range: RangeSpec,
    },
    /// An empty value was supplied for a `Required` property.
    Empty {
        /// The property the value was for.
        property: String,
    },
    /// A record list did not conform to the schema its property declares (BLUE26 B26.09).
    RecordList {
        /// The property the value was for.
        property: String,
        /// What was wrong with the list — which record, which field, and why.
        cause: crate::widget::capability::records::RecordViolation,
    },
}

impl ConstraintViolation {
    /// The property this violation is about, so a caller can point at it.
    pub fn property(&self) -> &str {
        match self {
            Self::OutOfRange { property, .. }
            | Self::Empty { property }
            | Self::RecordList { property, .. } => property,
        }
    }

    /// The record this violation is about, when it is about one.
    ///
    /// `None` for a scalar violation. A designer uses this to select the offending row rather than
    /// the whole property.
    pub fn record_index(&self) -> Option<usize> {
        match self {
            Self::RecordList { cause, .. } => cause.index(),
            _ => None,
        }
    }
}

impl core::fmt::Display for ConstraintViolation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::OutOfRange { property, value, range } => write!(
                f,
                "property `{property}` rejected {value}: outside the enforced range [{}, {}]",
                range.minimum, range.maximum
            ),
            Self::Empty { property } => {
                write!(f, "property `{property}` rejected an empty value: it is required")
            }
            Self::RecordList { property, cause } => {
                write!(f, "property `{property}` rejected a record list: {cause}")
            }
        }
    }
}

/// Validates `value` against `schema`'s constraints, returning the first violation.
///
/// # One validator for every path (BLUE26 B26.02)
///
/// The capability write path ([`WidgetFactory::write_property`]), the JSON loader
/// (`json::properties::apply_widget_property`) and the generator's pre-check
/// (`designer::generator::emit_node`) all need the same answer to "is this value acceptable for
/// this property?". Those three callers reach the rule through here — two of them via
/// [`validate_constraints`], because they hold the constraint slice rather than a whole schema —
/// instead of each re-deriving it, which is how three implementations would come to disagree.
///
/// A value whose kind does not match the declared kind is **not** rejected here — that is the
/// property contract's `TypeMismatch`, reported by the write itself. This validator only answers
/// the *range/required* question, so the two checks do not overlap.
///
/// [`WidgetFactory::write_property`]: crate::widget::capability::WidgetFactory::write_property
pub fn validate_property_value(
    property: &str,
    schema: &PropertySchema,
    value: &CapabilityValue,
) -> Result<(), ConstraintViolation> {
    validate_constraints(property, schema.constraints, value)?;
    // The record-shape rule needs the schema, not the constraint slice, so it lives here rather than
    // in `validate_constraints` — which is the entry point a caller with only a `&[Constraint]` can
    // reach. Every path that validates a value against a *declared property* comes through this
    // function (see the note on it above), so the check is not avoidable by using another entry
    // point.
    if let CapabilityValue::Records(list) = value {
        // A record list is *meaningless* without the schema the property declared, so a `Records`
        // row that publishes none refuses the value rather than treating it as an open list. The
        // contract is what stops an unvalidated shape travelling under a declared name.
        let Some(record_schema) = schema.record_schema else {
            return Err(ConstraintViolation::RecordList {
                property: property.into(),
                cause: crate::widget::capability::records::RecordViolation::SchemaMissing,
            });
        };
        // Judged against the schema the **property** declares, never the one the value brought
        // with it: judging it by its own would let a caller satisfy a rule with a schema the
        // control never published. A list from JSON or the ABI carries no schema at all, so this
        // is also the only place its records can be checked.
        return list
            .validate_against(record_schema)
            .map_err(|cause| ConstraintViolation::RecordList { property: property.into(), cause });
    }
    // A non-`Records` value written to a `Records` property is the property contract's own
    // `TypeMismatch`, reported by the write itself — the same division of labour the range check has,
    // so the two kinds of complaint do not overlap.
    Ok(())
}

/// Validates `value` against a constraint slice, returning the first violation.
///
/// The same implementation as [`validate_property_value`], for a caller that has the constraints
/// of a property in hand but not the whole [`PropertySchema`] — the JSON loader and the
/// generator's pre-check both resolve a property to its declared kind and constraints separately.
/// Splitting the rule out this way keeps **one** implementation of it while letting those callers
/// reuse it; a second copy is what the single-validator rule exists to prevent.
pub fn validate_constraints(
    property: &str,
    constraints: &[Constraint],
    value: &CapabilityValue,
) -> Result<(), ConstraintViolation> {
    for constraint in constraints {
        match constraint {
            Constraint::Range(range) => {
                if let Some(number) = numeric_value(value) {
                    if !range.contains(number) {
                        return Err(ConstraintViolation::OutOfRange {
                            property: property.into(),
                            value: number,
                            range: *range,
                        });
                    }
                }
            }
            Constraint::Precision { .. } => {
                // Precision is a *documentation* fact for an editor (how many places to show); the
                // control rounds rather than refusing, so there is nothing to reject.
            }
            Constraint::Required => {
                if is_empty_value(value) {
                    return Err(ConstraintViolation::Empty { property: property.into() });
                }
            }
        }
    }
    Ok(())
}

/// The numeric view of a value, for a range check; `None` for a non-numeric value.
fn numeric_value(value: &CapabilityValue) -> Option<f64> {
    match value {
        CapabilityValue::Int(inner) => Some(*inner as f64),
        CapabilityValue::UInt(inner) => Some(*inner as f64),
        CapabilityValue::Float(inner) => Some(*inner),
        _ => None,
    }
}

/// Whether a value is "empty" for a `Required` constraint.
fn is_empty_value(value: &CapabilityValue) -> bool {
    match value {
        CapabilityValue::Null => true,
        CapabilityValue::String(text) => text.is_empty(),
        CapabilityValue::Tuple(items) => items.is_empty(),
        // An empty record list is "no items", which is what `Required` refuses — the same reading
        // `Tuple` gets, because they are the same statement about a collection.
        CapabilityValue::Records(list) => list.is_empty(),
        _ => false,
    }
}

/// Primitive property value kinds used by capability metadata.
///
/// These name the *declared* type of a property in [`PropertySchema`], which is
/// what separates [`PropertyValueKind::Int`] from
/// [`PropertyValueKind::UInt`] and [`PropertyValueKind::Enum`] from
/// [`PropertyValueKind::String`] at the metadata level even though both pairs
/// are carried by the same runtime variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyValueKind {
    /// Boolean-valued; carried as [`CapabilityValue::Bool`].
    Bool,
    /// Signed-integer-valued; carried as [`CapabilityValue::Int`].
    Int,
    /// Unsigned-integer-valued, for indices and counts; carried as
    /// [`CapabilityValue::UInt`].
    UInt,
    /// Floating-point-valued; carried as [`CapabilityValue::Float`].
    Float,
    /// A number whose integer/decimal form is chosen at runtime by another property.
    ///
    /// # Why this is not just `Float`
    ///
    /// `spin_box` publishes `value`, `minimum`, `maximum` and `single_step`. With
    /// `decimals == 0` those report `CapabilityValue::Int` — an integer spin box must not
    /// make every caller unwrap a float — and with `decimals > 0` they report `Float`.
    /// Declaring `Int` would be wrong in decimal mode; declaring `Float` would be wrong
    /// in integer mode. Declaring `Number` says the one true thing: this property is a
    /// number, and the task of picking the carrier belongs to the control.
    ///
    /// It is distinct from `Float` because it must *accept* an `Int` as well (a caller
    /// writing `{"value": 3}` must keep working after decimals are enabled), and distinct
    /// from `Int` for the mirror reason. Carried as [`CapabilityValue::Int`] or
    /// [`CapabilityValue::Float`].
    Number,
    /// Free text; carried as [`CapabilityValue::String`].
    String,
    /// One of a fixed set of choices. Carried as [`CapabilityValue::String`]
    /// holding the choice's token spelling, so the value is the enum's name
    /// rather than its ordinal; an unrecognised token is a parse failure, not a
    /// different variant.
    Enum,
    /// An RGBA colour, carried as [`CapabilityValue::Color`].
    Color,
    /// A rectangle in logical pixels, carried as [`CapabilityValue::Rect`].
    Rect,
    /// A structured icon source, carried as [`CapabilityValue::IconSpec`].
    IconSpec,
    /// An ordered, id-keyed list of records, carried as [`CapabilityValue::Records`] (BLUE26 B26.09).
    ///
    /// # Why the field list lives on the schema rather than in this variant
    ///
    /// This enum is `Copy` and is compared by value in a dozen places; a payload would make every one
    /// of those decisions again. The fields are declared beside the property instead, on
    /// [`PropertySchema::record_schema`] — the same arrangement [`Self::Enum`] uses for its accepted
    /// tokens, and for the same reason: the list of legal shapes belongs to the property that
    /// declares it, and the kind only has to say "read the schema for the shape".
    ///
    /// A property of this kind is checked against its schema by
    /// [`validate_property_value`] — every record, the required fields, the identity and the
    /// uniqueness rule — so a malformed list is refused with the offending record and field named
    /// rather than applied.
    Records,
    /// An ordered list of strings, carried as [`CapabilityValue::Tuple`] of
    /// [`CapabilityValue::String`].
    ///
    /// # Why a list kind rather than `Records`
    ///
    /// A combo box's items, a roller's options and a sparkline's samples are **positional lists
    /// with no identity**: two identical labels are legal, and there is no field to key them by.
    /// `Records` requires a unique id per row, so declaring these as records would either reject a
    /// legitimate duplicate label or invent an id the control does not have. The list kind is the
    /// honest shape: order is the whole value, and each element is one scalar.
    StringList,
    /// An ordered list of numbers, carried as [`CapabilityValue::Tuple`] of numeric
    /// [`CapabilityValue`]s ([`CapabilityValue::Float`] or an integer variant).
    ///
    /// A sample series (a sparkline) is the motivating case. A non-finite sample is refused at
    /// the JSON boundary, because a `NaN` in a document is not a number any reader can consume.
    NumberList,
    /// An ordered list of RGBA colours, carried as [`CapabilityValue::Tuple`] of
    /// [`CapabilityValue::Color`].
    ///
    /// A swatch grid's palette is the motivating case. It is a separate kind from [`Self::Color`]
    /// because a *list* of colours and *one* colour are different values: declaring the list with
    /// the scalar kind made `get` answer a `Tuple<Color>` the schema did not describe, made a
    /// `Color` write look legal when the control requires a list, and made the derived
    /// `set_colors` command advertise one colour. The list kind is the honest declaration.
    ColorList,
}

/// Whether a value's runtime shape satisfies a declared [`PropertyValueKind`] on the **property**
/// path.
///
/// [`CapabilityValue::Null`] is accepted for every kind: it is the documented "not set" value, and
/// many optional `UInt`/`Bool` rows genuinely accept it. The numeric widenings are the ones
/// [`coercion`](super::coercion) defines (in-range `UInt` to `Int`, non-negative `Int` to `UInt`,
/// either integer to `Float`). `Color` additionally accepts the `#rrggbbaa` string the controls'
/// `expect_color` has always taken; a `Rect` accepts a four-number tuple for the same reason.
///
/// `Records` is true only for a [`CapabilityValue::Records`] value; the *field* matcher in
/// `records.rs` refuses it because a record cannot carry a nested record list.
pub fn value_matches_property_kind(value: &CapabilityValue, kind: PropertyValueKind) -> bool {
    if matches!(value, CapabilityValue::Null) {
        return true;
    }
    match kind {
        PropertyValueKind::Bool => matches!(value, CapabilityValue::Bool(_)),
        PropertyValueKind::Int => match value {
            CapabilityValue::Int(_) => true,
            CapabilityValue::UInt(number) => i64::try_from(*number).is_ok(),
            _ => false,
        },
        PropertyValueKind::UInt => match value {
            CapabilityValue::UInt(_) => true,
            CapabilityValue::Int(number) => *number >= 0,
            _ => false,
        },
        PropertyValueKind::Float | PropertyValueKind::Number => matches!(
            value,
            CapabilityValue::Float(_) | CapabilityValue::Int(_) | CapabilityValue::UInt(_)
        ),
        PropertyValueKind::String | PropertyValueKind::Enum => {
            matches!(value, CapabilityValue::String(_))
        }
        PropertyValueKind::Color => {
            matches!(value, CapabilityValue::Color(_) | CapabilityValue::String(_))
        }
        PropertyValueKind::Rect => match value {
            CapabilityValue::Rect(_) => true,
            CapabilityValue::Tuple(items) => {
                items.len() == 4 && items.iter().all(numeric_value_is_some)
            }
            _ => false,
        },
        PropertyValueKind::IconSpec => matches!(value, CapabilityValue::IconSpec(_)),
        PropertyValueKind::Records => matches!(value, CapabilityValue::Records(_)),
        PropertyValueKind::StringList
        | PropertyValueKind::NumberList
        | PropertyValueKind::ColorList => {
            // The list kinds are all carried as a `Tuple`; the element shape is the control's own
            // declaration (and is validated by its extractor and, for records, by the record
            // schema). The variant check is what this function owns, so it accepts any tuple.
            matches!(value, CapabilityValue::Tuple(_))
        }
    }
}

/// Whether a value is one of the numeric carriers.
fn numeric_value_is_some(value: &CapabilityValue) -> bool {
    matches!(value, CapabilityValue::Int(_) | CapabilityValue::UInt(_) | CapabilityValue::Float(_))
}

/// Metadata for one readable/writable property.
///
/// `PartialEq` but not `Eq`: a constraint carries an `f64` bound (see [`RangeSpec`]), which has no
/// total equality. Nothing in the crate keys a map or set on a schema, so dropping `Eq` is a
/// non-change for every existing use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropertySchema {
    /// The property's name, as accepted by the property API. A widget may
    /// publish several names for the same property (aliases), in which case each
    /// has its own schema entry pointing at the same underlying value.
    pub name: &'static str,
    /// The declared type of the value. A write whose variant does not match fails with
    /// [`CapabilityAccessError::TypeMismatch`] rather than being silently coerced.
    ///
    /// [`CapabilityValue::Null`] is accepted for every kind: it is the documented "not set"
    /// value, and several optional numeric/boolean rows genuinely use it. The numeric widenings
    /// [`coercion`](super::coercion) defines are accepted too (`Int`/`UInt` for `Number`, an
    /// in-range `UInt` for `Int`, either integer for `Float`), because those are carriers of one
    /// declared numeric type rather than a different kind. The check is
    /// [`value_matches_property_kind`], applied by the property write path before the control
    /// sees the value.
    pub value_kind: PropertyValueKind,
    /// Whether the property can be read. `false` means a read answers
    /// [`CapabilityAccessError::UnknownProperty`], exactly as an unresolvable
    /// name would.
    pub readable: bool,
    /// Whether the property can be written. `false` with `readable` true is a
    /// read-only property, and a write answers
    /// [`CapabilityAccessError::ReadOnlyProperty`].
    pub writable: bool,
    /// The accepted spellings for a [`PropertyValueKind::Enum`] property, in the order
    /// they should be offered to a user. Empty for every other kind.
    ///
    /// # Why this is a field and not a lookup elsewhere
    ///
    /// An enum property's legal values were previously undiscoverable from outside: the
    /// tokens existed only as string literals inside each control's `set` arm, so a
    /// caller driving the property API could not present a choice without duplicating
    /// that knowledge — and nothing made the duplicate fail when the control changed.
    /// Carrying the list in the schema makes the control's own declaration the single
    /// source, reachable through `rw_widget_property_tokens`.
    ///
    /// # How existing entries stay valid
    ///
    /// This field is filled by [`PropertySchema::new`] and the `bool`/`number`/
    /// `text`/`enum` constructors. The 1200-odd struct literals in this crate were
    /// written before this field existed, so they are migrated to the constructors
    /// rather than hand-edited — see the note on each constructor.
    pub accepted_tokens: &'static [&'static str],
    /// The runtime-enforced constraints on this property's value, empty when it has none
    /// (BLUE26 B26.02).
    ///
    /// # Why this is a field rather than a second schema
    ///
    /// A designer's property editor needs to know a number's range and a float's precision, and
    /// the *same* facts must be enforced when the capability API writes the property
    /// ([`WidgetFactory::write_property`]), when the JSON loader applies it
    /// (`json::properties::apply_widget_property`) and when the generator pre-checks a literal
    /// (`designer::generator::emit_node`). Keeping the constraints on the schema the control
    /// already publishes makes those three paths read one declaration (principle #54/#101) through
    /// [`validate_property_value`]; a second table would be the drift this crate's rules forbid.
    ///
    /// # Only real, checkable constraints belong here
    ///
    /// A constraint is added only when the control **actually bounds** the value — see
    /// [`Constraint::Range`] — because a declared bound the control ignores would make an editor
    /// refuse a legal value or accept one the control will coerce. The constructors leave the slice
    /// empty, so a property with no constraint declares none rather than a permissive default that
    /// reads as a real bound.
    ///
    /// [`WidgetFactory::write_property`]: crate::widget::capability::WidgetFactory::write_property
    pub constraints: &'static [Constraint],
    /// Whether the value is produced by a person typing into the control (RW-122).
    ///
    /// A preview needs this to tell "the control displays the document's value" from "a person
    /// changed this value since the document was loaded". Comparing the displayed text against
    /// the document cannot answer that for a control whose document never mentioned `text`, and
    /// it cannot tell a genuine `text_changed` from a declaration write. This flag names the
    /// property whose value is user input; the event side stays the same, so a host that wants
    /// "only edits by a person" still checks the flag before trusting a change signal.
    pub user_input: bool,
    /// The record schema for a [`PropertyValueKind::Records`] property, `None` for every other kind
    /// (BLUE26 B26.09).
    ///
    /// # Why this is a field rather than more `PropertyValueKind` variants
    ///
    /// `PropertyValueKind` is `Copy` and appears in match arms across the crate; a payload would make
    /// every one of those decisions again, and would make two schemas for the same shape compare
    /// unequal by pointer. The field list is a property of the *property*, exactly as
    /// [`Self::accepted_tokens`] is for an enum, and it is filled by
    /// [`PropertySchema::records`] so the constructors a control's table already uses are untouched.
    ///
    /// A `Records` property with no schema here is refused rather than treated as an open list: a
    /// list whose shape nothing declared cannot be checked, and accepting it would be the
    /// "unvalidated value under a declared name" this field exists to prevent.
    pub record_schema: Option<&'static crate::widget::capability::records::RecordSchema>,
}

impl PropertySchema {
    /// A schema entry with no accepted-token list.
    ///
    /// The constructor to use for every non-enum property: it keeps `accepted_tokens`
    /// empty, which is the correct answer for a value whose legal inputs are not a fixed
    /// set.
    pub const fn new(
        name: &'static str,
        value_kind: PropertyValueKind,
        readable: bool,
        writable: bool,
    ) -> Self {
        Self {
            name,
            value_kind,
            readable,
            writable,
            accepted_tokens: &[],
            constraints: &[],
            record_schema: None,
            user_input: false,
        }
    }

    /// A [`PropertyValueKind::Enum`] entry that publishes its legal spellings.
    ///
    /// The tokens must be the spellings `set` actually accepts.
    /// `published_enum_tokens_are_accepted_by_their_control` in
    /// `properties_tests.rs` writes every writable enum token of every registered
    /// capability back through `widget_property_set`, so a list that has drifted from
    /// the control's parser fails rather than misleading a caller.
    pub const fn enumerated(
        name: &'static str,
        readable: bool,
        writable: bool,
        accepted_tokens: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            value_kind: PropertyValueKind::Enum,
            readable,
            writable,
            accepted_tokens,
            constraints: &[],
            record_schema: None,
            user_input: false,
        }
    }

    /// A [`PropertyValueKind::Records`] entry that publishes the shape of one record (BLUE26 B26.09).
    ///
    /// # Why a constructor rather than a builder
    ///
    /// A `Records` property is *meaningless* without its schema — the validator and every reader of
    /// the value need the field list — so there is no valid intermediate state to build from. Making
    /// the schema a constructor argument means a `Records` entry cannot be written without one,
    /// which is the one thing a builder could not guarantee.
    pub const fn records(
        name: &'static str,
        readable: bool,
        writable: bool,
        schema: &'static crate::widget::capability::records::RecordSchema,
    ) -> Self {
        Self {
            name,
            value_kind: PropertyValueKind::Records,
            readable,
            writable,
            accepted_tokens: &[],
            constraints: &[],
            record_schema: Some(schema),
            user_input: false,
        }
    }

    /// The record schema for a [`PropertyValueKind::Records`] property.
    pub const fn record_schema(
        &self,
    ) -> Option<&'static crate::widget::capability::records::RecordSchema> {
        self.record_schema
    }

    /// Attaches runtime-enforced constraints to this schema entry. Chainable and `const`.
    ///
    /// # Why a builder rather than more constructors
    ///
    /// 1450 schema entries are written with [`Self::new`] and [`Self::enumerated`], and adding a
    /// constraint arg to either would either break every call site or force a positional `&[]` at
    /// each one. A chained `const fn` leaves those call sites untouched and makes the handful of
    /// entries that *do* have a real constraint read as "this property, plus its bound".
    ///
    /// `const` so a constrained entry can stay a `static`/`const` item, which is what the
    /// per-control `*_PROPERTIES` tables are.
    pub const fn constrained(self, constraints: &'static [Constraint]) -> Self {
        Self { constraints, ..self }
    }

    /// Marks this property as one a person types into (RW-122).
    ///
    /// Chainable and `const` for the same reason as [`Self::constrained`]: the property tables
    /// are `static` slices, and only the handful of editable-text entries need the flag.
    pub const fn user_input(self) -> Self {
        Self { user_input: true, ..self }
    }

    /// The accepted spellings, or an empty slice for a non-enum property.
    pub const fn accepted_tokens(&self) -> &'static [&'static str] {
        self.accepted_tokens
    }

    /// The runtime-enforced constraints, or an empty slice when the property has none.
    pub const fn constraints(&self) -> &'static [Constraint] {
        self.constraints
    }
}

/// How an event's payload is *shaped*, separately from what it holds.
///
/// # Why this is a second field rather than more [`PropertyValueKind`] variants
///
/// A real signal payload is not always one scalar. `PaneLayoutChanged` carries
/// `Vec<f32>`, `TabMoved` carries `(usize, usize)`, `RichEdit::selection_changed`
/// carries `Option<(usize, usize)>`. Folding those into the kind enum would either
/// multiply it (`Tuple2UInt`, `Tuple3UInt`, `ListFloat`, …) or force a false claim:
/// describing a pair of integers as `UInt` loses the second component, and describing
/// it as `String` loses the fact that both are numbers.
///
/// Two fields keep the two questions separate, and each is answerable exactly:
///
/// * `payload_kind` — *what* the value is; the counterpart of
///   [`PropertySchema::value_kind`], which is what makes a wire to a property
///   checkable, and what the JSON round-trip asserts on.
/// * `payload_shape` — *how many* and *in what arrangement*; what a designer needs
///   to render "value: number" versus "values: 2 numbers".
///
/// # Why a `Mixed` row still declares a kind
///
/// A payload such as `(String, u32, String)` has no single kind. It declares
/// [`PropertyValueKind::String`] plus [`EventPayloadShape::Mixed`]: the kind is the
/// type the value is *carried* as across a boundary, and the shape is the honest
/// statement that the real payload is richer. Declaring a scalar shape for it would
/// claim the value is safely usable as that scalar, which is exactly the kind of
/// overstatement that makes a designer offer a wire which cannot exist.
///
/// [`PropertyValueKind`]: PropertyValueKind
/// [`PropertySchema::value_kind`]: PropertySchema::value_kind
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventPayloadShape {
    /// Exactly one value of the declared kind.
    Scalar,
    /// Zero or one value of the declared kind (`Option<T>`); `CapabilityValue::Null`
    /// is the absent case.
    OptionalScalar,
    /// A variable-length list of the declared kind (`Vec<T>`); empty is a legal value,
    /// so it is distinct from [`Self::OptionalScalar`].
    ListScalar,
    /// Two values of the declared kind: `(T, T)`.
    Tuple2,
    /// Three values of the declared kind: `(T, T, T)`.
    Tuple3,
    /// Four values of the declared kind: `(T, T, T, T)`.
    Tuple4,
    /// An optional pair of the declared kind: `Option<(T, T)>` — a selection that may
    /// cover more than one position, or be absent.
    OptionalTuple2,
    /// More than one kind in one payload (`(String, u32, String)`). The declared kind is
    /// how the whole value travels; there is no arity to promise, because the parts are
    /// not of one type.
    Mixed,
}

/// Metadata for one published event, the counterpart of [`PropertySchema`].
///
/// # Why the event side needed this
///
/// The property side of a capability carries a type ([`PropertyValueKind`]) and a runtime
/// value ([`CapabilityValue`]); the event side used to carry a bare name. A name says
/// nothing a consumer can act on: a designer cannot render the payload type, a wire cannot
/// be type-checked, and JSON cannot express a mapping. Every one of those is a *first*
/// requirement of the designer this library is being prepared for, not a last one.
///
/// # Compatibility
///
/// [`WidgetCapability::events`] changed from `&'static [&'static str]` to
/// `&'static [EventSchema]`. `connect_event` resolves the same names as before — a name
/// published then is published now, and a name refused then is refused now — so this is a
/// widening of the declaration, not a change of behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSchema {
    /// The event's name, spelled exactly as `connect_event` accepts it.
    pub name: &'static str,
    /// The declared type of the payload, or `None` for an event that carries no value.
    ///
    /// `None` is the honest answer for `clicked`, `dismissed` and the rest of the
    /// payload-free majority; it is also the answer for a payload that is the unit type,
    /// because "an event that happened" and "an event that happened and reported `()`"
    /// are the same fact and two representations of it would be indistinguishable.
    pub payload: Option<PropertyValueKind>,
    /// The arrangement of the payload, or `None` when there is no payload.
    pub shape: Option<EventPayloadShape>,
}

impl EventSchema {
    /// A schema for an event that carries no value.
    pub const fn unit(name: &'static str) -> Self {
        Self { name, payload: None, shape: None }
    }

    /// A schema for an event carrying exactly one value of `kind`.
    pub const fn scalar(name: &'static str, kind: PropertyValueKind) -> Self {
        Self { name, payload: Some(kind), shape: Some(EventPayloadShape::Scalar) }
    }

    /// A schema for an event whose payload is a list of `kind`.
    pub const fn list(name: &'static str, kind: PropertyValueKind) -> Self {
        Self { name, payload: Some(kind), shape: Some(EventPayloadShape::ListScalar) }
    }

    /// A schema for an event carrying a pair of `kind`.
    pub const fn pair(name: &'static str, kind: PropertyValueKind) -> Self {
        Self { name, payload: Some(kind), shape: Some(EventPayloadShape::Tuple2) }
    }

    /// Whether this event carries a value a subscriber can read.
    pub const fn has_payload(&self) -> bool {
        self.payload.is_some()
    }
}

/// The manifest spelling of "this container accepts any constructible child".
///
/// A container's allowed-child list is a constraint, and "no constraint" is not the same fact as
/// "no children". An empty list cannot express both, so an unconstrained container publishes this
/// wildcard in its manifest row instead. It is a token, not a [`WidgetKind`], and therefore never
/// appears in [`child_kinds_for`].
pub const ANY_CHILD_WILDCARD: &str = "*";

/// The child kinds a container of `kind` constrains its children to, empty when it constrains none.
///
/// # Why this is a lookup and not a field on [`WidgetCapability`]
///
/// `WidgetCapability` is written as a struct literal in every registration table in this crate. A
/// new field would break all of them at once for a fact that only a handful of kinds have. The
/// default answer here covers the containers that exist today, so no existing literal changes.
///
/// # Why there is no per-row override
///
/// There used to be a second path: `WidgetCapability::with_children` recorded a constraint in a
/// process-wide `OnceLock<Mutex<HashMap<..>>>` keyed by canonical name. Its only writer was its own
/// unit test — every registration row used this table — so the map was always empty in production
/// while `child_kinds` paid a lock on the manifest path and `check_locking` reported it as widget
/// state behind a mutex. The override was deleted rather than exempted: an always-empty table is
/// not a capability, and `child_kinds` now answers from this one table.
///
/// # Empty means "unconstrained", not "no children"
///
/// A generic container — a tab widget, a stacked widget, a splitter, a grid, a panel — accepts any
/// constructible child. An empty slice is that fact. [`is_container_kind`] distinguishes it from a
/// control that holds no children at all; a manifest reader uses both, so the two answers cannot be
/// confused.
pub fn child_kinds_for(kind: WidgetKind) -> &'static [WidgetKind] {
    match kind {
        // An MDI area hosts sub-windows, whose constructible form is the `panel` capability. Its
        // capability row is `GroupBox`-kinded (`pub type Panel = GroupBox`), so the constraint
        // names that kind rather than the `Panel` enum variant that has no row of its own.
        #[cfg(widgets_unstripped)]
        WidgetKind::MdiArea => &[WidgetKind::GroupBox],
        // `DockWidget` used to name `DockPanel` here, but `pub type DockPanel = DockWidget`
        // makes that the container's own type: the row constrained a dock to hold a dock and
        // nothing else. A dock panel is documented as holding *one child widget*, so it is an
        // unconstrained single-child container like `ScrollArea`.
        _ => &[],
    }
}

/// Whether a container of `parent` may hold a child of `child`.
///
/// The single decision point behind [`child_kinds_for`] and
/// [`child_factory_names`]: a leaf accepts nothing, a container with no declared constraint
/// (the manifest's [`ANY_CHILD_WILDCARD`]) accepts any constructible child, and a constrained
/// container (the dock, the MDI area) accepts only the kinds it names. Tests walk the exported
/// manifest with this predicate, so a child list and its parent's kind cannot drift apart.
pub fn accepts_child_kind(parent: WidgetKind, child: WidgetKind) -> bool {
    if !is_container_kind(parent) {
        return false;
    }
    let declared = child_kinds_for(parent);
    declared.is_empty() || declared.contains(&child)
}

/// Whether `kind` is a container that may hold child widgets.
///
/// This is deliberately separate from [`child_kinds_for`]: that function's empty answer means
/// "unconstrained" for a container and carries no meaning for a leaf control.
pub fn is_container_kind(kind: WidgetKind) -> bool {
    match kind {
        WidgetKind::Panel | WidgetKind::Frame | WidgetKind::GroupBox | WidgetKind::ScrollArea => {
            true
        }
        #[cfg(widgets_unstripped)]
        WidgetKind::DockWidget
        | WidgetKind::DockPanel
        | WidgetKind::MdiArea
        | WidgetKind::TabWidget
        | WidgetKind::StackedWidget
        | WidgetKind::Splitter
        | WidgetKind::Grid
        | WidgetKind::CollapsiblePane
        | WidgetKind::Toolbox
        | WidgetKind::Carousel
        | WidgetKind::Accordion
        // Layout wrappers: each holds one or more children, so a designer must still be able to
        // ask "what may I drop here?" even though the answer is "anything".
        | WidgetKind::Flex
        | WidgetKind::FlowLayout
        | WidgetKind::WrapLayout
        | WidgetKind::Center
        | WidgetKind::Align
        | WidgetKind::SizedBox
        | WidgetKind::Padding
        | WidgetKind::Expanded
        | WidgetKind::Flexible
        | WidgetKind::IntrinsicWidth
        | WidgetKind::AspectRatio
        // Surfaces that own a content area.
        | WidgetKind::NavigationStack
        | WidgetKind::SafeArea
        | WidgetKind::BottomSheet
        | WidgetKind::NavigationDrawer
        | WidgetKind::ModalBottomSheet
        | WidgetKind::Popover
        | WidgetKind::AdaptiveScaffold
        | WidgetKind::SwipeToDismiss => true,
        _ => false,
    }
}

/// Every name a designer may use for `capability`, sorted and de-duplicated.
///
/// The capability's own `aliases` list holds doc spellings (`btn` for `button`); the registry holds
/// *capability rows* that share the struct (`context_menu` for `menu`). Both are names a designer can
/// drop, so a manifest lists both. Sorting here is what keeps the export byte-stable.
pub fn manifest_aliases(capability: &WidgetCapability) -> Vec<String> {
    let mut aliases: Vec<String> =
        capability.aliases.iter().map(|alias| String::from(*alias)).collect();
    aliases
        .extend(crate::widget::capability::aliases_of(capability.canonical_name).map(String::from));
    aliases.sort();
    aliases.dedup();
    aliases
}

/// The factory names a designer may nest inside `capability`.
///
/// A container with no explicit constraint accepts any constructible child, which the manifest
/// spells as [`ANY_CHILD_WILDCARD`]. A leaf answers an empty list.
pub fn child_factory_names(capability: &WidgetCapability) -> Vec<String> {
    if !is_container_kind(capability.kind) {
        return Vec::new();
    }
    let declared = capability.child_kinds();
    if declared.is_empty() {
        return core::iter::once(String::from(ANY_CHILD_WILDCARD)).collect();
    }
    #[cfg(widgets_unstripped)]
    {
        declared
            .iter()
            .filter_map(|child| {
                crate::widget::capability::factory_name_for_kind(*child).map(String::from)
            })
            .collect()
    }
    // A stripped build has no factory to name children from. The wildcard answer above still
    // applies; an explicitly constrained container reports no names rather than inventing them.
    #[cfg(not(widgets_unstripped))]
    {
        Vec::new()
    }
}

/// Capability metadata for a widget kind.
#[derive(Debug, Clone)]
pub struct WidgetCapability {
    /// The widget kind this metadata describes.
    pub kind: WidgetKind,
    /// The kind's canonical name: the spelling the widget factory accepts, e.g.
    /// `"code_editor"`.
    pub canonical_name: &'static str,
    /// Alternative names the factory also accepts for this kind. Lookup is by
    /// name, so aliases exist so callers do not have to know which spelling the
    /// factory happened to register first.
    pub aliases: &'static [&'static str],
    /// Every property this kind publishes, for discovery and for validating a
    /// name before using it.
    pub properties: &'static [PropertySchema],
    /// Every event the kind publishes, with its payload type, for discovery and for
    /// validating a name before subscribing to it.
    ///
    /// The names are the ones [`WidgetFactory::connect_event`] accepts; the payload is
    /// derived from the signal the name resolves to in the control's own source, and kept
    /// honest by `tools/check_event_payload_types.py`.
    ///
    /// [`WidgetFactory::connect_event`]: crate::widget::capability::WidgetFactory::connect_event
    pub events: &'static [EventSchema],
    /// Names of the commands the kind accepts.
    pub commands: &'static [&'static str],
}

impl WidgetCapability {
    /// The child kinds this capability constrains its children to, empty when it constrains none.
    ///
    /// Answers from the shared table [`child_kinds_for`], which is what lets the registration
    /// literals state a constraint by kind instead of carrying a per-row field.
    pub fn child_kinds(&self) -> &'static [WidgetKind] {
        child_kinds_for(self.kind)
    }
}

/// One property entry in exported capability manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityPropertyManifest {
    /// The property's name, type and accessibility, as published by the widget.
    pub schema: PropertySchema,
    /// The value the property holds on a freshly created widget, before any
    /// write. Captured so a consumer can tell an untouched property from one set
    /// to its default explicitly.
    pub default_value: CapabilityValue,
}

/// One event entry in an exported capability manifest.
///
/// The owned counterpart of [`EventSchema`]. It exists for the same reason
/// [`CapabilityPropertyManifest`] does: a manifest outlives the `&'static` capability table it
/// came from, so every borrowed field is copied out — including the name, which a designer may
/// hold long after the table is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventManifest {
    /// The published event name, as `connect_event` accepts it.
    pub name: String,
    /// The declared payload type, or `None` when the event carries no value.
    pub payload: Option<PropertyValueKind>,
    /// The arrangement of the payload.
    pub shape: Option<EventPayloadShape>,
}

/// Exportable snapshot for one widget capability.
///
/// The `&'static` slices of [`WidgetCapability`] become owned `Vec`s here, which
/// is what makes a manifest suitable for serialising, sending across a boundary
/// or storing beyond the lifetime of the capability table it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetCapabilityManifest {
    /// The widget kind the snapshot describes.
    pub kind: WidgetKind,
    /// The kind's canonical factory name.
    pub canonical_name: &'static str,
    /// The kind's alternative factory names.
    pub aliases: Vec<&'static str>,
    /// Every published property with its default value.
    pub properties: Vec<CapabilityPropertyManifest>,
    /// Every published event with its payload type.
    pub events: Vec<EventManifest>,
    /// Names of the commands the kind accepts.
    pub commands: Vec<&'static str>,
}

/// Constructor signature the factory registers for each control.
#[cfg(widgets_unstripped)]
/// Constructs a widget from a geometry and a text payload.
///
/// Public because [`crate::widget::capability::WidgetFactory::try_register`] takes one: an extension
/// that adds a control supplies its own constructor, and a registration API whose parameter type is
/// not nameable would be unusable outside this crate. A plain function pointer rather than a boxed
/// closure, so registration stays allocation-free and `WidgetFactory` keeps its `Hash`-map-of-fns
/// shape.
pub type WidgetCtor = fn(Rect, &str) -> Box<dyn Widget>;

/// Why a control could not be registered.
///
/// See [`crate::widget::capability::WidgetFactory::try_register`] for why a name collision is an error
/// rather than a silent replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrationError {
    /// The name (canonical or alias) is already answered by another control.
    NameTaken {
        /// The name the caller tried to claim.
        name: &'static str,
        /// The canonical name of the control that already owns it, so a message can name both.
        existing: &'static str,
    },
}

impl core::fmt::Display for RegistrationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RegistrationError::NameTaken { name, existing } => write!(
                f,
                "the name '{name}' is already registered as '{existing}'; an extension must pick a \
                 name the factory does not already answer to"
            ),
        }
    }
}

impl core::error::Error for RegistrationError {}

/// Factory + metadata registry for dynamic widget instantiation.
///
/// Gated with the full control set: the factory registers a constructor per
/// concrete control type, so it only exists where those types do. The
/// [property contract](crate::widget::capability::properties_trait::WidgetProperties)
/// is independent of it and available in every profile.
///
/// The four tables are only ever *filled* by `register_core_widgets`, which is
/// itself gated on the full widget set. In a build without it the factory still
/// exists — the creation path needs a value to ask and get an honest "no" from —
/// but every table stays empty, so the dead-code allowance below covers exactly
/// that profile and nothing else.
#[cfg(widgets_unstripped)]
#[cfg_attr(not(full_widgets), allow(dead_code))]
pub struct WidgetFactory {
    pub(crate) capabilities: Vec<WidgetCapability>,
    pub(crate) key_to_index: HashMap<String, usize>,
    pub(crate) kind_to_index: HashMap<WidgetKind, Vec<usize>>,
    pub(crate) constructors: HashMap<String, WidgetCtor>,
    /// Schema defaults an externally-registered kind answers, keyed by canonical name.
    ///
    /// The parent's own kinds answer from `access::default_widget_property_default_value`; a
    /// package that registers a kind from outside this crate has no row there, so it registers
    /// its provider here. `default_property_value` consults this first, which keeps one declared
    /// table answering the factory, a designer and the docs.
    pub(crate) property_defaults: HashMap<&'static str, fn(&str) -> Option<CapabilityValue>>,
}

#[cfg(test)]
mod constraint_tests {
    use super::*;

    fn range_schema() -> PropertySchema {
        PropertySchema::new("value", PropertyValueKind::Float, true, true)
            .constrained(&[Constraint::Range(RangeSpec { minimum: 0.0, maximum: 1.0, step: None })])
    }

    /// A value inside the range is accepted.
    #[test]
    fn a_value_inside_the_range_validates() {
        let schema = range_schema();
        assert!(validate_property_value("value", &schema, &CapabilityValue::Float(0.5)).is_ok());
        // The bounds are inclusive.
        assert!(validate_property_value("value", &schema, &CapabilityValue::Float(0.0)).is_ok());
        assert!(validate_property_value("value", &schema, &CapabilityValue::Float(1.0)).is_ok());
    }

    /// A value outside the range is refused, and the violation names the property and the bound.
    #[test]
    fn a_value_outside_the_range_is_refused_with_the_reason() {
        let schema = range_schema();
        let violation = validate_property_value("value", &schema, &CapabilityValue::Float(1.5))
            .expect_err("1.5 is outside [0, 1]");
        assert_eq!(violation.property(), "value");
        let message = format!("{violation}");
        assert!(message.contains("value"), "{message}");
        assert!(message.contains("1.5"), "{message}");
    }

    /// A non-finite value is never in range, whatever the bounds.
    #[test]
    fn a_non_finite_value_is_refused() {
        let schema = range_schema();
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                validate_property_value("value", &schema, &CapabilityValue::Float(value)).is_err(),
                "{value} must not be in a finite range"
            );
        }
    }

    /// A property with no constraints accepts every value of its kind.
    #[test]
    fn an_unconstrained_property_accepts_anything() {
        let schema = PropertySchema::new("text", PropertyValueKind::String, true, true);
        assert!(
            validate_property_value("text", &schema, &CapabilityValue::String("".into())).is_ok()
        );
        assert!(validate_property_value("text", &schema, &CapabilityValue::Int(999)).is_ok());
        assert!(schema.constraints().is_empty(), "no constraint is the honest default");
    }

    /// A `Required` constraint refuses an empty string and an empty list, but not a zero.
    #[test]
    fn required_refuses_emptiness_but_not_zero() {
        let schema = PropertySchema::new("text", PropertyValueKind::String, true, true)
            .constrained(&[Constraint::Required]);
        assert!(
            validate_property_value("text", &schema, &CapabilityValue::String("".into())).is_err()
        );
        assert!(
            validate_property_value("text", &schema, &CapabilityValue::String("x".into())).is_ok()
        );
        // A zero is a value, not an absence.
        let numeric = PropertySchema::new("count", PropertyValueKind::Int, true, true)
            .constrained(&[Constraint::Required]);
        assert!(validate_property_value("count", &numeric, &CapabilityValue::Int(0)).is_ok());
    }

    /// A `Precision` constraint documents rather than refuses: the control rounds.
    #[test]
    fn precision_documents_without_refusing() {
        let schema = PropertySchema::new("value", PropertyValueKind::Float, true, true)
            .constrained(&[Constraint::Precision { places: Some(2) }]);
        assert!(validate_property_value("value", &schema, &CapabilityValue::Float(1.23456)).is_ok());
    }

    /// RW-41: `child_kinds` answers from the shared table, and the container predicate agrees.
    ///
    /// `Panel`/`Button` rather than a constrained kind such as `DockWidget`: those variants exist
    /// only in an unstripped build, and this test runs in every profile.
    #[test]
    fn child_kinds_answers_from_the_shared_table() {
        let capability = WidgetCapability {
            kind: WidgetKind::Panel,
            canonical_name: "rw41_test_capability",
            aliases: &[],
            properties: &[],
            events: &[],
            commands: &[],
        };
        assert_eq!(capability.child_kinds(), child_kinds_for(WidgetKind::Panel));
        // A kind with no constraint reports an empty slice rather than inventing one.
        let leaf = WidgetCapability { kind: WidgetKind::Button, ..capability };
        assert!(leaf.child_kinds().is_empty());
        assert!(is_container_kind(WidgetKind::Panel));
        assert!(!is_container_kind(WidgetKind::Button));
    }

    /// S3-04: a leaf accepts nothing, an unconstrained container accepts anything, and a
    /// constrained container accepts exactly the kinds it declares.
    #[test]
    fn accepts_child_kind_covers_leaf_wildcard_and_constrained() {
        assert!(accepts_child_kind(WidgetKind::Panel, WidgetKind::Button));
        assert!(accepts_child_kind(WidgetKind::Panel, WidgetKind::Panel));
        assert!(!accepts_child_kind(WidgetKind::Button, WidgetKind::Panel));

        #[cfg(widgets_unstripped)]
        {
            // `DockPanel` is the same type as `DockWidget` (`pub type DockPanel = DockWidget`),
            // so the dock is an unconstrained single-child container, not a dock-holds-dock row.
            assert!(accepts_child_kind(WidgetKind::DockWidget, WidgetKind::Button));
            assert!(accepts_child_kind(WidgetKind::DockWidget, WidgetKind::DockPanel));
            assert!(accepts_child_kind(WidgetKind::MdiArea, WidgetKind::GroupBox));
            assert!(!accepts_child_kind(WidgetKind::MdiArea, WidgetKind::Button));
        }
    }

    /// `RangeSpec::contains` must be inclusive and reject non-finite values.
    #[test]
    fn range_spec_contains_is_inclusive() {
        let range = RangeSpec { minimum: -1.0, maximum: 1.0, step: None };
        assert!(range.contains(-1.0));
        assert!(range.contains(1.0));
        assert!(range.contains(0.0));
        assert!(!range.contains(1.0001));
        assert!(!range.contains(f64::NAN));
    }
}
