// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `LineNumberGutter` companion wiring for [`DiffViewer`].

use rust_widgets::compat::{lock, Arc, Mutex};
use rust_widgets::signal::ConnectionScope;
use rust_widgets::widget::companions::LineNumberGutter;

use super::{DiffViewer, RowSource};

/// The live link between a [`DiffViewer`] and a [`LineNumberGutter`].
///
/// The viewer owns the gutter so it can push the display-row range and visible window into it;
/// the gutter's `line_clicked` stream is parked in the shared cell and drained by
/// [`DiffViewer::poll_line_number_gutter`], which selects or expands the painted row it names.
pub(super) struct LineNumberGutterBinding {
    /// The gutter kept in step with the viewer's rows and window.
    gutter: LineNumberGutter,
    /// The display row a click reported since the last poll (one-based).
    clicked: Arc<Mutex<Option<u64>>>,
    /// The subscription, dropped with the binding so a detach leaves no slot behind.
    _scope: ConnectionScope,
}

impl DiffViewer {
    /// Follows a [`LineNumberGutter`]'s row range, visible window and click stream.
    ///
    /// This is the companion binding for COMP-A22. The viewer owns the gutter and writes the
    /// display-row range, the visible window and the selected row on attach and on every poll, so
    /// scrolling, folding and text replacement reach the gutter without host bookkeeping. A gutter
    /// click is parked and applied through the viewer's existing selection / fold rows.
    pub fn attach_line_number_gutter(&mut self, gutter: LineNumberGutter) {
        let clicked = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&clicked);
        let scope = ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();
        gutter.line_clicked.connect_scoped(&scope, move |line| {
            *lock(&sink) = Some(*line);
            // A gutter click is a command, so the poll that applies it runs next frame.
            redraw.emit();
        });
        self.line_number_gutter = Some(LineNumberGutterBinding { gutter, clicked, _scope: scope });
        let _ = self.apply_viewer_range_to_gutter();
        self.base.request_redraw();
    }

    /// Stops following the attached gutter and returns it.
    pub fn detach_line_number_gutter(&mut self) -> Option<LineNumberGutter> {
        let binding = self.line_number_gutter.take()?;
        self.base.request_redraw();
        Some(binding.gutter)
    }

    /// Whether a [`LineNumberGutter`] is attached.
    pub fn is_line_number_gutter_attached(&self) -> bool {
        self.line_number_gutter.is_some()
    }

    /// The attached gutter, if any.
    pub fn line_number_gutter(&self) -> Option<&LineNumberGutter> {
        self.line_number_gutter.as_ref().map(|binding| &binding.gutter)
    }

    /// The attached gutter for editing, if any.
    pub fn line_number_gutter_mut(&mut self) -> Option<&mut LineNumberGutter> {
        self.line_number_gutter.as_mut().map(|binding| &mut binding.gutter)
    }

    /// Applies the attached gutter's click and mirrors the viewer's rows back.
    ///
    /// Returns whether anything changed: a pushed range/window/current row or a click applied to
    /// the viewer. A second call with nothing pending returns `false`.
    pub fn poll_line_number_gutter(&mut self) -> bool {
        let pending =
            self.line_number_gutter.as_ref().and_then(|binding| lock(&binding.clicked).take());
        let mut changed = false;
        if let Some(line) = pending {
            self.ensure_display_rows();
            let row = line.saturating_sub(1) as usize;
            let source = self.display_rows.get(row).map(|row| row.source);
            match source {
                Some(RowSource::Fold { .. }) => {
                    let _ = self.expand_hunk(row);
                }
                Some(RowSource::Line { index, .. }) => {
                    let _ = self.select_index(index);
                }
                None => {}
            }
            changed = true;
        }
        // Push after applying a click, so the selected row it produced is written in the same
        // poll rather than leaving the gutter one frame behind.
        changed |= self.apply_viewer_range_to_gutter();
        changed
    }

    /// Writes the viewer's row range, visible window and selected row into the attached gutter.
    fn apply_viewer_range_to_gutter(&mut self) -> bool {
        self.ensure_display_rows();
        let rows = self.display_rows.len() as u64;
        let first = self.visible_start() as u64 + 1;
        let remaining = rows.saturating_sub(first.saturating_sub(1));
        let visible = (self.visible_line_count() as u64).min(remaining).max(1);
        let current = self
            .selected_index
            .and_then(|index| self.display_row_of_line(index))
            .map(|row| row as u64 + 1)
            .unwrap_or(0);
        let Some(binding) = self.line_number_gutter.as_mut() else {
            return false;
        };
        let mut changed = false;
        if binding.gutter.first_line() != 1 || binding.gutter.line_count() != rows {
            binding.gutter.set_range(1, rows);
            changed = true;
        }
        if binding.gutter.visible_lines() != (first, visible) {
            binding.gutter.set_visible_lines(first, visible);
            changed = true;
        }
        if binding.gutter.current_line() != current {
            binding.gutter.set_current_line(current);
            changed = true;
        }
        changed
    }
}
