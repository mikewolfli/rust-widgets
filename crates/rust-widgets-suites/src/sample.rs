// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Sample-data fills for the controls this package registers.
//!
//! The verification snapshot exporter calls [`apply`] right after constructing a control and
//! before applying the theme, so each committed SVG shows the control carrying representative
//! data rather than an empty shell. The production factory path never calls this module: a host
//! asking for a control still gets the constructor's state.

#[cfg(feature = "maps")]
use rust_widgets::core::Point;
#[cfg_attr(
    not(any(
        feature = "form",
        feature = "finance",
        feature = "project",
        feature = "maps",
        feature = "devtools",
        feature = "media-playback",
        feature = "webview"
    )),
    allow(unused_imports)
)]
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

/// A small valid Lottie document for the animation player's sample state.
#[cfg(feature = "media-playback")]
fn sample_lottie_json() -> &'static str {
    r#"{"op":60,"ip":0,"fr":30,"v":"5.5.2","w":100,"h":100,"layers":[{"ind":0,"parent":-1,"ks":{"a":{"k":[0,0]},"p":{"k":[50,50]},"s":{"k":[100,100]},"r":{"k":[0]},"o":{"k":[100]}},"shapes":[{"ty":"rc","p":{"k":[50,50]},"s":{"k":[80,80]},"r":{"k":[5]}},{"ty":"fl","c":{"k":[0.2,0.4,0.8,1.0]},"o":{"k":[100]},"r":1}]}]}"#
}

/// A small Rive-inspired JSON document for the animation player's sample state.
#[cfg(feature = "media-playback")]
fn sample_rive_json() -> &'static str {
    r#"{"duration":60,"fr":60,"shapes":[{"ty":"rect","x":50,"y":50,"w":60,"h":60,"r":60,"g":100,"b":200,"a":220,"mx":20,"my":15,"sa":0.2,"ra":15},{"ty":"circle","x":50,"y":50,"w":30,"h":30,"r":200,"g":80,"b":60,"a":200,"mx":-15,"my":10,"sa":0.3,"cs":true}]}"#
}

/// Applies the representative sample state for `name` to `widget`.
///
/// Returns `true` when a sample was applied, `false` when the name has no arm or the widget is
/// not the expected concrete type.
#[cfg_attr(
    not(any(
        feature = "form",
        feature = "finance",
        feature = "project",
        feature = "maps",
        feature = "devtools",
        feature = "media-playback",
        feature = "webview"
    )),
    allow(unused_variables)
)]
/// Builds the three stacked finance panes from the sample series with their horizontal ranges
/// kept in step through [`crate::finance::sync_view_range`].
///
/// This is the host-side assembly the stacked-pane model needs: one call copies the K-line
/// pane's view range into the volume and indicator panes instead of every host spelling it out.
#[cfg(feature = "finance")]
pub fn sample_finance_panes(
    geometry: rust_widgets::core::Rect,
) -> (crate::finance::CandlestickChart, crate::finance::VolumeChart, crate::finance::IndicatorChart)
{
    let mut candle = crate::finance::CandlestickChart::new(geometry);
    candle.set_series(sample_series());
    let mut volume = crate::finance::VolumeChart::new(geometry);
    volume.set_series(sample_series());
    let mut indicator = crate::finance::IndicatorChart::new(geometry);
    indicator.set_series(sample_series());
    crate::finance::sync_view_range(&candle, &mut volume, &mut indicator);
    (candle, volume, indicator)
}

pub fn apply(name: &str, widget: &mut dyn Widget) -> bool {
    match name {
        #[cfg(feature = "finance")]
        "candlestick_chart" => match widget_as_mut::<crate::finance::CandlestickChart>(widget) {
            Some(chart) => {
                chart.set_series(sample_series());
                chart.add_overlay(crate::finance::Overlay::moving_average(5));
                chart.add_price_line(crate::finance::PriceLine::new(
                    100.0,
                    crate::finance::PriceLevelKind::Support,
                ));
                chart.add_price_line(crate::finance::PriceLine::new(
                    108.0,
                    crate::finance::PriceLevelKind::Resistance,
                ));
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
                board.set_columns(vec![
                    crate::finance::QuoteColumn::Symbol,
                    crate::finance::QuoteColumn::Name,
                    crate::finance::QuoteColumn::Last,
                    crate::finance::QuoteColumn::ChangePercent,
                    crate::finance::QuoteColumn::High,
                    crate::finance::QuoteColumn::Low,
                    crate::finance::QuoteColumn::Volume,
                ]);
                board.set_sortable_headers(true);
                true
            }
            None => false,
        },
        #[cfg(feature = "finance")]
        "indicator_chart" => match widget_as_mut::<crate::finance::IndicatorChart>(widget) {
            Some(chart) => {
                chart.set_series(sample_series());
                chart.set_mode(crate::finance::IndicatorMode::OnBalanceVolume);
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
        "timeline_axis" => match widget_as_mut::<crate::project::TimelineAxis>(widget) {
            Some(axis) => {
                axis.set_range(0, 80);
                axis.set_tick_density(8);
                true
            }
            None => false,
        },
        #[cfg(feature = "project")]
        "kanban_card_view" => match widget_as_mut::<crate::project::KanbanCardView>(widget) {
            Some(card) => {
                card.set_title("Spec");
                card.set_description("Draft the plan");
                card.set_tags(vec!["design".to_string(), "plan".to_string()]);
                card.set_assignee("Ada");
                card.set_done(false);
                true
            }
            None => false,
        },
        #[cfg(feature = "project")]
        "kanban_column_header" => {
            match widget_as_mut::<crate::project::KanbanColumnHeader>(widget) {
                Some(header) => {
                    header.rename("In Progress");
                    header.set_count(3);
                    header.set_wip_limit(Some(5));
                    true
                }
                None => false,
            }
        }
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
        "tile_loader" => match widget_as_mut::<crate::maps::TileLoader>(widget) {
            Some(loader) => {
                loader.set_url_template("https://tile.openstreetmap.org/{z}/{x}/{y}.png");
                loader.set_zoom_range(0, 19);
                loader.set_tile_size(256);
                loader.set_cache_limit(128);
                true
            }
            None => false,
        },
        #[cfg(feature = "maps")]
        "zoom_control" => match widget_as_mut::<crate::maps::ZoomControl>(widget) {
            Some(control) => {
                control.set_min(0.5);
                control.set_max(8.0);
                control.set_zoom(2.0);
                true
            }
            None => false,
        },
        #[cfg(feature = "maps")]
        "compass" => match widget_as_mut::<crate::maps::Compass>(widget) {
            Some(compass) => {
                compass.set_bearing(35.0);
                compass.set_clickable(true);
                true
            }
            None => false,
        },
        #[cfg(feature = "maps")]
        "scale_bar" => match widget_as_mut::<crate::maps::ScaleBar>(widget) {
            Some(bar) => {
                bar.set_scale(0.5);
                bar.set_style(crate::maps::ScaleBarStyle::Boxed);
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
                    // Use the map's public projection so the sample anchor is a real projected
                    // point rather than a hand-written screen coordinate.
                    let mut map = crate::maps::MapView::new(detail.geometry());
                    map.set_center(0.5, 0.5);
                    let (x, y) = map.world_to_screen(0.5, 0.5);
                    detail.set_projection_anchor(Point::new(x.round() as i32, y.round() as i32));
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
                // Host wiring exposure: attach a sample terminal and step through its matches.
                let mut terminal = crate::devtools::TerminalView::new(
                    rust_widgets::core::Rect::new(0, 0, 320, 160),
                );
                for line in ["error: first", "warning: middle", "error: second"] {
                    terminal.append_output(line);
                }
                bar.attach(&mut terminal);
                bar.set_query("error");
                let _ = bar.find_next_in(&mut terminal);
                bar.open();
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
        #[cfg(feature = "media-playback")]
        "lottie_widget" => match widget_as_mut::<crate::media_playback::LottieWidget>(widget) {
            Some(lottie) => {
                if lottie.load_json(sample_lottie_json()).is_ok() {
                    lottie.set_loop_count(2);
                    lottie.set_current_frame(12);
                }
                true
            }
            None => false,
        },
        #[cfg(feature = "media-playback")]
        "rive_widget" => match widget_as_mut::<crate::media_playback::RiveWidget>(widget) {
            Some(rive) => {
                if rive.load_animation_from_json("bounce", sample_rive_json()).is_ok() {
                    rive.set_loop_count(2);
                    rive.set_progress(0.4);
                }
                true
            }
            None => false,
        },
        #[cfg(feature = "media-playback")]
        "camera_preview" => match widget_as_mut::<crate::media_playback::CameraPreview>(widget) {
            Some(preview) => {
                // The preview has no frame until the host supplies one, so the sample stays on the
                // empty-state panel and only enumerates the devices the host would offer.
                preview.set_available_cameras(vec![
                    crate::media_playback::CameraDevice::new(0, "Front Camera"),
                    crate::media_playback::CameraDevice::new(1, "Back Camera"),
                ]);
                let _ = preview.set_camera_id(1);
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
                let mut form = crate::form_widgets::Form::new(set.geometry());
                form.add_field(
                    crate::form_widgets::FormField::new("name", "Name").with_required(true),
                );
                form.add_field(
                    crate::form_widgets::FormField::new("email", "Email")
                        .with_help("We never share it"),
                );
                if let Some(form_id) = rust_widgets::widget::runtime::register(Box::new(form)) {
                    set.add_page_form("account", "Account", form_id);
                } else {
                    // A thread with no widget registry cannot host a mounted form; keep the page
                    // so the set still carries representative page data.
                    set.add_page(crate::form_widgets::FormPage::new("account", "Account"));
                }
                set.add_page(crate::form_widgets::FormPage::new("profile", "Profile"));
                true
            }
            None => false,
        },
        _ => false,
    }
}

#[cfg(all(
    test,
    any(
        feature = "form",
        feature = "finance",
        feature = "project",
        feature = "maps",
        feature = "media-playback",
        feature = "devtools"
    )
))]
mod tests {
    use super::apply;
    use rust_widgets::core::Rect;
    use rust_widgets::widget::capability::coercion::widget_as;
    use rust_widgets::widget::capability::WidgetFactory;

    fn suite_factory() -> WidgetFactory {
        let mut factory = WidgetFactory::new_with_defaults();
        crate::install(&mut factory).expect("the suite installs into a fresh factory");
        factory
    }

    #[cfg(feature = "finance")]
    #[test]
    fn sample_exposes_the_finance_controls_defining_features() {
        let factory = suite_factory();
        let rect = Rect::new(0, 0, 240, 120);

        let mut candle = factory.create("candlestick_chart", rect, "").expect("registered");
        assert!(apply("candlestick_chart", candle.as_mut()));
        let candle = widget_as::<crate::finance::CandlestickChart>(candle.as_ref())
            .expect("candlestick_chart is a CandlestickChart");
        assert_eq!(candle.overlays(), &[crate::finance::Overlay::moving_average(5)]);
        assert_eq!(candle.price_lines().len(), 2, "the sample shows support and resistance");
        assert_eq!(candle.price_lines()[0].price, 100.0);
        assert_eq!(candle.price_lines()[0].kind, crate::finance::PriceLevelKind::Support);

        let mut board = factory.create("quote_board", rect, "").expect("registered");
        assert!(apply("quote_board", board.as_mut()));
        let board = widget_as::<crate::finance::QuoteBoard>(board.as_ref())
            .expect("quote_board is a QuoteBoard");
        assert!(board.sortable_headers(), "the sample enables sortable headers");
        assert_eq!(
            board.columns(),
            &[
                crate::finance::QuoteColumn::Symbol,
                crate::finance::QuoteColumn::Name,
                crate::finance::QuoteColumn::Last,
                crate::finance::QuoteColumn::ChangePercent,
                crate::finance::QuoteColumn::High,
                crate::finance::QuoteColumn::Low,
                crate::finance::QuoteColumn::Volume,
            ]
        );
        assert_eq!(board.quotes().len(), 3);

        let mut indicator = factory.create("indicator_chart", rect, "").expect("registered");
        assert!(apply("indicator_chart", indicator.as_mut()));
        let indicator = widget_as::<crate::finance::IndicatorChart>(indicator.as_ref())
            .expect("indicator_chart is an IndicatorChart");
        assert_eq!(indicator.mode(), crate::finance::IndicatorMode::OnBalanceVolume);
        assert!(
            indicator.compute().iter().flatten().any(|value| value.is_finite()),
            "the sample series produces a drawable indicator line"
        );
    }

    #[cfg(feature = "finance")]
    #[test]
    fn sample_finance_panes_share_one_horizontal_range() {
        let rect = Rect::new(0, 0, 240, 120);
        let (mut candle, mut volume, mut indicator) = super::sample_finance_panes(rect);
        assert_eq!(volume.view_range(), candle.view_range());
        assert_eq!(indicator.view_range(), candle.view_range());

        candle.set_view_range(Some((2, 8)));
        crate::finance::sync_view_range(&candle, &mut volume, &mut indicator);
        assert_eq!(volume.view_range(), Some((2, 8)));
        assert_eq!(indicator.view_range(), Some((2, 8)));
    }

    #[cfg(feature = "project")]
    #[test]
    fn sample_fills_the_project_companion_controls() {
        let factory = suite_factory();
        let rect = Rect::new(0, 0, 240, 120);

        let mut axis = factory.create("timeline_axis", rect, "").expect("registered");
        assert!(apply("timeline_axis", axis.as_mut()));
        let axis = widget_as::<crate::project::TimelineAxis>(axis.as_ref())
            .expect("timeline_axis is a TimelineAxis");
        assert_eq!(axis.range(), (0, 80));
        assert_eq!(axis.tick_density(), 8);

        let mut card = factory.create("kanban_card_view", rect, "").expect("registered");
        assert!(apply("kanban_card_view", card.as_mut()));
        let card = widget_as::<crate::project::KanbanCardView>(card.as_ref())
            .expect("kanban_card_view is a KanbanCardView");
        assert_eq!(card.title(), "Spec");
        assert_eq!(card.description(), "Draft the plan");
        assert_eq!(card.tags().len(), 2);
        assert_eq!(card.tags()[0], "design");
        assert_eq!(card.assignee(), "Ada");
        assert!(!card.is_done());

        let mut header = factory.create("kanban_column_header", rect, "").expect("registered");
        assert!(apply("kanban_column_header", header.as_mut()));
        let header = widget_as::<crate::project::KanbanColumnHeader>(header.as_ref())
            .expect("kanban_column_header is a KanbanColumnHeader");
        assert_eq!(header.title(), "In Progress");
        assert_eq!(header.count(), 3);
        assert_eq!(header.wip_limit(), Some(5));
    }

    #[cfg(feature = "maps")]
    #[test]
    fn sample_fills_the_map_companion_controls() {
        let factory = suite_factory();
        let rect = Rect::new(0, 0, 240, 120);

        let mut loader = factory.create("tile_loader", rect, "").expect("registered");
        assert!(apply("tile_loader", loader.as_mut()));
        let loader = widget_as::<crate::maps::TileLoader>(loader.as_ref())
            .expect("tile_loader is a TileLoader");
        assert_eq!(loader.url_template(), "https://tile.openstreetmap.org/{z}/{x}/{y}.png");
        assert_eq!((loader.min_zoom(), loader.max_zoom()), (0, 19));
        assert_eq!(loader.tile_size(), 256);
        assert_eq!(loader.cache_limit(), 128);

        let mut zoom = factory.create("zoom_control", rect, "").expect("registered");
        assert!(apply("zoom_control", zoom.as_mut()));
        let zoom = widget_as::<crate::maps::ZoomControl>(zoom.as_ref())
            .expect("zoom_control is a ZoomControl");
        assert_eq!(zoom.zoom_level(), 2.0);
        assert_eq!(zoom.min(), 0.5);
        assert_eq!(zoom.max(), 8.0);

        let mut compass = factory.create("compass", rect, "").expect("registered");
        assert!(apply("compass", compass.as_mut()));
        let compass =
            widget_as::<crate::maps::Compass>(compass.as_ref()).expect("compass is a Compass");
        assert_eq!(compass.bearing_deg(), 35.0);

        let mut bar = factory.create("scale_bar", rect, "").expect("registered");
        assert!(apply("scale_bar", bar.as_mut()));
        let bar =
            widget_as::<crate::maps::ScaleBar>(bar.as_ref()).expect("scale_bar is a ScaleBar");
        assert_eq!(bar.meters_per_pixel(), 0.5);
        assert_eq!(bar.style(), crate::maps::ScaleBarStyle::Boxed);
    }

    #[cfg(feature = "media-playback")]
    #[test]
    fn sample_fills_the_media_host_controls() {
        let factory = suite_factory();
        let rect = Rect::new(0, 0, 240, 120);

        let mut lottie = factory.create("lottie_widget", rect, "").expect("registered");
        assert!(apply("lottie_widget", lottie.as_mut()));
        let lottie = widget_as::<crate::media_playback::LottieWidget>(lottie.as_ref())
            .expect("lottie_widget is a LottieWidget");
        assert_eq!(lottie.total_frames(), 60);
        assert_eq!(lottie.loop_count(), 2);
        assert_eq!(lottie.current_frame(), 12);

        let mut rive = factory.create("rive_widget", rect, "").expect("registered");
        assert!(apply("rive_widget", rive.as_mut()));
        let rive = widget_as::<crate::media_playback::RiveWidget>(rive.as_ref())
            .expect("rive_widget is a RiveWidget");
        assert_eq!(rive.animation_name(), "bounce");
        assert_eq!(rive.loop_count(), 2);
        assert!((rive.animation_progress() - 0.4).abs() < f32::EPSILON);

        let mut camera = factory.create("camera_preview", rect, "").expect("registered");
        assert!(apply("camera_preview", camera.as_mut()));
        let camera = widget_as::<crate::media_playback::CameraPreview>(camera.as_ref())
            .expect("camera_preview is a CameraPreview");
        assert!(!camera.is_active(), "the host has supplied no frame yet");
        assert_eq!(camera.camera_id(), 1);
        assert_eq!(camera.available_cameras().len(), 2);
        assert_eq!(camera.available_cameras()[0].label, "Front Camera");
    }

    #[cfg(feature = "devtools")]
    #[test]
    fn sample_terminal_find_bar_exposes_host_wiring() {
        let factory = suite_factory();
        let rect = Rect::new(0, 0, 320, 30);
        let mut bar = factory.create("terminal_find_bar", rect, "").expect("registered");
        assert!(apply("terminal_find_bar", bar.as_mut()));
        let bar = widget_as::<crate::devtools::TerminalFindBar>(bar.as_ref())
            .expect("terminal_find_bar is a TerminalFindBar");
        assert!(bar.is_attached(), "the sample host wires a terminal source");
        assert_eq!(bar.match_count(), 3, "the sample keeps its representative counter");
        assert_eq!(bar.current_match(), Some(1));
    }

    #[cfg(feature = "form")]
    #[test]
    fn sample_form_set_hosts_a_form_page() {
        let factory = suite_factory();
        let rect = Rect::new(0, 0, 240, 120);
        let mut set = factory.create("form_set", rect, "").expect("registered");
        assert!(apply("form_set", set.as_mut()));
        let set =
            widget_as::<crate::form_widgets::FormSet>(set.as_ref()).expect("form_set is a FormSet");
        assert_eq!(set.page_count(), 2);
        let account = set.page("account").expect("the account page is present");
        let form_id = account.form_id().expect("the account page hosts a mounted form");
        assert!(
            rust_widgets::read_widget_property_by_id(form_id, "field_count").is_ok(),
            "the hosted form answers its own property contract"
        );
    }
}
