// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Forwards a control's own signal emissions to a name-addressed
//! [`CustomSignalHub`].
//!
//! # The gap this closes
//!
//! [`WidgetFactory::connect_event`](crate::widget::capability::WidgetFactory::connect_event)
//! lets a caller subscribe to an event name a capability publishes, and its tests prove
//! the subscription is validated and delivers. What they do **not** prove — because it is
//! not true of `connect_event` alone — is that the *control* reaches that subscriber.
//! `connect_event` registers a slot on a hub; the control emits its own typed signals
//! (`Button`'s `clicked`, `Slider`'s `value_changed`). Nothing joined the two, so a
//! subscriber validated against a published name would still never be called by a real
//! control.
//!
//! # Why this is a binder and not automatic
//!
//! A control's signals are **typed**: `clicked` is `GenericSignal`, `value_changed` is
//! `Signal1<i32>`, `toggled` is `Signal1<bool>`. A hub name is untyped
//! (`CustomSignalHub::emit(name)` carries no value). Bridging them therefore requires a
//! per-event decision about what happens to the payload, and that decision belongs to the
//! caller: one that does not use the values does not pay for them, and one that does
//! supplies the mapping rather than receiving a lossy default.
//!
//! This type is the reusable half: it owns the subscriptions and removes them together,
//! so a dropped binder leaves nothing behind.
//!
//! # What a host has to do
//!
//! One call per control, whatever names its capability publishes:
//!
//! ```no_run
//! # use std::sync::Arc;
//! # use rust_widgets::core::Rect;
//! # use rust_widgets::signal::{CustomSignalHub, EventSignalBinder};
//! # use rust_widgets::widget::Button;
//! # let hub = Arc::new(CustomSignalHub::new());
//! # let control = Button::new("Save".to_string(), Rect::new(0, 0, 100, 24));
//! let mut binder = EventSignalBinder::new(hub);
//! binder.forward_all(&control); // wires every published name in one call
//! ```
//!
//! [`Self::forward_all`] walks the control's published events and subscribes to each through
//! [`Widget::event_signal_dyn`](crate::widget::Widget::event_signal_dyn), so a converted control is
//! covered by a single line and a name the panel offers **is** wired. The older per-name entries
//! (`forward_unit`, `forward_mapped`) remain for a hand-written wire that wants to observe a value
//! on the way past, but they are no longer the shape a host should reach for: asking a host to write
//! one line per event is exactly the work rule #98 rules out, because a designer learns its wires at
//! run time and cannot pre-generate them.
//!
//! # Wiring status (read this before assuming an event fires)
//!
//! **No control in this library wires itself to a hub.** Signals and the hub are two
//! separate worlds by design: a control owns its typed signals and knows nothing
//! about an application-level name space, and a hub knows nothing about controls. The
//! join is the *host's* job, performed at mount time.
//!
//! `EventSignalBinder` is the mechanism for that join, and
//! `tests/event_signal_bridge_test.rs` is its proof — but that test performs the
//! wiring itself. It proves the binder **works**, not that this crate already did the
//! wiring for any control. Two consequences a caller must know:
//!
//! * `WidgetFactory::connect_event` returns `Ok` for any published name whether or not
//!   anything is wired to it, because "is this name valid?" and "is something
//!   emitting it?" are different questions. Subscribing therefore cannot fail just
//!   because a host skipped the wiring step — an event that is valid but unwired is
//!   indistinguishable from an event that never occurs.
//! * [`Self::detached`] exists for a control built without a hub; its forward calls are
//!   documented no-ops, so a host that uses it has opted out explicitly rather than silently.
//!
//! The single host entry point is [`Self::forward_all`]: one call per control, wiring every name
//! the control's capability publishes by asking the control for each one's signal through
//! [`Widget::event_signal_dyn`](crate::widget::Widget::event_signal_dyn). This covers payload-free
//! names (`clicked`, `dismissed`) and payload-carrying names (`value_changed` is `Signal1<i32>`,
//! `toggled` is `Signal1<bool>`) alike, because the erasure happens inside the control where the
//! concrete payload type is still known. The count it returns is the number of names it wired, so a
//! caller that receives `0` can see the control contributed nothing instead of assuming it did.
//!
//! [`Self::forward_widget_events`] is the earlier, narrower helper: it wires the one name every
//! `Widget` is guaranteed to have — the base `clicked` signal — and nothing else. It remains so an
//! existing caller keeps working, but a new caller choosing between the two wants `forward_all`.
//!
//! Exhaustiveness of the *subscribable* side is stated by
//! `tests/event_signal_bridge_test.rs`'s `every_published_event_accepts_a_forwarding_call`,
//! which requires every name a capability publishes to be accepted by `forward_unit`/`forward_mapped`
//! (i.e. to have a hub destination). That is a real guarantee, but it is narrower than it sounds:
//! it proves a forwarding call **can** be made for each published name, not that this crate
//! **does** make one. Nothing here wires a control's non-`clicked` events automatically —
//! see "Wiring status" above — so a control whose events are never forwarded by its host still
//! has published names that are valid and inert.

use super::CustomSignalHub;
use crate::signal::{ConnectionHandle, GenericSignal, Signal1};
use alloc::boxed::Box;
use alloc::sync::Arc;

/// A set of hub subscriptions that forwards control signals, removed together.
///
/// The subscription list is kept so dropping the binder unsubscribes everything it added.
/// Without it, a rebuilt control would gain a subscriber per rebuild — the leak a
/// "connect and forget" binding produces.
///
/// # Why there is no separate wiring ledger
///
/// An earlier revision kept a process-wide count of how many events each control *kind* had
/// published and wired. That count was historical (it never decreased on unbind), shared across
/// instances of a kind, and folded with `max`/`sum`, so it answered "what did some instance of this
/// kind once resolve" rather than "is *this* control's wire live". The live answer is derivable
/// from the subscriptions the binder actually holds — see [`Self::event_is_wired`] and
/// [`Self::unwired_events_for`] — so the ledger was removed rather than kept alongside a second
/// source of truth (rule #101).
pub struct EventSignalBinder {
    /// `Arc`, not `CustomSignalHub`, because the hub's state is a `Mutex` and it is
    /// therefore not `Clone`. A slot must own a handle to emit through, so the shared
    /// handle is an `Arc` — the same shape every other signal in this module uses.
    hub: Option<Arc<CustomSignalHub>>,
    forwards: alloc::vec::Vec<Forwarded>,
    /// Whether this binder has ever wired anything.
    ///
    /// `unwired_events_for` answers `None` ("not wired yet") until the first `forward_*` call, and a
    /// live `Some(count)` afterwards — even across `unbind_all`. That is what keeps "never wired"
    /// distinct from "wired and then unbound": both have an empty `forwards`, but only the second
    /// has a history, and the query must report the second as fully unwired rather than as no answer
    /// (BLUE-issue E-07).
    wired_once: bool,
}

impl Default for EventSignalBinder {
    fn default() -> Self {
        Self::detached()
    }
}

impl EventSignalBinder {
    /// Creates an empty binder that forwards into `hub`.
    pub fn new(hub: Arc<CustomSignalHub>) -> Self {
        Self { hub: Some(hub), forwards: alloc::vec::Vec::new(), wired_once: false }
    }

    /// Creates a binder with nowhere to forward, so the forwarding calls are no-ops.
    ///
    /// Used by a control constructed without an application hub. The alternative —
    /// forcing every caller to supply one — would make the hub a mandatory part of every
    /// constructor, which is the global state this design avoids.
    pub fn detached() -> Self {
        Self { hub: None, forwards: alloc::vec::Vec::new(), wired_once: false }
    }

    /// Reports whether this binder forwards into a hub.
    pub fn is_attached(&self) -> bool {
        self.hub.is_some()
    }

    /// Number of subscriptions this binder owns.
    pub fn len(&self) -> usize {
        self.forwards.len()
    }

    /// Reports whether no subscription has been registered.
    pub fn is_empty(&self) -> bool {
        self.forwards.is_empty()
    }

    /// Forwards a payload-free signal to the hub under `event_name`.
    ///
    /// The typical case: `clicked`, `dismissed` — the event carries the fact that it
    /// happened, and the name carries the rest.
    pub fn forward_unit(&mut self, event_name: &str, signal: &GenericSignal) {
        let Some(hub) = self.hub.clone() else {
            return;
        };
        // The slot outlives this call, so it must own the name rather than borrow it.
        let name = alloc::string::String::from(event_name);
        // Borrowed-payload slot: forwarding only reads the event, so it does not need an `Arc`.
        let handle = signal.connect(move || hub.emit(&name));
        let probe = signal.clone();
        self.forwards.push(Forwarded {
            source: ForwardSource::Unit(signal.clone()),
            handle,
            event_name: alloc::string::String::from(event_name),
            signal_identity: signal.identity(),
            is_connected: alloc::boxed::Box::new(move || probe.is_connected(handle)),
        });
        // Every successful forward records the history, not just `wire_one`. Without
        // this, a binder used only through the public manual entry points
        // (`forward_unit`, and `forward_widget_events` which calls it) left
        // `wired_once == false`, so `unwired_events_for` answered `None` — reporting a
        // real wire as "not wired yet" — and `event_is_wired` could disagree with the
        // See `unwired_events_for`'s contract (BLUE-issue E-07).
        self.wired_once = true;
    }

    /// Wires **every** event a mounted control publishes, in one call.
    ///
    /// # Why this is the entry point a designer needs
    ///
    /// A designer's wires are decided at run time: the user drew a line from `value_changed`, and
    /// the program learns which name that was when the project is loaded. So the host cannot be
    /// asked to write `forward_unit("clicked", ..)` / `forward_mapped("value_changed", ..)` per
    /// control — those lines would have to be generated for wires that do not exist yet, which is
    /// exactly the host work rule #98 rules out.
    ///
    /// This walks the control's *published* events instead, asking the control for each one's signal
    /// through [`Widget::event_signal_dyn`], and subscribes to all of them. A converted control
    /// therefore needs **one** line at its mount site, and every name its capability offers in the
    /// panel **is** wired.
    ///
    /// # What happens to the payload
    ///
    /// The hub carries names, not values, so the slot forwards the name and drops the value — the
    /// same loss [`Self::forward_unit`] makes, stated here rather than left implicit. The
    /// **name-addressed** channel is deliberately value-free; a consumer that needs the value takes
    /// the payload-bearing channel instead (`crate::json::bind_published_event`, whose handler
    /// receives the emitted [`CapabilityValue`](crate::widget::capability::CapabilityValue) in
    /// [`crate::json::EventHandlerContext::payload`]). Stating which channel carries the value — and
    /// which does not — is what stops a caller assuming a value it will never receive.
    ///
    /// # Returns
    ///
    /// The number of events wired. A control that has not been converted yet reports `0`, so a
    /// caller can see that it contributed nothing instead of assuming it did.
    ///
    /// # Relationship to [`Self::forward_widget_events`]
    ///
    /// That method is the earlier, weaker version: it wires `clicked` and nothing else, because when
    /// it was written a control had no way to name its other signals. This one supersedes it for a
    /// call that is choosing between the two; the narrower method remains so an existing caller
    /// keeps working.
    ///
    /// [`Widget::event_signal_dyn`]: crate::widget::Widget::event_signal_dyn
    pub fn forward_all<W>(&mut self, widget: &W) -> usize
    where
        W: crate::widget::Widget,
    {
        // A stripped profile compiles the capability table out, so there is no published name list
        // to walk. `0` is the honest answer: the method reports how many events it wired.
        #[cfg(full_widgets)]
        {
            self.forward_all_with(crate::widget::capability::WidgetFactory::shared(), widget)
        }
        #[cfg(not(full_widgets))]
        {
            let _ = widget;
            0
        }
    }

    /// [`Self::forward_all`] against a specific factory.
    ///
    /// # Why this exists
    ///
    /// The shared factory is built once and then frozen. A host that installs a suite into its
    /// **own** factory (`WidgetFactory::new_with_extensions`) never puts those names into the
    /// shared one, so `forward_all` cannot see their capability rows and reports `0` wired. This
    /// variant answers from the factory the caller actually used. The shared-factory form now
    /// delegates here, so the two cannot disagree about how a name is resolved.
    #[cfg(full_widgets)]
    pub fn forward_all_with<W>(
        &mut self,
        factory: &crate::widget::capability::WidgetFactory,
        widget: &W,
    ) -> usize
    where
        W: crate::widget::Widget,
    {
        let Some(capability) = factory.capability_for_kind_instance(widget) else {
            return 0;
        };
        let mut wired = 0usize;
        for schema in capability.events {
            // A control that publishes a name it cannot resolve would otherwise be wired
            // silently short. Treating it as zero keeps the return value honest, and
            // `tools/check_event_signal_dyn.sh` fails the build-time counterpart of this case.
            if self.wire_one(widget, schema.name) {
                wired += 1;
            }
        }
        wired
    }

    /// How many of `widget`'s published events have **no** live subscription from this binder.
    ///
    /// `None` when this binder holds no subscription at all, which is a different answer from
    /// `Some(0)` — "not wired yet" and "fully wired" must not look alike.
    ///
    /// This is the query BLUE19 #97 requires: `connect_event` returning `Ok` proves only that a
    /// name is valid, so without this a host cannot tell "this wire is live" from "this wire was
    /// accepted and will never fire".
    ///
    /// # Why this walks the capability instead of reading a recorded count
    ///
    /// The answer is derived from the subscriptions the binder actually holds *now*, one published
    /// name at a time, through [`Self::event_is_wired`]. That makes it instance-independent, deduped
    /// by event name, and truthful after [`Self::unbind_all`]: an event whose wire was removed
    /// counts as unwired again, and a brand-new instance of a kind never inherits a sibling's
    /// history. A recorded ledger could not do any of those — it was process-wide, never decreased
    /// on unbind, and conflated repeated connections of one name with other names.
    ///
    /// # Shape (W-05)
    ///
    /// This is the **count** convenience over [`Self::unwired_event_names_for`], the binder's
    /// form of [`crate::signal::unwired_events`]. The two used to be different shapes with no
    /// name-shaped binder query at all (`Option<usize>` here versus `Option<Vec<&str>>` in the
    /// free function), so a caller that wanted the names of *this binder's* unwired events had to
    /// re-implement the walk. Both now come from one implementation, so their answers always
    /// agree: this one is `.len()` of the names query.
    #[cfg(full_widgets)]
    pub fn unwired_events_for<W>(&self, widget: &W) -> Option<usize>
    where
        W: crate::widget::Widget,
    {
        self.unwired_event_names_for(widget).map(|names| names.len())
    }

    /// [`Self::unwired_events_for`] against a specific factory.
    ///
    /// See [`Self::forward_all_with`]: a suite installed into a host-owned factory is invisible to
    /// the shared table, so the count convenience needs the same factory-aware form.
    #[cfg(full_widgets)]
    pub fn unwired_events_for_with<W>(
        &self,
        factory: &crate::widget::capability::WidgetFactory,
        widget: &W,
    ) -> Option<usize>
    where
        W: crate::widget::Widget,
    {
        self.unwired_event_names_for_with(factory, widget).map(|names| names.len())
    }

    /// The stripped-profile form, which has no capability table to have wired against.
    #[cfg(not(full_widgets))]
    pub fn unwired_events_for<W>(&self, _widget: &W) -> Option<usize>
    where
        W: crate::widget::Widget,
    {
        None
    }

    /// The names of `widget`'s published events with **no** live subscription from this binder.
    ///
    /// Same result shape as [`crate::signal::unwired_events`] — `None` when there is nothing to
    /// ask about, `Some(names)` otherwise — so the two queries can be compared and used
    /// interchangeably (W-05). The free function answers for a mounted id and *any* subscriber;
    /// this answers for one binder and one live `&widget`.
    ///
    /// `None` when this binder has never wired anything or is detached, for the same reason
    /// [`Self::unwired_events_for`] documents: "not wired yet" must not look like "everything is
    /// wired". `Some(empty)` means every published name is wired by this binder.
    #[cfg(full_widgets)]
    pub fn unwired_event_names_for<W>(&self, widget: &W) -> Option<alloc::vec::Vec<&'static str>>
    where
        W: crate::widget::Widget,
    {
        self.unwired_event_names_for_with(
            crate::widget::capability::WidgetFactory::shared(),
            widget,
        )
    }

    /// [`Self::unwired_event_names_for`] against a specific factory.
    ///
    /// The names form of [`Self::forward_all_with`]: a factory that owns the suite's capability
    /// rows is the one that can answer which of them this binder left unwired.
    #[cfg(full_widgets)]
    pub fn unwired_event_names_for_with<W>(
        &self,
        factory: &crate::widget::capability::WidgetFactory,
        widget: &W,
    ) -> Option<alloc::vec::Vec<&'static str>>
    where
        W: crate::widget::Widget,
    {
        // "Never wired" and "not a control with events" both mean there is no answer. A **detached**
        // binder has nowhere to wire, so it has nothing live to report either.
        if !self.wired_once || self.hub.is_none() {
            return None;
        }
        let capability = factory.capability_for_kind_instance(widget)?;
        Some(
            capability
                .events
                .iter()
                .filter(|schema| !self.event_is_wired(widget, schema.name))
                .map(|schema| schema.name)
                .collect(),
        )
    }

    /// The stripped-profile form, which has no capability table to have wired against.
    #[cfg(not(full_widgets))]
    pub fn unwired_event_names_for<W>(&self, _widget: &W) -> Option<alloc::vec::Vec<&'static str>>
    where
        W: crate::widget::Widget,
    {
        None
    }

    /// Wires one published event of `widget`, reporting whether it was wired.
    ///
    /// The single-event form of [`Self::forward_all`], for a caller that wants to skip a name (a
    /// designer with one hand-made exception) or to check a name without wiring the rest.
    pub fn forward_one<W>(&mut self, widget: &W, event_name: &str) -> bool
    where
        W: crate::widget::Widget,
    {
        self.wire_one(widget, event_name)
    }

    /// The shared body of [`Self::forward_all`] and [`Self::forward_one`].
    ///
    /// Keeping the two entry points on one implementation is what stops the single-event form from
    /// drifting from the all-events form: a fix to how a name is resolved is a fix to both.
    fn wire_one<W>(&mut self, widget: &W, event_name: &str) -> bool
    where
        W: crate::widget::Widget,
    {
        let Some(reference) = widget.event_signal_dyn(event_name) else {
            return false;
        };
        // The reference must *declare* the name it was asked for.
        //
        // Without this, the declared name was write-only: `event_signal_dyn` could resolve
        // `"clicked"` to a reference built over `self.value_changed` and `wire_one` would subscribe
        // to that signal anyway, reporting success. The hub name came from the argument rather than
        // the reference, so the mismatch was invisible — a subscriber to `"clicked"` would be
        // attached to an event the control never fires under that name, which is precisely the
        // silent "valid but inert" failure rule #97 exists to rule out. `EventSignalRef::name`
        // existed solely for this check and, before it, had no reader anywhere in the crate.
        if reference.name() != event_name {
            return false;
        }
        let Some(hub) = self.hub.clone() else {
            // A detached binder registers nothing; it is documented as a no-op, and reporting
            // `true` here would claim a wire that no slot backs.
            return false;
        };
        // From here on this binder has wired, so `unwired_events_for` switches from "no answer" to a
        // live count that survives a later `unbind_all` (BLUE-issue E-07).
        // The slot owns the name because it outlives this call. It is the reference's own name, so
        // the name a caller subscribes to and the name the slot emits cannot drift apart.
        let name = alloc::string::String::from(reference.name());
        let handle = reference.subscribe(alloc::boxed::Box::new(move |_value| hub.emit(&name)));

        // Resolve the signal once more to capture a *live-ness* probe for exactly this handle.
        //
        // `EventSignalRef` is not `Clone` (its closures are not) and its `is_connected` is per-call,
        // so the probe resolves the reference a second time — cheap, and the same shape the
        // disconnect closure below already uses.
        let probe = widget.event_signal_dyn(event_name);
        let is_connected: alloc::boxed::Box<dyn Fn() -> bool + Send + Sync> =
            alloc::boxed::Box::new(move || {
                probe.as_ref().is_some_and(|reference| reference.is_connected(handle))
            });

        // `EventSignalRef` is not `Clone` (its closures are not), so the disconnect closure resolves
        // the signal a second time from the widget. That lookup is cheap and — unlike making the
        // type cloneable — cannot leave two copies of a slot count that disagree.
        let source = widget.event_signal_dyn(event_name);
        self.forwards.push(Forwarded {
            source: ForwardSource::Erased(alloc::boxed::Box::new(move |handle| {
                // The boolean is discarded because `ForwardSource::disconnect` reports nothing; it
                // is here so the closure's return type matches the shared alias.
                let _ = source.as_ref().is_some_and(|reference| reference.disconnect(handle));
            })),
            handle,
            // `reference.name()` is `&'static str` (the capability table is a `static`), so the
            // stored name is the canonical spelling rather than the caller's.
            event_name: alloc::string::String::from(reference.name()),
            signal_identity: reference.identity(),
            is_connected,
        });
        self.wired_once = true;
        true
    }

    /// Reports whether any subscriber reaches `widget`'s `event_name`.
    ///
    /// # Why this is the query rule #97 requires
    ///
    /// `WidgetFactory::connect_event` returns `Ok` for a published name whether or not anything was
    /// ever wired to it: "is this name valid?" and "is something emitting it?" are different
    /// questions. Until this method existed, the difference was **unaskable**, which made
    /// "subscribed successfully but never called" a silent failure with no way to detect it.
    ///
    /// # Why it asks about *this binder's* handle, not the signal's slot count
    ///
    /// `slot_count() > 0` only proves *someone* observes the signal. A direct observer attached
    /// elsewhere — or a subscription pointing at a **different** hub — drives the count above zero
    /// while no wire from *this* binder reaches the hub the caller cares about. Because the binder
    /// keeps the handle of every slot it registered, the honest query is "is *my* subscription to
    /// this widget still live?", which is what this now answers by checking the stored handles.
    /// A name this binder never wired (or whose wire was later removed) reports `false` even when
    /// the signal has other observers.
    ///
    /// # Why the signal identity is compared too
    ///
    /// A forward is stored together with the identity of the signal it subscribed to
    /// ([`EventSignalRef::identity`]). This method resolves `widget`'s own signal for `event_name`
    /// and requires that identity to match before reporting wired. Comparing the published name
    /// alone made two sibling instances of one kind indistinguishable: wiring `A` left a forward
    /// named `clicked`, so a never-wired `B` answered `true` because *a* `clicked` forward existed
    /// (BLUE-issue E-15). The identity makes this a per-instance answer, so a real broadcast can no
    /// longer make an unrelated instance claim its own wire.
    ///
    /// [`EventSignalRef::identity`]: crate::signal::EventSignalRef::identity
    pub fn event_is_wired<W>(&self, widget: &W, event_name: &str) -> bool
    where
        W: crate::widget::Widget,
    {
        // A reference that answers to another name is not a wire to *this* name — the same
        // declared-name check `wire_one` makes, for the same reason.
        let Some(reference) = widget.event_signal_dyn(event_name) else {
            return false;
        };
        if reference.name() != event_name {
            return false;
        }
        // Any slot this binder registered on the *same signal* of *this* control, still connected,
        // is a live wire. The stored handle is what makes this "this binder's wire" rather than
        // "some observer"; the identity is what makes it about *this* control's signal rather than
        // a same-named event on a sibling.
        let identity = reference.identity();
        self.forwards.iter().any(|forwarded| {
            forwarded.event_name == event_name
                && forwarded.signal_identity == identity
                && (forwarded.is_connected)()
        })
    }

    /// Wires every published event a mounted widget can actually emit.
    ///
    /// # Why this exists
    ///
    /// [`WidgetFactory::connect_event`](crate::widget::capability::WidgetFactory::connect_event)
    /// validates a name against the capability table and registers a slot. It cannot
    /// check that anything emits that name, because a control's typed signals and the
    /// hub's names are separate worlds until a binder joins them. A host that only
    /// called `connect_event` therefore got a subscriber that was never invoked.
    ///
    /// This is that join, in one call: it connects the widget's own `clicked` signal
    /// to the hub under the names the widget's capability publishes, and owns the
    /// subscriptions so they are released with the binder.
    ///
    /// # Which names it wires
    ///
    /// Only the names backed by a signal **every** `Widget` has — the base
    /// `clicked` signal. A control's other events (`value_changed`, `toggled`, …) are
    /// typed `Signal1<T>` and live on the concrete type, so bridging them needs a
    /// payload decision this helper cannot make generically; use [`Self::forward_mapped`]
    /// at the control's own construction site for those. Returning the number wired
    /// lets a caller see that a widget contributed nothing rather than assuming it did.
    ///
    /// # Usage
    ///
    /// Call once per mounted widget, right after it is registered:
    ///
    /// ```no_run
    /// # use std::sync::Arc;
    /// # use rust_widgets::core::Rect;
    /// # use rust_widgets::signal::{CustomSignalHub, EventSignalBinder};
    /// # use rust_widgets::widget::Button;
    /// # let hub = Arc::new(CustomSignalHub::new());
    /// # let widget = Box::new(Button::new("Save".to_string(), Rect::new(0, 0, 100, 24)));
    /// let mut binder = EventSignalBinder::new(hub);
    /// binder.forward_widget_events(widget.as_ref());
    /// ```
    pub fn forward_widget_events<W>(&mut self, widget: &W) -> usize
    where
        W: crate::widget::Widget,
    {
        // The capability registry is compiled out of a stripped profile, so there is no
        // published name list to consult there. Returning `0` is the honest answer: the
        // helper is documented as reporting how many events it wired.
        #[cfg(full_widgets)]
        {
            // `shared()` rather than a fresh table: this is a public forwarding entry point
            // called by hosts, and rebuilding the ~190-entry registry here made every call
            // pay the full registration cost. The table is immutable once built, so the
            // shared instance answers identically.
            let factory = crate::widget::capability::WidgetFactory::shared();
            let Some(capability) = factory.capability_for_kind_instance(widget) else {
                return 0;
            };
            if !capability.events.iter().any(|schema| schema.name == "clicked") {
                return 0;
            }
            // `clicked_signal` is a `Widget` trait method with a default body that reads
            // the base signal, so it is available on every control without naming the
            // concrete type.
            self.forward_unit("clicked", widget.clicked_signal());
            1
        }
        #[cfg(not(full_widgets))]
        {
            let _ = widget;
            0
        }
    }

    /// Forwards a signal whose payload the hub cannot carry, running `observe` first.
    ///
    /// # Why the payload needs an explicit destination
    ///
    /// `CustomSignalHub::emit(name)` is untyped, so a `Signal1<T>` payload has nowhere to
    /// go. Silently dropping it would make the bridge lossy in a way the caller cannot
    /// see; requiring `observe` makes the loss explicit and hands over the value in the
    /// same call. A caller with no use for it passes `|_| {}` and has *said* so, rather
    /// than having it decided for them.
    pub fn forward_mapped<T, F>(&mut self, event_name: &str, signal: &Signal1<T>, mut observe: F)
    where
        T: Clone + Send + 'static,
        F: FnMut(&T) + Send + Sync + 'static,
    {
        let Some(hub) = self.hub.clone() else {
            return;
        };
        let name = alloc::string::String::from(event_name);
        // Borrowed-payload slot: `observe` takes `&T` and the hub only needs the event name, so
        // the forward costs no `Arc` allocation per emit.
        let handle = signal.connect_ref(move |value: &T| {
            observe(value);
            hub.emit(&name);
        });
        // `Signal<T>` is generic, so its disconnect cannot be stored type-erased the way
        // `GenericSignal`'s can — the closure is built here, while `T` is still known.
        let source = signal.clone();
        let probe = signal.clone();
        self.forwards.push(Forwarded {
            source: ForwardSource::Typed(Box::new(move |handle| {
                source.disconnect(handle);
            })),
            handle,
            event_name: alloc::string::String::from(event_name),
            signal_identity: signal.identity(),
            is_connected: alloc::boxed::Box::new(move || probe.is_connected(handle)),
        });
        // Every successful forward records the history (see `forward_unit`): without it a
        // binder used only through `forward_mapped` reported `None` from
        // `unwired_events_for`, i.e. "not wired", for a real wire (BLUE-issue N-S-31).
        self.wired_once = true;
    }

    /// Removes every subscription this binder registered, leaving the binder reusable.
    ///
    /// Safe to call more than once. The hub is retained, so a later `forward_*` attaches
    /// again — which is what a control that rebuilds its internals needs.
    ///
    /// # Why the *source* signal is remembered, not the hub
    ///
    /// The handle `forward_*` returns belongs to the **control's** signal. An earlier
    /// revision called `hub.disconnect(name, handle)` and therefore disconnected nothing:
    /// the handle is not a key in the hub, the call returned `false`, and every forwarded
    /// slot leaked — a rebuilt control would accumulate one live subscriber per rebuild.
    /// `dropping_the_binder_unsubscribes` caught it, and the fix is to hold the signal the
    /// handle came from.
    pub fn unbind_all(&mut self) {
        for entry in core::mem::take(&mut self.forwards) {
            entry.source.disconnect(entry.handle);
        }
    }
}

/// The unified runtime wiring query: is `event_name` wired on the control at `widget_id`?
///
/// # Why this entry point exists (W-03, principle #97)
///
/// Three narrower answers existed and none of them answered this question:
///
/// * [`EventSignalBinder::unwired_events_for`] needs a live `&widget` and is scoped to **one
///   binder's** subscriptions;
/// * [`crate::app::unwired_binding_count`] is a process counter of refusals — it says *how many*
///   bindings were left unwired, never *which*;
/// * [`EventSignalRef::slot_count`](crate::signal::EventSignalRef::slot_count) answers for one
///   resolved signal, but there was no id-and-name lookup that resolved it.
///
/// This function is that lookup. Its fact source is the control's own
/// [`EventSignalRef`](crate::signal::EventSignalRef): the reference reports the live subscriber
/// count of the signal it was built over, so "wired" here means "at least one subscriber
/// currently reaches this control's event". It is deliberately the *widget-level* view — a host
/// that needs "is **my binder's** wire live?" keeps using
/// [`EventSignalBinder::event_is_wired`], and a host asking "what did my program leave unwired?"
/// keeps using the refusal counter. All three now agree on the same underlying storage instead of
/// each maintaining a ledger.
///
/// # Stripped profiles
///
/// `event_signal_dyn` resolves nothing when the capability table is compiled out, so the answer
/// is the single honest value `false` — documented here rather than silently reporting a wire.
pub fn is_wired(widget_id: crate::core::ObjectId, event_name: &str) -> bool {
    #[cfg(full_widgets)]
    {
        crate::widget::runtime::read_widget(widget_id, |widget| {
            reference_is_wired(widget, event_name)
        })
        .unwrap_or(false)
    }
    #[cfg(not(full_widgets))]
    {
        let _ = (widget_id, event_name);
        false
    }
}

/// The companion query: every published event of `widget_id` with no live subscriber.
///
/// `None` when the id is not a mounted control (or the capability table is compiled out), which
/// is a different answer from `Some(empty)` — "there is nothing to ask about" versus "everything
/// is wired". The names come from the control's capability, so the list is the published set and
/// not the set some host happened to subscribe to.
#[cfg(full_widgets)]
pub fn unwired_events(widget_id: crate::core::ObjectId) -> Option<alloc::vec::Vec<&'static str>> {
    crate::widget::runtime::read_widget(widget_id, |widget| {
        let factory = crate::widget::capability::WidgetFactory::shared();
        let capability = factory.capability_for_kind_instance(widget)?;
        let mut unwired = alloc::vec::Vec::new();
        for schema in capability.events {
            if !reference_is_wired(widget, schema.name) {
                unwired.push(schema.name);
            }
        }
        Some(unwired)
    })
    .flatten()
}

/// The stripped-profile form of [`unwired_events`]: there is no published set to walk.
#[cfg(not(full_widgets))]
pub fn unwired_events(widget_id: crate::core::ObjectId) -> Option<alloc::vec::Vec<&'static str>> {
    let _ = widget_id;
    None
}

/// The declared payload contract of one published event (principle #95, W-06).
///
/// # Why a payload *kind* and not just a name
///
/// A hub name says nothing about the value the event carries. This is the event-side
/// counterpart of a capability's `PropertyValueKind`: a host (or a designer) can tell
/// "this name is a bare notification" from "this name reports one number" **before** wiring,
/// which is what lets it choose the value-carrying channel for the second case instead of
/// discovering the loss after the fact.
///
/// # One source of truth
///
/// The values are read from the control's capability ([`EventSchema::payload`] and
/// [`EventSchema::shape`]), the table `tools/derive_event_payloads.py` derives from the real
/// signal declarations. This type is a query-side *view* of that table, not a second declaration
/// of it, so a rename or a payload change cannot make the two disagree.
///
/// [`EventSchema::payload`]: crate::widget::capability::EventSchema::payload
/// [`EventSchema::shape`]: crate::widget::capability::EventSchema::shape
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventPayloadKind {
    /// The event carries no value (`clicked`, `dismissed`).
    Unit,
    /// Exactly one value of the named kind (`value_changed` → `Int`).
    Scalar(crate::widget::capability::PropertyValueKind),
    /// Zero or one value of the named kind (`Option<T>`); absent is the null case.
    OptionalScalar(crate::widget::capability::PropertyValueKind),
    /// A variable-length list of the named kind (`Vec<T>`); an empty list is a real value.
    List(crate::widget::capability::PropertyValueKind),
    /// A fixed-size tuple of the named kind; the shape names the arity.
    Tuple(
        crate::widget::capability::PropertyValueKind,
        crate::widget::capability::EventPayloadShape,
    ),
    /// An optional pair of the named kind (`Option<(T, T)>`).
    OptionalTuple2(crate::widget::capability::PropertyValueKind),
    /// More than one kind in one payload; the named kind is how the whole value travels.
    Mixed(crate::widget::capability::PropertyValueKind),
}

impl EventPayloadKind {
    /// The kind declared by `schema`, or [`Self::Unit`] when it declares no payload.
    pub fn from_schema(schema: &crate::widget::capability::EventSchema) -> Self {
        use crate::widget::capability::EventPayloadShape;
        // `None` payload is the honest spelling of the payload-free majority.
        let Some(kind) = schema.payload else {
            return Self::Unit;
        };
        // A payload with no declared shape is a declaration gap; report the kind it does declare
        // rather than inventing an arrangement for it.
        let Some(shape) = schema.shape else {
            return Self::Scalar(kind);
        };
        match shape {
            EventPayloadShape::Scalar => Self::Scalar(kind),
            EventPayloadShape::OptionalScalar => Self::OptionalScalar(kind),
            EventPayloadShape::ListScalar => Self::List(kind),
            shape @ (EventPayloadShape::Tuple2
            | EventPayloadShape::Tuple3
            | EventPayloadShape::Tuple4) => Self::Tuple(kind, shape),
            EventPayloadShape::OptionalTuple2 => Self::OptionalTuple2(kind),
            EventPayloadShape::Mixed => Self::Mixed(kind),
        }
    }

    /// Whether the event carries no value at all.
    pub fn is_payload_free(&self) -> bool {
        matches!(self, Self::Unit)
    }

    /// The declared value kind, or `None` for a payload-free event.
    pub fn value_kind(&self) -> Option<crate::widget::capability::PropertyValueKind> {
        match self {
            Self::Unit => None,
            Self::Scalar(kind)
            | Self::OptionalScalar(kind)
            | Self::List(kind)
            | Self::Tuple(kind, _)
            | Self::OptionalTuple2(kind)
            | Self::Mixed(kind) => Some(*kind),
        }
    }
}

/// The declared payload kind of `event_name` on the mounted control at `widget_id` (W-06).
///
/// `None` means the id is not a mounted control, the capability table is compiled out, or the
/// control does not publish that name — the same absent answer [`unwired_events`] uses, so a
/// caller can tell "no declaration" from "declared unit".
pub fn payload_kind(
    widget_id: crate::core::ObjectId,
    event_name: &str,
) -> Option<EventPayloadKind> {
    #[cfg(full_widgets)]
    {
        crate::widget::runtime::read_widget(widget_id, |widget| {
            let factory = crate::widget::capability::WidgetFactory::shared();
            let capability = factory.capability_for_kind_instance(widget)?;
            capability
                .events
                .iter()
                .find(|schema| schema.name == event_name)
                .map(EventPayloadKind::from_schema)
        })
        .flatten()
    }
    #[cfg(not(full_widgets))]
    {
        let _ = (widget_id, event_name);
        None
    }
}

/// Every published event of `widget_id` with its declared payload kind (W-06).
///
/// The declaration surface a host reads before wiring: the names are the capability's own, so
/// this is the same set `forward_all` walks, each paired with the type it carries. `None` when
/// there is nothing to ask about (no such mounted control, or the table is compiled out).
pub fn payload_kinds(
    widget_id: crate::core::ObjectId,
) -> Option<alloc::vec::Vec<(&'static str, EventPayloadKind)>> {
    #[cfg(full_widgets)]
    {
        crate::widget::runtime::read_widget(widget_id, |widget| {
            let factory = crate::widget::capability::WidgetFactory::shared();
            let capability = factory.capability_for_kind_instance(widget)?;
            Some(
                capability
                    .events
                    .iter()
                    .map(|schema| (schema.name, EventPayloadKind::from_schema(schema)))
                    .collect(),
            )
        })
        .flatten()
    }
    #[cfg(not(full_widgets))]
    {
        let _ = widget_id;
        None
    }
}

/// Resolves `event_name` on `widget` through the one lookup every wiring query uses.
///
/// A control that overrides [`Widget::event_signal_dyn`] answers only for the names it declares.
/// The two base focus events are published for **every** control
/// (`BaseWidget::PUBLISHED_EVENTS`), so the base is asked directly before reporting "not
/// published" — otherwise a focus observer installed through `WidgetHandle::on_focus_gained`
/// would be invisible on exactly the kinds that enumerate their own arms.
///
/// The resolved reference must also declare the requested name: an arm that answers with a
/// signal built under another name is not a wire to *this* name.
///
/// [`is_wired`], [`subscriber_count`] and [`subscription_counts`] all resolve through here, so the
/// same `(widget, event)` cannot answer differently depending on which query asked (W6-26).
///
/// [`Widget::event_signal_dyn`]: crate::widget::Widget::event_signal_dyn
#[cfg(full_widgets)]
fn resolve_signal(
    widget: &dyn crate::widget::Widget,
    event_name: &str,
) -> Option<crate::signal::EventSignalRef> {
    widget
        .event_signal_dyn(event_name)
        .or_else(|| widget.base_event_signal(event_name))
        .filter(|reference| reference.name() == event_name)
}

/// Resolves `event_name` on `widget` and requires that the reference declares that name.
///
/// The declared-name check is the same one `wire_one` makes: a reference that answers to another
/// name is not a wire to *this* name.
#[cfg(full_widgets)]
fn reference_is_wired(widget: &dyn crate::widget::Widget, event_name: &str) -> bool {
    resolve_signal(widget, event_name).is_some_and(|reference| reference.slot_count() > 0)
}

/// Live subscriber count for one published event of the control at `widget_id`.
///
/// # Why this exists (RW-45)
///
/// [`is_wired`] answers "is anything listening?". A designer's Inspector also needs the number —
/// "this control has N signal wires" — and that fact already lives on the control's own signal
/// (`EventSignalRef::slot_count`). A separate registry would be a second copy that can disagree;
/// this function reads the source.
///
/// `None` means the id is not mounted, the name is not published, or the capability table is
/// compiled out. `Some(0)` means the event is published and currently has no subscriber.
///
/// Resolution is [`resolve_signal`], the same helper [`is_wired`] and [`subscription_counts`] use,
/// so all three answer the same fact for one `(widget, event)` pair.
pub fn subscriber_count(widget_id: crate::core::ObjectId, event_name: &str) -> Option<usize> {
    #[cfg(full_widgets)]
    {
        crate::widget::runtime::read_widget(widget_id, |widget| {
            resolve_signal(widget, event_name).map(|reference| reference.slot_count())
        })
        .flatten()
    }
    #[cfg(not(full_widgets))]
    {
        let _ = (widget_id, event_name);
        None
    }
}

/// Every published event of the control at `widget_id`, paired with its live subscriber count.
///
/// This is the whole-control form of [`subscriber_count`]: one capability walk plus the two base
/// focus events every control inherits, one answer per published event, with zero for names
/// nothing has subscribed to. `None` has the same meaning as [`subscriber_count`] returning
/// `None`.
#[cfg(full_widgets)]
pub fn subscription_counts(
    widget_id: crate::core::ObjectId,
) -> Option<alloc::vec::Vec<(&'static str, usize)>> {
    crate::widget::runtime::read_widget(widget_id, |widget| {
        let factory = crate::widget::capability::WidgetFactory::shared();
        let capability = factory.capability_for_kind_instance(widget)?;
        let mut counts: alloc::vec::Vec<(&'static str, usize)> = capability
            .events
            .iter()
            .map(|schema| {
                let count = resolve_signal(widget, schema.name)
                    .map_or(0, |reference| reference.slot_count());
                (schema.name, count)
            })
            .collect();
        // Base focus events have no per-kind row, so walking `capability.events` alone omitted
        // them and made this query disagree with `subscriber_count` for the same name.
        for &name in crate::widget::BaseWidget::PUBLISHED_EVENTS {
            if capability.events.iter().any(|schema| schema.name == name) {
                continue;
            }
            let count = resolve_signal(widget, name).map_or(0, |reference| reference.slot_count());
            counts.push((name, count));
        }
        Some(counts)
    })
    .flatten()
}

/// The stripped-profile form, which has no capability table to enumerate.
#[cfg(not(full_widgets))]
pub fn subscription_counts(
    _widget_id: crate::core::ObjectId,
) -> Option<alloc::vec::Vec<(&'static str, usize)>> {
    None
}

/// How to remove a forwarded slot, captured beside the handle it removes.
///
/// Two variants because `GenericSignal` is a concrete type while `Signal1<T>` is generic:
/// the typed case stores a disconnect closure rather than the signal, erasing `T` at the
/// one point where it is still known.
enum ForwardSource {
    /// A payload-free signal, kept directly.
    Unit(GenericSignal),
    /// A payload-carrying signal, erased to a disconnect closure.
    Typed(Box<dyn Fn(ConnectionHandle) + Send>),
    /// A signal resolved by name, erased by the control itself.
    ///
    /// Separate from `Typed` because the handle does not come from a signal this module can name:
    /// it came from `EventSignalRef`, whose whole purpose is to hide which concrete signal it is.
    Erased(Box<dyn Fn(ConnectionHandle) + Send>),
}

impl ForwardSource {
    fn disconnect(&self, handle: ConnectionHandle) {
        match self {
            Self::Unit(signal) => {
                signal.disconnect(handle);
            }
            Self::Typed(disconnect) => disconnect(handle),
            Self::Erased(disconnect) => disconnect(handle),
        }
    }
}

/// One forwarded event: the signal it came from and the handle that removes it.
struct Forwarded {
    source: ForwardSource,
    handle: ConnectionHandle,
    /// The published event name this subscription was made for.
    ///
    /// Kept so [`EventSignalBinder::event_is_wired`] can answer about the *named* event: without it
    /// a binder that wired only `clicked` would report every other published name as wired too,
    /// because it could only see "some handle of mine is connected".
    event_name: alloc::string::String,
    /// Identity of the signal this forward was subscribed to.
    ///
    /// Kept so a query can require that the wired signal **is** the one the queried control
    /// resolves, rather than only that a forward exists under the same name. Without it, wiring
    /// `A` made a never-wired sibling `B` of the same kind report itself wired, because the query
    /// compared the name alone (BLUE-issue E-15). See [`crate::signal::Signal::identity`].
    signal_identity: usize,
    /// Whether this specific subscription is still live on the widget's own signal.
    ///
    /// Kept beside the handle so [`EventSignalBinder::event_is_wired`] can ask about **this**
    /// binder's wire rather than about whether *anyone* observes the signal. Erased because the
    /// concrete signal type is not nameable here.
    is_connected: Box<dyn Fn() -> bool + Send + Sync>,
}

impl core::fmt::Debug for EventSignalBinder {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The handles are opaque and the hub is shared state; reporting the shape is what
        // a caller reading a log line can act on.
        f.debug_struct("EventSignalBinder")
            .field("attached", &self.is_attached())
            .field("subscriptions", &self.forwards.len())
            .finish()
    }
}

impl Drop for EventSignalBinder {
    fn drop(&mut self) {
        // A binder that outlives its control must not leave slots pointing into it.
        self.unbind_all();
    }
}

#[cfg(all(test, full_widgets))]
mod tests {
    use super::EventSignalBinder;
    use crate::core::Rect;

    /// W-03: the unified query answers by `(widget id, event name)` and agrees with the live
    /// subscription, unlike the three narrower views it replaces.
    #[test]
    fn the_unified_wiring_query_answers_by_widget_id_and_event_name() {
        use crate::signal::{is_wired, unwired_events};

        let id = crate::widget::runtime::register(alloc::boxed::Box::new(
            crate::widget::base_widgets::button::Button::new(
                "probe".to_string(),
                Rect::new(0, 0, 80, 24),
            ),
        ))
        .expect("a button mounts");

        assert!(!is_wired(id, "clicked"), "nothing is subscribed yet");
        assert!(
            unwired_events(id).expect("a mounted button has a published set").contains(&"clicked"),
            "the companion query lists the unwired name"
        );

        let reference =
            crate::widget::runtime::read_widget(id, |widget| widget.event_signal_dyn("clicked"))
                .flatten()
                .expect("a button publishes `clicked`");
        let handle = reference.subscribe(alloc::boxed::Box::new(|_| {}));

        assert!(is_wired(id, "clicked"));
        assert!(!unwired_events(id).expect("mounted").contains(&"clicked"));
        assert!(!is_wired(id, "not_a_published_event"), "an unknown name is not a wire");

        reference.disconnect(handle);
        assert!(!is_wired(id, "clicked"), "a removed subscriber unwires the event again");
        crate::widget::runtime::unregister(id);
    }

    /// RW-45: the subscriber count is a live per-control/per-event fact.
    #[test]
    fn the_subscriber_count_answers_per_control_and_event() {
        use crate::signal::{subscriber_count, subscription_counts};

        let id = crate::widget::runtime::register(alloc::boxed::Box::new(
            crate::widget::base_widgets::button::Button::new(
                "counted".to_string(),
                Rect::new(0, 0, 80, 24),
            ),
        ))
        .expect("a button mounts");

        let reference =
            crate::widget::runtime::read_widget(id, |widget| widget.event_signal_dyn("clicked"))
                .flatten()
                .expect("a button publishes `clicked`");
        let first = reference.subscribe(alloc::boxed::Box::new(|_| {}));
        let second = reference.subscribe(alloc::boxed::Box::new(|_| {}));

        assert_eq!(subscriber_count(id, "clicked"), Some(2));
        let counts = subscription_counts(id).expect("a mounted button has a published set");
        assert_eq!(
            counts.iter().find(|(name, _)| *name == "clicked").map(|(_, count)| *count),
            Some(2)
        );
        assert_eq!(subscriber_count(id, "not_a_published_event"), None);

        reference.disconnect(first);
        reference.disconnect(second);
        assert_eq!(subscriber_count(id, "clicked"), Some(0), "published but unwired is zero");
        crate::widget::runtime::unregister(id);
    }

    /// W6-26: the three wiring queries resolve one `(widget, event)` pair through the same lookup.
    ///
    /// `subscriber_count` used to fall back to `base_event_signal` while `is_wired` and
    /// `subscription_counts` did not, so a focus observer was visible to one query and invisible
    /// to the other two. All three now resolve through `resolve_signal`.
    #[test]
    fn the_wiring_queries_agree_on_published_base_and_unwired_events() {
        use crate::signal::{is_wired, subscriber_count, subscription_counts};

        fn count_in(whole: &[(&'static str, usize)], name: &str) -> Option<usize> {
            whole.iter().find(|(event, _)| *event == name).map(|(_, count)| *count)
        }

        let id = crate::widget::runtime::register(alloc::boxed::Box::new(
            crate::widget::base_widgets::button::Button::new(
                "agreed".to_string(),
                Rect::new(0, 0, 80, 24),
            ),
        ))
        .expect("a button mounts");

        // (c) a published event nothing has subscribed to.
        let counts = subscription_counts(id).expect("a mounted button has a published set");
        assert!(!is_wired(id, "clicked"));
        assert_eq!(subscriber_count(id, "clicked"), Some(0));
        assert_eq!(count_in(&counts, "clicked"), Some(0));
        assert_eq!(
            count_in(&counts, "focus_gained"),
            Some(0),
            "the base event is listed even while it has no subscriber"
        );

        // (a) a published event with subscribers.
        let clicked =
            crate::widget::runtime::read_widget(id, |widget| widget.event_signal_dyn("clicked"))
                .flatten()
                .expect("a button publishes `clicked`");
        let clicked_handle = clicked.subscribe(alloc::boxed::Box::new(|_| {}));

        // (b) a base event name: published for every control, while `Button`'s own resolver does
        // not name it.
        assert!(!is_wired(id, "focus_gained"));
        assert_eq!(subscriber_count(id, "focus_gained"), Some(0));
        let focus = crate::widget::runtime::read_widget(id, |widget| {
            widget.base_event_signal("focus_gained")
        })
        .flatten()
        .expect("every control publishes `focus_gained`");
        let focus_handle = focus.subscribe(alloc::boxed::Box::new(|_| {}));

        let counts = subscription_counts(id).expect("mounted");
        assert!(is_wired(id, "clicked"));
        assert_eq!(subscriber_count(id, "clicked"), Some(1));
        assert_eq!(count_in(&counts, "clicked"), Some(1));
        assert!(
            is_wired(id, "focus_gained"),
            "the base event is wired through the shared resolver"
        );
        assert_eq!(subscriber_count(id, "focus_gained"), Some(1));
        assert_eq!(
            count_in(&counts, "focus_gained"),
            Some(1),
            "the whole-control query lists the base event it used to omit"
        );

        // The same fact for every published name, not only the two spot checks above.
        for (name, count) in &counts {
            assert_eq!(
                *count,
                subscriber_count(id, name).unwrap_or(0),
                "`subscription_counts` and `subscriber_count` disagree on `{name}`"
            );
            assert_eq!(
                *count > 0,
                is_wired(id, name),
                "`subscription_counts` and `is_wired` disagree on `{name}`"
            );
        }

        clicked.disconnect(clicked_handle);
        focus.disconnect(focus_handle);
        crate::widget::runtime::unregister(id);
    }

    /// Every control whose `event_signal_dyn` is implemented must wire **all** its published names.
    ///
    /// # What this proves that the source-level gate cannot
    ///
    /// `tools/check_event_signal_dyn.sh` reads the `match` arms and compares their literals to the
    /// capability table. That catches a missing or misspelled arm, but it is a text check: it
    /// cannot see that the signal behind an arm is the one the control actually **emits**. A
    /// control that resolved `clicked` to a signal it never fires would satisfy the gate and still
    /// deliver nothing.
    ///
    /// This drives the real path — `forward_all` walks the capability's published names and asks
    /// the control to resolve each — and then asks `unwired_events_for` how many were left. Zero
    /// is the only acceptable answer for a converted control, and the shortfall is what the
    /// binder records when a name resolves to nothing.
    ///
    /// # Why the list is explicit
    ///
    /// It is the same commitment `check_event_signal_dyn.py`'s `CONVERTED` table makes, and it has
    /// to be stated for the same reason: a control that has *not* been converted is
    /// indistinguishable, from the outside, from one that has and is missing an arm — both wire
    /// zero. Naming the converted set is what turns "the gap is fine" into a checked claim.
    #[test]
    fn converted_controls_wire_every_published_event() {
        fn check<W: crate::widget::Widget>(name: &str, widget: &W) {
            let hub = std::sync::Arc::new(crate::signal::hub::CustomSignalHub::new());
            let mut binder = EventSignalBinder::new(hub);
            let wired = binder.forward_all(widget);
            assert!(
                wired > 0,
                "{name}: `forward_all` wired nothing, so either the control is not converted or \
                 its capability publishes no events"
            );
            assert_eq!(
                binder.unwired_events_for(widget),
                Some(0),
                "{name}: some published event did not resolve to a signal the control emits"
            );
        }

        let r = Rect::new(0, 0, 100, 40);
        check("button", &crate::widget::base_widgets::button::Button::new("b".to_string(), r));
        check("check_box", &crate::widget::base_widgets::checkbox::CheckBox::new(r));
        check(
            "color_well",
            &crate::widget::display_widgets::color_well::ColorWell::new(
                crate::core::Color::WHITE,
                r,
            ),
        );
        check(
            "dropdown",
            &crate::widget::input_widgets::dropdown::Dropdown::new(vec!["one".to_string()], r),
        );
        check("empty_state", &crate::widget::display_widgets::empty_state::EmptyState::new(r));
        check("progress_dialog", &crate::widget::dialog::progress_dialog::ProgressDialog::new(r));
        check(
            "refresh_control",
            &crate::widget::overlay_widgets::refresh_control::RefreshControl::new(r),
        );
        check(
            "text_area",
            &crate::widget::input_widgets::textarea::TextArea::new(String::new(), r),
        );
        check("window", &crate::widget::window::Window::new("w".to_string(), r));

        // The second batch: the controls converted after the first nine, so the set the runtime
        // check covers keeps pace with the `CONVERTED` table rather than trailing it. A control is
        // added here only when a call reaches every name its capability publishes without a
        // `_ = ` discard, which is what makes the count meaningful.
        check("app_bar", &crate::widget::nav_widgets::app_bar::AppBar::new("t", r));
        check("bottom_sheet", &crate::widget::dialog::bottom_sheet::BottomSheet::new(r));
        check("dialog", &crate::widget::dialog::dialog_widget::Dialog::new(r));
        check(
            "modal_bottom_sheet",
            &crate::widget::dialog::modal_bottom_sheet::ModalBottomSheet::new(r),
        );
        check("popup_window", &crate::widget::dialog::popup_window::PopupWindow::new(r));
        check(
            "hero_animation",
            &crate::widget::media_widgets::hero_animation::HeroAnimation::new(r),
        );
        check("mini_canvas", &crate::widget::display_widgets::mini_canvas::MiniCanvas::new(r));
        check(
            "mobile_date_picker",
            &crate::widget::misc_widgets::mobile_date_picker::MobileDatePicker::new(r),
        );
        check("status_bar", &crate::widget::menu_toolbar::status_bar::StatusBar::new(r));
        check("tool_button", &crate::widget::menu_toolbar::tool_button::ToolButton::new("t", r));
        check(
            "timeline_widget",
            &crate::widget::special_widgets::timeline_widget::TimelineWidget::new(r),
        );
        check("progress_bar", &crate::widget::display_widgets::progressbar::ProgressBar::new(r));
        check("rating", &crate::widget::display_widgets::rating::Rating::new(r));
        check("switch", &crate::widget::display_widgets::switch::Switch::new(r));
        check("scroll_bar", &crate::widget::display_widgets::scrollbar::ScrollBar::new(r));
        check("stepper", &crate::widget::container_widgets::stepper::Stepper::new(r));
        check(
            "animated_image",
            &crate::widget::media_widgets::animated_image::AnimatedImage::new(r),
        );
        check("chip", &crate::widget::special_widgets::chip::Chip::new(r));
        check("group_box", &crate::widget::container_widgets::groupbox::GroupBox::new(r));

        // A delegating newtype must forward the *resolution* too, not just the behaviour.
        // `CupertinoSwitch` publishes `toggled` and delegates everything to its inner `Switch`;
        // before the forward it accepted a subscription and never fired it.
        check("cupertino_switch", &crate::widget::cupertino::core::CupertinoSwitch::new(r));
    }

    /// A reference that declares a different name than it was asked for must not wire.
    ///
    /// # The defect this pins
    ///
    /// `EventSignalRef::name` was **write-only**: `forward_one`/`forward_all` took the hub name
    /// from their own argument and never compared it to the name the reference declared. A control
    /// whose `event_signal_dyn` resolved `"clicked"` to a signal built under another name therefore
    /// wired "successfully" while the control emitted the real `"clicked"` into nothing. Both
    /// queries a host has — the `wired` count and [`EventSignalBinder::event_is_wired`] — reported
    /// success.
    ///
    /// This test builds one control whose resolver lies about the name and asserts the binder
    /// refuses it, so the check cannot be dropped without a failure. It is deliberately not written
    /// against a real control: no shipping control lies, so only a synthetic one can reach the
    /// branch, and the branch is what the test is about.
    #[test]
    fn a_reference_that_declares_another_name_does_not_wire() {
        use crate::widget::Widget;

        /// A `ColorWell` that answers `"clicked"` with a signal declaring a different name — the
        /// shape a copy-paste mistake in a real `event_signal_dyn` produces.
        ///
        /// Only `handle_event` and `base`/`base_mut` are delegated: `kind` has a default body that
        /// reads the base, so the wrapper reports the same kind as the control it wraps — which is
        /// what lets the capability lookup find the real event list.
        struct Misnamed(crate::widget::display_widgets::color_well::ColorWell);

        impl crate::event::EventHandler for Misnamed {
            fn handle_event(&mut self, event: &crate::event::Event) {
                self.0.handle_event(event);
            }
        }

        impl Widget for Misnamed {
            fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
                match name {
                    "clicked" => {
                        Some(crate::signal::EventSignalRef::unit("not_clicked", &self.0.clicked))
                    }
                    _ => None,
                }
            }
            fn base(&self) -> &crate::widget::BaseWidget {
                Widget::base(&self.0)
            }
            fn base_mut(&mut self) -> &mut crate::widget::BaseWidget {
                Widget::base_mut(&mut self.0)
            }
        }

        let widget = Misnamed(crate::widget::display_widgets::color_well::ColorWell::new(
            crate::core::Color::WHITE,
            Rect::new(0, 0, 100, 40),
        ));
        let hub = std::sync::Arc::new(crate::signal::hub::CustomSignalHub::new());
        let mut binder = EventSignalBinder::new(hub);

        assert!(
            !binder.forward_one(&widget, "clicked"),
            "a reference declaring `not_clicked` must not satisfy a request for `clicked`"
        );
        assert!(
            !binder.event_is_wired(&widget, "clicked"),
            "`event_is_wired` must agree with `forward_one`: neither may report a wire whose hub \
             name and signal name disagree"
        );
    }

    /// Every successful forward must record the "has wired" history, not only `wire_one`.
    ///
    /// # The defect this pins (BLUE-issue N-S-31)
    ///
    /// `wired_once` gated `unwired_events_for`: it returned `None` ("not wired yet") until the
    /// first forward. Only `wire_one` set it, so a host that used the public manual entry points
    /// — `forward_unit`, `forward_widget_events` (which calls `forward_unit`), or `forward_mapped`
    /// — wired real slots while the count query kept answering `None`, i.e. reporting a live wire
    /// as never wired. This test drives each successful entry point and requires the query to
    /// answer `Some(...)` — and requires a **detached** binder (which wires nothing) to keep
    /// answering `None`, so the fix cannot be "always report an answer".
    #[test]
    fn every_successful_forward_entry_records_the_wired_history() {
        use crate::widget::Widget;
        use std::sync::Arc;

        let r = Rect::new(0, 0, 100, 40);

        // A fresh binder has no history: the query must have no answer yet.
        let button = crate::widget::base_widgets::button::Button::new("b".to_string(), r);
        let hub = Arc::new(crate::signal::hub::CustomSignalHub::new());
        let mut binder = EventSignalBinder::new(hub);
        assert_eq!(
            binder.unwired_events_for(&button),
            None,
            "a binder that has never forwarded must report no answer, not a count"
        );

        // `forward_unit` alone must switch the query to a live answer.
        binder.forward_unit("clicked", button.clicked_signal());
        assert!(
            binder.unwired_events_for(&button).is_some(),
            "`forward_unit` wires a real slot, so the query must report a count rather than None"
        );

        // A fresh binder driven only through `forward_widget_events` (which uses
        // `forward_unit`) must also report a count.
        let hub = Arc::new(crate::signal::hub::CustomSignalHub::new());
        let mut binder = EventSignalBinder::new(hub);
        assert_eq!(binder.forward_widget_events(&button), 1, "`clicked` is wired");
        assert!(
            binder.unwired_events_for(&button).is_some(),
            "`forward_widget_events` goes through `forward_unit`, so it must record the history"
        );

        // A fresh binder driven only through `forward_mapped` must also report a count.
        let hub = Arc::new(crate::signal::hub::CustomSignalHub::new());
        let mut binder = EventSignalBinder::new(hub);
        let slider: crate::signal::Signal1<i32> = crate::signal::Signal1::new();
        binder.forward_mapped("value_changed", &slider, |_| {});
        // `unwired_events_for` walks the *control's* capability, so use a real control
        // that publishes `value_changed`; the binder history is what is under test.
        let area = crate::widget::input_widgets::textarea::TextArea::new(String::new(), r);
        assert!(
            binder.unwired_events_for(&area).is_some(),
            "`forward_mapped` wires a real slot, so the query must report a count rather than None"
        );

        // `unbind_all` removes the slots but must retain the history, so the query
        // reports the honest "everything is unwired again" count rather than flipping
        // back to the no-answer state.
        binder.unbind_all();
        assert!(
            binder.unwired_events_for(&area).is_some(),
            "after `unbind_all` the binder has still wired once, so it must report a count"
        );
        assert!(!binder.event_is_wired(&area, "value_changed"), "the wire was removed");

        // A detached binder wires nothing, so it must keep reporting `None`.
        let mut detached = EventSignalBinder::detached();
        detached.forward_unit("clicked", button.clicked_signal());
        assert_eq!(
            detached.unwired_events_for(&button),
            None,
            "a detached binder has nowhere to wire, so it must not claim a history"
        );
    }

    /// W-05: the binder's name-shaped query and its count query are one answer in two shapes, and
    /// they agree with the "never wired means no answer" rule.
    #[test]
    fn the_unwired_queries_share_one_shape_and_one_answer() {
        use crate::compat::Vec as CompatVec;
        use crate::widget::Widget;

        let r = Rect::new(0, 0, 100, 40);
        let button = crate::widget::base_widgets::button::Button::new("b".to_string(), r);
        let hub = std::sync::Arc::new(crate::signal::hub::CustomSignalHub::new());
        let mut binder = EventSignalBinder::new(hub);

        // Never wired: both shapes report "no answer", not an empty result.
        assert_eq!(binder.unwired_event_names_for(&button), None);
        assert_eq!(binder.unwired_events_for(&button), None);

        assert!(binder.forward_all(&button) > 0, "the button contributes published events");
        let names: CompatVec<&'static str> =
            binder.unwired_event_names_for(&button).expect("wired once, so there is an answer");
        assert!(names.is_empty(), "`forward_all` wired every published name");
        assert_eq!(
            binder.unwired_events_for(&button),
            Some(names.len()),
            "the count is exactly the length of the name list"
        );

        // After unbinding, both shapes report every name as unwired again.
        binder.unbind_all();
        let names = binder.unwired_event_names_for(&button).expect("still has a history");
        assert!(!names.is_empty(), "the removed wires count as unwired");
        assert_eq!(binder.unwired_events_for(&button), Some(names.len()));

        let mut detached = EventSignalBinder::detached();
        detached.forward_unit("clicked", button.clicked_signal());
        assert_eq!(
            detached.unwired_event_names_for(&button),
            None,
            "a detached binder has nowhere to wire, so it has no answer"
        );
    }

    /// W-06: every published event exposes its declared payload kind, sourced from the capability
    /// table rather than a parallel declaration.
    #[test]
    fn published_events_declare_their_payload_kind() {
        use super::{payload_kind, payload_kinds, EventPayloadKind};

        let r = Rect::new(0, 0, 100, 40);
        let id = crate::widget::runtime::register(alloc::boxed::Box::new(
            crate::widget::base_widgets::button::Button::new("b".to_string(), r),
        ))
        .expect("a button mounts");

        let declared = payload_kinds(id).expect("a mounted button has a published set");
        assert!(
            declared.iter().any(|(name, kind)| *name == "clicked" && kind.is_payload_free()),
            "`clicked` carries no value"
        );
        assert_eq!(payload_kind(id, "clicked"), Some(EventPayloadKind::Unit));
        assert_eq!(payload_kind(id, "not_published"), None, "an unknown name has no declaration");
        crate::widget::runtime::unregister(id);
        assert_eq!(payload_kinds(id), None, "an unmounted id has nothing to declare");

        // A payload-carrying event declares its kind and shape, not unit.
        let area_id = crate::widget::runtime::register(alloc::boxed::Box::new(
            crate::widget::input_widgets::textarea::TextArea::new(String::new(), r),
        ))
        .expect("a text area mounts");
        let declared = payload_kinds(area_id).expect("mounted");
        let (_, kind) = declared
            .into_iter()
            .find(|(name, _)| *name == "cursor_position_changed")
            .expect("a text area publishes `cursor_position_changed`");
        assert!(!kind.is_payload_free(), "`cursor_position_changed` carries a value");
        assert!(kind.value_kind().is_some(), "and declares which kind it is");
        assert_eq!(payload_kind(area_id, "cursor_position_changed"), Some(kind));
        crate::widget::runtime::unregister(area_id);
    }
}
