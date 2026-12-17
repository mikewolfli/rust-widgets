//! Shared event-log panel for the plot demo examples.
//!
//! The panel paints a title row and one `Label` control per recorded event line, so the demos
//! display the events their attached companions emit as real controls rather than plain text.

use std::sync::{Arc, Mutex};

use rust_widgets::core::{Color, Rect};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::style::WidgetStyle;
use rust_widgets::widget::base_widgets::label::Label;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};

/// Background colour of the log panel.
const PANEL_BACKGROUND: Color = Color::rgb(24, 28, 36);
/// Border colour of the log panel.
const PANEL_BORDER: Color = Color::rgb(76, 86, 105);
/// Ink used for event rows.
const ROW_INK: Color = Color::rgb(232, 236, 244);
/// Ink used for the panel title.
const TITLE_INK: Color = Color::rgb(120, 190, 255);
/// Height of one title or event row.
const ROW_HEIGHT: u32 = 18;
/// Uniform inner padding of the panel.
const PADDING: u32 = 8;

/// Shared sink the demo signal callbacks append formatted event lines to.
pub type EventSink = Arc<Mutex<Vec<String>>>;

/// Creates an empty event sink.
pub fn event_sink() -> EventSink {
    Arc::new(Mutex::new(Vec::new()))
}

/// Appends one formatted event line to `sink`.
pub fn record_event(sink: &EventSink, line: impl Into<String>) {
    if let Ok(mut lines) = sink.lock() {
        lines.push(line.into());
    }
}

/// Copies the recorded event lines out of `sink`.
pub fn snapshot(sink: &EventSink) -> Vec<String> {
    sink.lock().map(|lines| lines.clone()).unwrap_or_default()
}

fn row_rect(rect: Rect, row: usize) -> Rect {
    let y = rect.y + PADDING as i32 + ROW_HEIGHT as i32 * row as i32;
    Rect::new(
        rect.x + PADDING as i32,
        y,
        rect.width.saturating_sub(PADDING.saturating_mul(2)),
        ROW_HEIGHT,
    )
}

fn styled_label(text: String, geometry: Rect, ink: Color) -> Label {
    let mut label = Label::new(text, geometry);
    label.set_style(WidgetStyle::default().with_text_color(ink));
    label
}

/// A small panel listing a title and the recorded event lines as `Label` controls.
pub struct EventLogPanel {
    base: BaseWidget,
    title: Label,
    rows: Vec<Label>,
    max_rows: usize,
}

impl EventLogPanel {
    /// Creates a panel at `geometry` showing `title` and `lines`.
    pub fn new(geometry: Rect, title: &str, lines: &[String]) -> Self {
        let base = BaseWidget::new(WidgetKind::Panel, geometry, "EventLogPanel");
        let title_label = styled_label(title.to_string(), row_rect(geometry, 0), TITLE_INK);
        let capacity =
            geometry.height.saturating_sub(PADDING.saturating_mul(2).saturating_add(ROW_HEIGHT));
        let max_rows = (capacity / ROW_HEIGHT).max(1) as usize;
        let mut panel = Self { base, title: title_label, rows: Vec::new(), max_rows };
        for line in lines {
            panel.push_line(line.clone());
        }
        panel
    }

    /// Appends one event line, dropping the oldest row when the panel is full.
    pub fn push_line(&mut self, line: impl Into<String>) {
        let geometry = self.base.geometry();
        if self.rows.len() >= self.max_rows {
            self.rows.remove(0);
        }
        let index = self.rows.len() + 1;
        let label = styled_label(line.into(), row_rect(geometry, index), ROW_INK);
        self.rows.push(label);
        self.relayout();
    }

    /// Re-positions every row after an overflow removal so rows stay contiguous.
    fn relayout(&mut self) {
        let geometry = self.base.geometry();
        for (index, row) in self.rows.iter_mut().enumerate() {
            row.set_geometry(row_rect(geometry, index + 1));
        }
    }
}

impl Widget for EventLogPanel {
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn as_draw_mut(&mut self) -> Option<&mut dyn Draw> {
        Some(self)
    }
}

impl EventHandler for EventLogPanel {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
    }
}

impl Draw for EventLogPanel {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        context.fill_rect(rect, PANEL_BACKGROUND);
        context.draw_rect_stroke(rect, PANEL_BORDER, 1);
        self.title.draw(context);
        for row in &mut self.rows {
            row.draw(context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_lists_recorded_lines_and_keeps_its_capacity() {
        let sink = event_sink();
        record_event(&sink, "first");
        record_event(&sink, "second");
        let lines = snapshot(&sink);
        assert_eq!(lines, vec!["first".to_string(), "second".to_string()]);

        let mut panel = EventLogPanel::new(Rect::new(0, 0, 240, 80), "log", &lines);
        assert_eq!(panel.rows.len(), lines.len());
        for index in 0..20 {
            panel.push_line(format!("line {index}"));
        }
        assert_eq!(panel.rows.len(), panel.max_rows);
        assert_eq!(panel.rows.last().map(|row| row.text()), Some("line 19"));
    }
}
