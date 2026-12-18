// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `DropDownPopupHost` companion wiring for [`EditableComboBox`](super::EditableComboBox).

use crate::compat::{lock, Arc, Mutex};
use crate::core::Rect;
use crate::signal::ConnectionScope;
use crate::widget::companions::{DropDownPopupHost, PopupItem as HostPopupItem};

use super::EditableComboBox;

/// The live link between an [`EditableComboBox`] and a [`DropDownPopupHost`].
///
/// The combo box owns the host and pushes its open state, anchor, rows and selection into it; the
/// host's `item_clicked` stream is parked in the shared cell and applied by
/// [`EditableComboBox::poll_drop_down_popup_host`] through [`EditableComboBox::select_index`].
pub(super) struct PopupHostBinding {
    /// The pop-up surface kept in step with this control.
    host: DropDownPopupHost,
    /// The row the host activated since the last poll.
    clicked: Arc<Mutex<Option<usize>>>,
    /// The subscription, dropped with the binding so a detach leaves no slot behind.
    _scope: ConnectionScope,
}

impl EditableComboBox {
    /// Follows a [`DropDownPopupHost`] with this control's open state, anchor, rows and selection.
    ///
    /// This is the companion binding for COMP-A8. The host mirrors the control's item list (ids are
    /// item indices, so an activation maps back to [`Self::select_index`]), its open state follows
    /// [`Self::is_expanded`], and its anchor is the field band's bottom edge.
    /// [`Self::poll_drop_down_popup_host`] repeats the comparison on every paint and event, so
    /// opening, closing and replacing the items reach the host without host bookkeeping. Attaching
    /// replaces any previous host.
    pub fn attach_drop_down_popup_host(&mut self, mut host: DropDownPopupHost) {
        let clicked = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&clicked);
        let scope = ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();
        host.item_clicked.connect_scoped(&scope, move |item| {
            if let Ok(index) = item.id.parse::<usize>() {
                *lock(&sink) = Some(index);
                // A host activation is a command, so the poll that applies it runs next frame.
                redraw.emit();
            }
        });
        let items = self.popup_host_items();
        let anchor = self.popup_anchor();
        let open = self.is_expanded();
        let selected = self.selected_index();
        Self::push_popup_host_state(&mut host, items.as_slice(), anchor, open, selected);
        self.popup_host = Some(PopupHostBinding { host, clicked, _scope: scope });
        self.base.request_redraw();
    }

    /// Stops following the attached pop-up host and returns it.
    pub fn detach_drop_down_popup_host(&mut self) -> Option<DropDownPopupHost> {
        let binding = self.popup_host.take()?;
        self.base.request_redraw();
        Some(binding.host)
    }

    /// Whether a [`DropDownPopupHost`] is attached.
    pub fn is_drop_down_popup_host_attached(&self) -> bool {
        self.popup_host.is_some()
    }

    /// The attached pop-up host, if any.
    pub fn drop_down_popup_host(&self) -> Option<&DropDownPopupHost> {
        self.popup_host.as_ref().map(|binding| &binding.host)
    }

    /// The attached pop-up host for editing, if any.
    pub fn drop_down_popup_host_mut(&mut self) -> Option<&mut DropDownPopupHost> {
        self.popup_host.as_mut().map(|binding| &mut binding.host)
    }

    /// Applies the control's pop-up state to the attached host and drains an activation.
    ///
    /// Returns whether the host's open state, anchor, rows or highlight changed, or an activation
    /// was applied. A second call with nothing pending returns `false`.
    pub fn poll_drop_down_popup_host(&mut self) -> bool {
        if self.popup_host.is_none() {
            return false;
        }
        let items = self.popup_host_items();
        let anchor = self.popup_anchor();
        let open = self.is_expanded();
        let selected = self.selected_index();
        let Some(binding) = self.popup_host.as_mut() else {
            return false;
        };
        let mut changed = Self::push_popup_host_state(
            &mut binding.host,
            items.as_slice(),
            anchor,
            open,
            selected,
        );
        let pending = lock(&binding.clicked).take();
        if let Some(index) = pending {
            let _ = self.select_index(index);
            self.collapse();
            changed = true;
            let items = self.popup_host_items();
            let anchor = self.popup_anchor();
            let selected = self.selected_index();
            if let Some(binding) = self.popup_host.as_mut() {
                changed |= Self::push_popup_host_state(
                    &mut binding.host,
                    items.as_slice(),
                    anchor,
                    false,
                    selected,
                );
            }
        }
        changed
    }

    /// Writes `open = false` into the attached pop-up host without waiting for the next poll.
    pub(super) fn close_attached_popup_host(&mut self) {
        let items = self.popup_host_items();
        let anchor = self.popup_anchor();
        let selected = self.selected_index();
        if let Some(binding) = self.popup_host.as_mut() {
            let _ = Self::push_popup_host_state(
                &mut binding.host,
                items.as_slice(),
                anchor,
                false,
                selected,
            );
        }
    }

    /// Writes `open`, `anchor`, `items` and `selected` into `host`, returning whether anything
    /// moved. Kept free of `&self` so a poll can hold a mutable borrow of the binding.
    fn push_popup_host_state(
        host: &mut DropDownPopupHost,
        items: &[HostPopupItem],
        anchor: Rect,
        open: bool,
        selected: Option<usize>,
    ) -> bool {
        let mut changed = false;
        if host.items() != items {
            host.set_items(items.to_vec());
            changed = true;
        }
        if open {
            if !host.is_open() || host.anchor_rect() != anchor {
                host.open_at(anchor);
                changed = true;
            }
            if host.highlighted_index() != selected {
                changed |= host.set_highlighted_index(selected);
            }
        } else if host.is_open() {
            host.close();
            changed = true;
        }
        changed
    }

    /// The rows this control offers, as host rows keyed by their item index.
    fn popup_host_items(&self) -> crate::compat::Rc<Vec<HostPopupItem>> {
        let revision = self.items_revision;
        let mut cache = self.popup_items_cache.borrow_mut();
        if cache.0 != revision {
            let items = crate::compat::Rc::make_mut(&mut cache.1);
            items.clear();
            items.extend(
                self.items
                    .iter()
                    .enumerate()
                    .map(|(index, label)| HostPopupItem::new(index.to_string(), label.clone())),
            );
            cache.0 = revision;
        }
        crate::compat::Rc::clone(&cache.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Rect;

    /// The attached pop-up host mirrors the combo box and routes its activation back.
    #[test]
    fn the_popup_host_follows_the_editable_combo_box_and_applies_its_choice() {
        let mut cb = EditableComboBox::new(Rect::new(0, 0, 200, 30));
        cb.add_item("Alpha");
        cb.add_item("Beta");
        cb.attach_drop_down_popup_host(DropDownPopupHost::new(Rect::new(0, 0, 200, 200)));
        assert!(cb.is_drop_down_popup_host_attached());
        {
            let host = cb.drop_down_popup_host().expect("attached");
            assert_eq!(host.items().len(), 2, "attach pushes the items");
            assert!(!host.is_open(), "a closed combo box is a closed host");
        }
        assert!(!cb.poll_drop_down_popup_host(), "nothing changed yet");

        cb.expand();
        assert!(cb.poll_drop_down_popup_host(), "opening reaches the host");
        assert!(cb.drop_down_popup_host().expect("attached").is_open());
        assert!(!cb.poll_drop_down_popup_host(), "the second poll has nothing to do");

        assert!(cb.drop_down_popup_host_mut().expect("attached").activate(1));
        assert!(cb.poll_drop_down_popup_host(), "the host choice is applied");
        assert_eq!(cb.text(), "Beta");
        assert_eq!(cb.selected_index(), Some(1));
        assert!(!cb.is_expanded(), "taking a row collapses the list");
        assert!(!cb.drop_down_popup_host().expect("attached").is_open());

        let _ = cb.detach_drop_down_popup_host().expect("detached");
        assert!(!cb.is_drop_down_popup_host_attached());
        assert!(!cb.poll_drop_down_popup_host(), "a detached host is not polled");
    }

    /// W25-20: the host row buffer is reused until the item generation moves.
    #[test]
    fn popup_host_rows_are_rebuilt_only_when_the_revision_moves() {
        let mut cb = EditableComboBox::new(Rect::new(0, 0, 200, 30));
        cb.add_item("Alpha");
        let first = cb.popup_host_items();
        let second = cb.popup_host_items();
        assert!(crate::compat::Rc::ptr_eq(&first, &second));
        cb.add_item("Beta");
        let third = cb.popup_host_items();
        assert!(!crate::compat::Rc::ptr_eq(&second, &third));
        assert_eq!(third.len(), 2);
    }
}
