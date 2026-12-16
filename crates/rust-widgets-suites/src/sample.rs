// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Sample-data fills for the controls this package registers.
//!
//! The verification snapshot exporter calls [`apply`] right after constructing a control and
//! before applying the theme, so each committed SVG shows the control carrying representative
//! data rather than an empty shell. The production factory path never calls this module: a host
//! asking for a control still gets the constructor's state.

use rust_widgets::core::Point;
use rust_widgets::widget::capability::coercion::widget_as_mut;
use rust_widgets::widget::Widget;

#[cfg(feature = "finance")]
fn sample_series() -> crate::finance::PriceSeries {
    use crate::finance::{Bar, PriceSeries};

    let closes: [f64; 12] =
        [100.0, 101.5, 100.8, 102.6, 104.2, 103.4, 105.8, 106.4, 105.2, 107.6, 108.9, 108.2];
    let mut series = PriceSeries::new();
    for (index, close) in closes.iter().enumerate() {
        let open = if index == 0 { *close - 0.8 } else { closes[index - 1] };
        let high = open.max(*close) + 0.9;
        let low = open.min(*close) - 0.7;
        series.push(Bar::new(open, high, low, *close, 1200.0 + index as f64 * 180.0));
    }
    series
}

#[cfg(feature = "finance")]
fn sample_book() -> crate::finance::OrderBook {
    use crate::finance::{BookLevel, OrderBook};

    let mut book = OrderBook::new();
    book.set_bids(vec![
        BookLevel::new(99.8, 12.0),
        BookLevel::new(99.5, 24.0),
        BookLevel::new(99.1, 31.0),
        BookLevel::new(98.6, 45.0),
    ]);
    book.set_asks(vec![
        BookLevel::new(100.2, 10.0),
        BookLevel::new(100.6, 18.0),
        BookLevel::new(101.0, 27.0),
        BookLevel::new(101.5, 39.0),
    ]);
    book
}

#[cfg(feature = "project")]
fn sample_gantt_tasks() -> Vec<crate::project::GanttTask> {
    use crate::project::GanttTask;

    vec![
        GanttTask::new("design", "Design", 2, 18, 100),
        GanttTask::new("build", "Build", 16, 42, 65).depends_on(["design"]),
        GanttTask::new("test", "Test", 38, 58, 30).depends_on(["build"]),
        GanttTask::new("release", "Release", 60, 66, 0).depends_on(["test"]),
    ]
}

/// Applies the representative sample state for `name` to `widget`.
///
/// Returns `true` when a sample was applied, `false` when the name has no arm or the widget is
/// not the expected concrete type.
pub fn apply(name: &str, widget: &mut dyn Widget) -> bool {
    match name {
        #[cfg(feature = "finance")]
        "candlestick_chart" => match widget_as_mut::<crate::finance::CandlestickChart>(widget) {
            Some(chart) => {
                chart.set_series(sample_series());
                true
            }
            None => false,
        },
        #[cfg(feature = "finance")]
        "volume_chart" => match widget_as_mut::<crate::finance::VolumeChart>(widget) {
            Some(chart) => {
                chart.set_series(sample_series());
                true
            }
            None => false,
        },
        #[cfg(feature = "finance")]
        "depth_chart" => match widget_as_mut::<crate::finance::DepthChart>(widget) {
            Some(chart) => {
                chart.set_book(sample_book());
                true
            }
            None => false,
        },
        #[cfg(feature = "finance")]
        "order_book" => match widget_as_mut::<crate::finance::OrderBookWidget>(widget) {
            Some(book) => {
                book.set_book(sample_book());
                true
            }
            None => false,
        },
        #[cfg(feature = "finance")]
        "quote_board" => match widget_as_mut::<crate::finance::QuoteBoard>(widget) {
            Some(board) => {
                let mut apple = crate::finance::Quote::new("AAPL", 189.5, 187.2);
                apple.name = "Apple".to_string();
                apple.high = 190.4;
                apple.low = 186.8;
                apple.volume = 1_250_000.0;
                let mut msft = crate::finance::Quote::new("MSFT", 412.3, 415.1);
                msft.name = "Microsoft".to_string();
                msft.high = 416.0;
                msft.low = 410.2;
                msft.volume = 980_000.0;
                let mut nvda = crate::finance::Quote::new("NVDA", 118.7, 114.9);
                nvda.name = "NVIDIA".to_string();
                nvda.high = 119.8;
                nvda.low = 114.1;
                nvda.volume = 2_400_000.0;
                board.set_quotes(vec![apple, msft, nvda]);
                true
            }
            None => false,
        },
        #[cfg(feature = "finance")]
        "indicator_chart" => match widget_as_mut::<crate::finance::IndicatorChart>(widget) {
            Some(chart) => {
                chart.set_series(sample_series());
                true
            }
            None => false,
        },
        #[cfg(feature = "project")]
        "gantt_widget" => match widget_as_mut::<crate::project::GanttWidget>(widget) {
            Some(chart) => {
                chart.set_tasks(sample_gantt_tasks());
                chart.set_today(Some(34));
                true
            }
            None => false,
        },
        #[cfg(feature = "project")]
        "gantt_task_grid" => match widget_as_mut::<crate::project::GanttTaskGrid>(widget) {
            Some(grid) => {
                grid.set_tasks(&sample_gantt_tasks());
                true
            }
            None => false,
        },
        #[cfg(feature = "project")]
        "dependency_editor" => match widget_as_mut::<crate::project::DependencyEditor>(widget) {
            Some(editor) => {
                editor.set_dependencies(vec![
                    crate::project::gantt::gantt_companions::Dependency::new("design", "build"),
                    crate::project::gantt::gantt_companions::Dependency::new("build", "test"),
                    crate::project::gantt::gantt_companions::Dependency::new("test", "release"),
                ]);
                true
            }
            None => false,
        },
        #[cfg(feature = "project")]
        "kanban_board" => match widget_as_mut::<crate::project::KanbanBoard>(widget) {
            Some(board) => {
                board.set_column_width(76);
                board.add_column(crate::project::KanbanColumn::new("todo", "To do"));
                board.add_column(crate::project::KanbanColumn::new("doing", "Doing"));
                board.add_column(crate::project::KanbanColumn::new("done", "Done"));
                let _ = board.add_card(
                    0,
                    crate::project::KanbanCard::new("c1", "Spec")
                        .with_description("Draft the plan"),
                );
                let _ = board.add_card(
                    1,
                    crate::project::KanbanCard::new("c2", "Build").with_description("Implement"),
                );
                let _ = board
                    .add_card(2, crate::project::KanbanCard::new("c3", "Ship").with_done(true));
                true
            }
            None => false,
        },
        #[cfg(feature = "maps")]
        "map_view" => match widget_as_mut::<crate::maps::MapView>(widget) {
            Some(view) => {
                view.set_markers(vec![
                    crate::maps::MapMarker::new("m1", "Alpha", -40.0, -20.0),
                    crate::maps::MapMarker::new("m2", "Beta", 45.0, 18.0),
                    crate::maps::MapMarker::new("m3", "Gamma", 10.0, 35.0),
                ]);
                true
            }
            None => false,
        },
        #[cfg(feature = "maps")]
        "map_overview" => match widget_as_mut::<crate::maps::MapOverviewPanel>(widget) {
            Some(overview) => {
                let _ = overview.set_viewport_center(0.55, 0.45);
                true
            }
            None => false,
        },
        #[cfg(feature = "maps")]
        "map_attribution" => match widget_as_mut::<crate::maps::MapAttributionOverlay>(widget) {
            Some(overlay) => {
                overlay
                    .add_entry("© OpenStreetMap contributors", Some("https://openstreetmap.org"));
                overlay.add_entry("Map tiles: Sample", None::<&str>);
                true
            }
            None => false,
        },
        #[cfg(feature = "maps")]
        "map_marker_detail" => {
            match widget_as_mut::<crate::maps::map_view::MapMarkerDetail>(widget) {
                Some(detail) => {
                    detail.open_at(
                        0.5,
                        0.5,
                        "Marker",
                        vec![
                            crate::maps::map_view::DetailLine::new("Lat: 37.77"),
                            crate::maps::map_view::DetailLine::new("Lon: -122.42"),
                        ],
                    );
                    detail.set_action_label(Some("Details"));
                    detail.set_projection_anchor(Point::new(120, 60));
                    true
                }
                None => false,
            }
        }
        #[cfg(feature = "devtools")]
        "terminal_view" => match widget_as_mut::<crate::devtools::TerminalView>(widget) {
            Some(terminal) => {
                for line in [
                    "$ cargo test",
                    "running 12 tests",
                    "test result: ok. 12 passed; 0 failed",
                    "$ echo ready",
                    "ready",
                ] {
                    terminal.append_output(line);
                }
                terminal.set_input_line("cargo test");
                true
            }
            None => false,
        },
        #[cfg(feature = "devtools")]
        "diff_viewer" => match widget_as_mut::<crate::devtools::DiffViewer>(widget) {
            Some(viewer) => {
                viewer.set_texts(
                    "fn main() {\n    let value = 1;\n    println!(\"{}\", value);\n}\n",
                    "fn main() {\n    let value = 2;\n    println!(\"{}\", value);\n    println!(\"done\");\n}\n",
                );
                true
            }
            None => false,
        },
        #[cfg(feature = "devtools")]
        "diff_file_list" => match widget_as_mut::<crate::devtools::DiffFileList>(widget) {
            Some(list) => {
                use crate::devtools::diff_viewer::{FileDiffEntry, FileDiffStatus};
                list.set_files(vec![
                    FileDiffEntry::new("src/main.rs", FileDiffStatus::Modified).with_counts(3, 1),
                    FileDiffEntry::new("src/lib.rs", FileDiffStatus::Added).with_counts(42, 0),
                    FileDiffEntry::new("README.md", FileDiffStatus::Renamed),
                ]);
                true
            }
            None => false,
        },
        #[cfg(feature = "devtools")]
        "terminal_find_bar" => match widget_as_mut::<crate::devtools::TerminalFindBar>(widget) {
            Some(bar) => {
                bar.open();
                bar.set_query("error");
                bar.set_match_count(3, 1);
                true
            }
            None => false,
        },
        #[cfg(feature = "media-playback")]
        "video_player" => match widget_as_mut::<crate::media_playback::VideoPlayer>(widget) {
            Some(player) => {
                player.load("sample.mp4");
                player.set_duration(120.0);
                player.set_volume(0.8);
                true
            }
            None => false,
        },
        #[cfg(feature = "media-playback")]
        "audio_visualizer" => match widget_as_mut::<crate::media_playback::AudioVisualizer>(widget)
        {
            Some(visualizer) => {
                visualizer.set_samples(
                    (0..64).map(|index| (index as f32 * 0.35).sin() * 0.8).collect::<Vec<f32>>(),
                );
                true
            }
            None => false,
        },
        #[cfg(feature = "media-playback")]
        "chapter_list_panel" => {
            match widget_as_mut::<crate::media_playback::ChapterListPanel>(widget) {
                Some(panel) => {
                    panel.set_chapters(vec![
                        crate::media_playback::VideoChapter::new("Intro", 0.0),
                        crate::media_playback::VideoChapter::new("Demo", 30.0),
                        crate::media_playback::VideoChapter::new("Summary", 90.0),
                    ]);
                    panel.set_active_highlight(true);
                    true
                }
                None => false,
            }
        }
        #[cfg(feature = "media-playback")]
        "media_player" => match widget_as_mut::<crate::media_playback::MediaPlayer>(widget) {
            Some(player) => {
                player.set_source("sample.mp4", 180_000);
                player.set_volume(80);
                true
            }
            None => false,
        },
        #[cfg(feature = "media-playback")]
        "media_transport_bar" => {
            match widget_as_mut::<crate::media_playback::MediaTransportBar>(widget) {
                Some(bar) => {
                    bar.set_position(45_000, 180_000);
                    bar.set_playing(true);
                    bar.set_volume(0.7);
                    true
                }
                None => false,
            }
        }
        #[cfg(feature = "media-playback")]
        "media_scrubber" => match widget_as_mut::<crate::media_playback::MediaScrubber>(widget) {
            Some(scrubber) => {
                scrubber.set_value(0.35);
                scrubber.set_buffered(0.6);
                scrubber.set_chapters(vec![0.0, 0.25, 0.5, 0.75]);
                true
            }
            None => false,
        },
        #[cfg(feature = "media-playback")]
        "subtitle_bar" => match widget_as_mut::<crate::media_playback::SubtitleBar>(widget) {
            Some(bar) => {
                bar.set_text("Welcome to the sample video");
                true
            }
            None => false,
        },
        #[cfg(feature = "webview")]
        "web_engine_view" => match widget_as_mut::<crate::webview::WebEngineView>(widget) {
            Some(view) => {
                view.set_url("https://example.com".to_string());
                view.load_html("<h1>Example Domain</h1><p>Sample page content</p>");
                true
            }
            None => false,
        },
        #[cfg(feature = "webview")]
        "web_find_bar" => match widget_as_mut::<crate::webview::WebFindBar>(widget) {
            Some(bar) => {
                bar.open();
                bar.set_query("sample");
                bar.set_match_progress(2, 5);
                true
            }
            None => false,
        },
        #[cfg(feature = "webview")]
        "web_history_panel" => match widget_as_mut::<crate::webview::WebHistoryPanel>(widget) {
            Some(panel) => {
                use crate::webview::HistoryEntry;
                panel.set_entries(&[
                    HistoryEntry {
                        url: "https://example.com/".to_string(),
                        title: "Example Domain".to_string(),
                        scroll_pos: 0.0,
                    },
                    HistoryEntry {
                        url: "https://docs.rs/".to_string(),
                        title: "Docs.rs".to_string(),
                        scroll_pos: 0.0,
                    },
                    HistoryEntry {
                        url: "https://github.com/".to_string(),
                        title: "GitHub".to_string(),
                        scroll_pos: 0.0,
                    },
                ]);
                true
            }
            None => false,
        },
        #[cfg(feature = "form")]
        "form" => match widget_as_mut::<crate::form_widgets::Form>(widget) {
            Some(form) => {
                form.add_field(
                    crate::form_widgets::FormField::new("name", "Name").with_required(true),
                );
                form.add_field(
                    crate::form_widgets::FormField::new("email", "Email")
                        .with_help("We never share it"),
                );
                true
            }
            None => false,
        },
        #[cfg(feature = "form")]
        "form_set" => match widget_as_mut::<crate::form_widgets::FormSet>(widget) {
            Some(set) => {
                set.add_page(crate::form_widgets::FormPage::new("account", "Account"));
                set.add_page(crate::form_widgets::FormPage::new("profile", "Profile"));
                true
            }
            None => false,
        },
        _ => false,
    }
}
