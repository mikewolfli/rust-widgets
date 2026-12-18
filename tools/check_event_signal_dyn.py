#!/usr/bin/env python3
"""A control that wires its events dynamically must resolve every name its capability publishes.

# Why this gate exists

`Widget::event_signal_dyn` is how a name written in a designer's project becomes a live
subscription. `EventSignalBinder::forward_all` walks a capability's published events and asks the
control to resolve each one, so the two must agree exactly:

  * a name the capability publishes that `event_signal_dyn` does **not** resolve is an event the
    designer offers and the wiring silently drops — `forward_all` counts it as unwired, which is
    honest but still means a panel entry that does nothing;
  * a name `event_signal_dyn` resolves that the capability does **not** publish is worse: nothing
    can ever subscribe to it through `connect_event`, so the arm is dead code that looks like
    support.

# Scope: converted controls only

Resolution is opt-in. A control that has not been converted falls back to the trait default, which
returns `None` for every name — correct and honest, but indistinguishable from a converted control
with a missing arm. So the check is scoped to the controls this tool is told are **converted**: the
list below is the declaration of which controls wire themselves dynamically, and for each one every
published name must resolve. Adding a control to the list is a commitment, not a formality, and
removing one is a visible regression rather than a silent one.

# Alias identity

A control row can be a second spelling of another control: `email_input`, `password_edit` and
`phone_input` are `LineEdit` in a validator or echo mode, `context_menu` is `Menu`,
`split_layout` is `Splitter`, `time_picker` is `TimeEdit`. The rows are separate capabilities and
must stay separate, but the *arms* belong to the struct, so a comparison that read an alias row
against its own narrower name set would report the canonical row's live arms as dead code — and
the remedy this gate prints would delete them.

The identity is therefore not restated here. It is read from `ALIAS_OF` in
`src/widget/capability.rs`, which is the one table (`AliasRow`: alias / canonical / struct /
file) the crate's own readers (`canonical_of` / `aliases_of`) use. Every alias in that table
must also be in `CONVERTED`, must agree with it on file and struct, and its published names are
compared against everything the rows sharing its struct publish.

# Reverse injection

`--inject=<control>.<event>` pretends one arm is missing and requires a failure, so a check that
quietly found nothing cannot pass. `--inject-unconverted=<control>` pretends a registered control
is not in `CONVERTED`, which is what exercises direction 2's hard failure while the allowlist is
empty.

Run from the repo root.
"""

from __future__ import annotations

import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
SRC = REPO / "src"

# Controls whose `event_signal_dyn` is implemented, with the file that implements it. The file is
# stated rather than searched for so that moving an arm to a different control cannot pass by
# accident — a copied match block in the wrong file would resolve names for a control that does not
# publish them.
# Scope: all controls that publish events, with an explicit conversion allowlist
#
# Resolution is opt-in: a control that has not been converted falls back to the trait default,
# which returns `None` for every name. That default is *correct and honest* — `forward_all`
# counts such a name as unwired rather than pretending — but it is indistinguishable, from the
# arm source alone, from a converted control with a missing arm.
#
# The gate therefore runs in two directions:
#
#   1. every control in `CONVERTED` must resolve **every** name its capability publishes, and
#      must not resolve a name the capability does not publish (a dead arm that looks like
#      support);
#   2. every control that publishes events and is **not** in `CONVERTED` must be listed in
#      `NOT_YET_CONVERTED` with a reason. That list is empty today: every publishing control is
#      converted. A new capability therefore has to be wired, or explicitly accepted with a
#      reason, before this gate will pass — so the gap cannot quietly grow.
#
# Why the second list matters more than it looks: "161 of 188 controls publish an event that no
# subscription can reach" was previously a number only a person could compute. Naming each one
# turns it into a checked fact, so the gap cannot quietly grow and a control cannot be
# *mistaken* for converted.
CONVERTED: dict[str, str] = {
    "about_dialog": "src/widget/dialog/alert_dialogs.rs",
    "accordion": "src/widget/container_widgets/accordion.rs",
    "action": "src/widget/menu_toolbar/action.rs",
    "adaptive_scaffold": "src/widget/nav_widgets/adaptive_scaffold.rs",
    "alert_dialog": "src/widget/dialog/alert_dialogs.rs",
    "animated_image": "src/widget/media_widgets/animated_image.rs",
    "app_bar": "src/widget/nav_widgets/app_bar.rs",
    "arc": "src/widget/display_widgets/arc.rs",
    "auto_complete_edit": "src/widget/input_widgets/text_entry/auto_complete_edit.rs",
    "avatar": "src/widget/misc_widgets/avatar.rs",
    "badge": "src/widget/display_widgets/badge.rs",
    "banner": "src/widget/overlay_widgets/banner.rs",
    "barcode_scanner": "src/widget/misc_widgets/barcode_scanner.rs",
    "bezier_curve_editor": "src/widget/misc_widgets/bezier_curve_editor.rs",
    "bottom_navigation_bar": "src/widget/nav_widgets/bottom_navigation_bar.rs",
    "bottom_sheet": "src/widget/dialog/bottom_sheet.rs",
    "breadcrumb": "src/widget/special_widgets/breadcrumb.rs",
    "button": "src/widget/base_widgets/button/api.rs",
    "calendar": "src/widget/advanced_widgets/calendar.rs",
    "calendar_mark_layer": "src/widget/companions/calendar_mark_layer.rs",
    "canvas": "src/widget/special_widgets/canvas/widget.rs",
    "carousel": "src/widget/container_widgets/carousel.rs",
    "cascader": "src/widget/input_widgets/cascader.rs",
    "chart_data_table": "src/widget/companions/chart_data_table.rs",
    "chart_tooltip": "src/widget/companions/chart_tooltip.rs",
    "check_box": "src/widget/base_widgets/checkbox.rs",
    "chip": "src/widget/special_widgets/chip.rs",
    "chip_input": "src/widget/special_widgets/chip_input.rs",
    "clock": "src/widget/display_widgets/clock.rs",
    "code_editor": "src/widget/special_widgets/code_editor/editor/widget_impl.rs",
    "collapsible_pane": "src/widget/container_widgets/collapsible_pane.rs",
    "color_dialog": "src/widget/dialog/color_dialog.rs",
    "color_history": "src/widget/display_widgets/color_history.rs",
    "column_chooser": "src/widget/view_widgets/data_grid/column_chooser.rs",
    "color_picker": "src/widget/special_widgets/color_picker.rs",
    "color_well": "src/widget/display_widgets/color_well.rs",
    "combo_box": "src/widget/input_widgets/combobox.rs",
    "command_link": "src/widget/input_widgets/command_link.rs",
    "command_palette": "src/widget/special_widgets/command_palette.rs",
    "command_palette_host": "src/widget/companions/command_palette_host.rs",
    "confirm_dialog": "src/widget/dialog/alert_dialogs.rs",
    "context_menu": "src/widget/menu_toolbar/menu/menu/events.rs",
    "cupertino_alert_dialog": "src/widget/cupertino/core.rs",
    "cupertino_date_picker": "src/widget/cupertino/date_picker.rs",
    "cupertino_navigation_bar": "src/widget/cupertino/nav_bar.rs",
    "cupertino_segmented_control": "src/widget/cupertino/segmented_control.rs",
    "cupertino_slider": "src/widget/cupertino/core.rs",
    "cupertino_switch": "src/widget/cupertino/core.rs",
    "data_grid": "src/widget/view_widgets/data_grid/widget_impl.rs",
    "data_view": "src/widget/view_widgets/virtual_list.rs",
    "date_edit": "src/widget/advanced_widgets/date_edit.rs",
    "date_range_picker": "src/widget/misc_widgets/date_range_picker.rs",
    "date_time_edit": "src/widget/advanced_widgets/date_time_edit.rs",
    "dialog": "src/widget/dialog/dialog_widget.rs",
    "dock_area": "src/widget/container_widgets/dockwidget.rs",
    "dock_widget": "src/widget/container_widgets/dockwidget.rs",
    "drag_ghost_layer": "src/widget/companions/drag_ghost_layer.rs",
    "drop_down_popup_host": "src/widget/companions/drop_down_popup_host.rs",
    "drop_zone": "src/widget/misc_widgets/drop_zone.rs",
    "dropdown": "src/widget/input_widgets/dropdown.rs",
    "dropdown_menu": "src/widget/menu_toolbar/menu/dropdown_menu.rs",
    "drum_column": "src/widget/misc_widgets/drum_column.rs",
    "editable_combo_box": "src/widget/input_widgets/text_entry/editable_combo_box.rs",
    "email_input": "src/widget/input_widgets/text_entry/lineedit/events.rs",
    "emoji_picker": "src/widget/display_widgets/emoji_picker.rs",
    "empty_state": "src/widget/display_widgets/empty_state.rs",
    "fab": "src/widget/overlay_widgets/fab.rs",
    "file_dialog": "src/widget/dialog/file_dialog.rs",
    "filter_row": "src/widget/companions/filter_row.rs",
    "find_bar": "src/widget/special_widgets/editor/companions/find_bar.rs",
    "find_replace_bar": "src/widget/companions/find_replace_bar.rs",
    "find_replace_dialog": "src/widget/dialog/find_replace_dialog.rs",
    "flex": "src/widget/container_widgets/linear_layouts.rs",
    "floating_label": "src/widget/display_widgets/floating_label.rs",
    "flow_layout": "src/widget/container_widgets/linear_layouts.rs",
    "font_combo_box": "src/widget/input_widgets/font_combo_box.rs",
    "font_dialog": "src/widget/dialog/font_dialog.rs",
    "freeform_shape": "src/widget/special_widgets/freeform_shape/shape.rs",
    "grid": "src/widget/special_widgets/grid.rs",
    "grid_find_bar": "src/widget/view_widgets/data_grid/grid_find_bar.rs",
    "grid_status_bar": "src/widget/companions/grid_status_bar.rs",
    "grid_table": "src/widget/view_widgets/grid_table.rs",
    "grid_view_header": "src/widget/view_widgets/data_grid/header.rs",
    "group_box": "src/widget/container_widgets/groupbox.rs",
    "header_menu": "src/widget/companions/header_menu.rs",
    "hero_animation": "src/widget/media_widgets/hero_animation.rs",
    "image_gallery": "src/widget/view_widgets/image_gallery.rs",
    "image_view": "src/widget/display_widgets/image_view.rs",
    "inplace_editor": "src/widget/input_widgets/inplace_editor.rs",
    "input_dialog": "src/widget/dialog/input_dialog.rs",
    "key_sequence_editor": "src/widget/advanced_widgets/key_sequence_edit.rs",
    "keyboard": "src/widget/input_widgets/keyboard.rs",
    "label": "src/widget/base_widgets/label.rs",
    "layer_panel": "src/widget/companions/layer_panel.rs",
    "lcd_number": "src/widget/display_widgets/lcd_number.rs",
    "legend": "src/widget/companions/legend.rs",
    "line_edit": "src/widget/input_widgets/text_entry/lineedit/events.rs",
    "line_number_gutter": "src/widget/companions/line_number_gutter.rs",
    "list_box": "src/widget/input_widgets/listbox.rs",
    "list_state_host": "src/widget/companions/list_state_host.rs",
    "list_view": "src/widget/view_widgets/list_view.rs",
    "mac_segmented_control": "src/widget/macos/segmented_control.rs",
    "mac_source_list": "src/widget/macos/source_list.rs",
    "mac_stepper": "src/widget/macos/stepper.rs",
    "mac_toolbar": "src/widget/macos/toolbar.rs",
    "mac_window_chrome": "src/widget/macos/window_chrome.rs",
    "markdown_editor": "src/widget/special_widgets/markdown_editor/events.rs",
    "markdown_outline_panel": "src/widget/special_widgets/markdown_editor/outline.rs",
    "markdown_toolbar": "src/widget/special_widgets/markdown_toolbar.rs",
    "masked_edit": "src/widget/input_widgets/text_entry/masked_edit.rs",
    "masonry_layout": "src/widget/container_widgets/masonry_layout.rs",
    "material_navigation_rail": "src/widget/cupertino/material.rs",
    "material_snackbar": "src/widget/cupertino/material.rs",
    "mdi_area": "src/widget/container_widgets/mdiarea.rs",
    "mention": "src/widget/input_widgets/mention.rs",
    "menu": "src/widget/menu_toolbar/menu/menu/events.rs",
    "menu_bar": "src/widget/menu_toolbar/menu/menu_bar.rs",
    "menu_button": "src/widget/menu_toolbar/menu_button.rs",
    "menu_panel": "src/widget/companions/menu_panel.rs",
    "message_box": "src/widget/dialog/message_box.rs",
    "meter": "src/widget/display_widgets/meter.rs",
    "mini_canvas": "src/widget/display_widgets/mini_canvas.rs",
    "mobile_date_picker": "src/widget/misc_widgets/mobile_date_picker.rs",
    "modal_bottom_sheet": "src/widget/dialog/modal_bottom_sheet.rs",
    "multi_select_combo_box": "src/widget/input_widgets/multi_select_combo_box.rs",
    "navigation_drawer": "src/widget/nav_widgets/navigation_drawer.rs",
    "navigation_stack": "src/widget/nav_widgets/navigation_stack.rs",
    "notification_center": "src/widget/special_widgets/notification_center.rs",
    "number_picker": "src/widget/input_widgets/number_picker.rs",
    "otp_input": "src/widget/input_widgets/otp_input.rs",
    "pagination": "src/widget/nav_widgets/pagination.rs",
    "panel": "src/widget/container_widgets/groupbox.rs",
    "password_edit": "src/widget/input_widgets/text_entry/lineedit/events.rs",
    "phone_input": "src/widget/input_widgets/text_entry/lineedit/events.rs",
    "pie_menu": "src/widget/advanced_widgets/pie_menu.rs",
    "playlist_panel": "src/widget/companions/playlist_panel.rs",
    "popover": "src/widget/dialog/popover.rs",
    "popup_window": "src/widget/dialog/popup_window.rs",
    "preset_chip_bar": "src/widget/misc_widgets/preset_chip_bar.rs",
    "progress_bar": "src/widget/display_widgets/progressbar.rs",
    "progress_circle": "src/widget/display_widgets/progress_circle.rs",
    "progress_dialog": "src/widget/dialog/progress_dialog.rs",
    "properties_panel": "src/widget/view_widgets/properties/properties_panel.rs",
    "property_grid": "src/widget/view_widgets/properties/property_grid.rs",
    "query_builder": "src/widget/view_widgets/query_builder.rs",
    "radio_button": "src/widget/base_widgets/radiobutton.rs",
    "range_preset_bar": "src/widget/misc_widgets/date_range_picker.rs",
    "range_slider": "src/widget/input_widgets/range_slider.rs",
    "rating": "src/widget/display_widgets/rating.rs",
    "refresh_control": "src/widget/overlay_widgets/refresh_control.rs",
    "ribbon_bar": "src/widget/advanced_widgets/ribbon_bar.rs",
    "rich_edit": "src/widget/input_widgets/rich_edit.rs",
    "roller": "src/widget/display_widgets/roller.rs",
    "scroll_area": "src/widget/container_widgets/scrollarea.rs",
    "scroll_bar": "src/widget/display_widgets/scrollbar.rs",
    "search_bar": "src/widget/input_widgets/text_entry/search_bar.rs",
    "search_box": "src/widget/input_widgets/text_entry/search_box.rs",
    "segmented_button": "src/widget/misc_widgets/segmented_button.rs",
    "segmented_control": "src/widget/special_widgets/segmented_control.rs",
    "shape_canvas": "src/widget/special_widgets/freeform_shape/shape.rs",
    "shortcut_editor": "src/widget/input_widgets/shortcut_editor.rs",
    "signature_pad": "src/widget/special_widgets/signature_pad.rs",
    "slider": "src/widget/display_widgets/slider.rs",
    "snackbar": "src/widget/special_widgets/snackbar.rs",
    "speed_dial": "src/widget/companions/speed_dial.rs",
    "spin_box": "src/widget/input_widgets/spinbox.rs",
    "spinner": "src/widget/display_widgets/spinner.rs",
    "splash_screen": "src/widget/overlay_widgets/splash_screen.rs",
    "split_button": "src/widget/special_widgets/split_button.rs",
    "split_layout": "src/widget/container_widgets/splitter.rs",
    "splitter": "src/widget/container_widgets/splitter.rs",
    "stacked_widget": "src/widget/container_widgets/stackedwidget.rs",
    "status_bar": "src/widget/menu_toolbar/status_bar.rs",
    "stepper": "src/widget/container_widgets/stepper.rs",
    "step_strip": "src/widget/companions/step_strip.rs",
    "summary_row": "src/widget/companions/summary_row.rs",
    "swatch": "src/widget/companions/swatch.rs",
    "swipe_actions": "src/widget/companions/swipe_actions.rs",
    "swipe_to_dismiss": "src/widget/overlay_widgets/swipe_to_dismiss.rs",
    "switch": "src/widget/display_widgets/switch.rs",
    "tab_bar": "src/widget/advanced_widgets/tab_bar.rs",
    "tab_view": "src/widget/nav_widgets/tab_view.rs",
    "tab_widget": "src/widget/container_widgets/tabwidget.rs",
    "table": "src/widget/view_widgets/table_widget/widget.rs",
    "table_widget": "src/widget/view_widgets/table_widget/widget.rs",
    "tag": "src/widget/display_widgets/tag.rs",
    "tag_group": "src/widget/display_widgets/tag_group.rs",
    "tag_input": "src/widget/input_widgets/tag_input.rs",
    "text_area": "src/widget/input_widgets/textarea/events.rs",
    "text_edit": "src/widget/input_widgets/textedit/events.rs",
    "time_edit": "src/widget/advanced_widgets/time_edit.rs",
    "time_picker": "src/widget/advanced_widgets/time_edit.rs",
    "timeline_widget": "src/widget/special_widgets/timeline_widget.rs",
    "toast": "src/widget/special_widgets/toast/single.rs",
    "toast_host": "src/widget/companions/toast_host.rs",
    "toast_stack": "src/widget/special_widgets/toast/stack.rs",
    "toggle_button": "src/widget/base_widgets/toggle_button.rs",
    "tool_bar": "src/widget/menu_toolbar/tool_bar.rs",
    "tool_box": "src/widget/container_widgets/toolbox.rs",
    "tool_button": "src/widget/menu_toolbar/tool_button.rs",
    "tooltip_manager": "src/widget/companions/tooltip_manager.rs",
    "tree_find_bar": "src/widget/companions/tree_find_bar.rs",
    "tree_table": "src/widget/view_widgets/tree/tree_table.rs",
    "tree_view": "src/widget/view_widgets/tree/tree_view.rs",
    "virtual_list": "src/widget/view_widgets/virtual_list.rs",
    "virtual_table": "src/widget/view_widgets/virtual_table/widget.rs",
    "window": "src/widget/window.rs",
    "wizard_dialog": "src/widget/dialog/wizard.rs",
    "wrap_layout": "src/widget/container_widgets/linear_layouts.rs",
    "zoom_pan_controller": "src/widget/companions/zoom_pan.rs",
    "zoom_strip": "src/widget/companions/zoom_strip.rs",
    # Plots package controls. They moved out of the root crate into
    # `crates/rust-widgets-plots`, so they are listed here with their real paths; their published
    # names come from `tools/event_published_census_plots.txt` (merged in `read_census`).
    "axis_picker": "crates/rust-widgets-plots/src/companions/axis_picker.rs",
    "bar_chart": "crates/rust-widgets-plots/src/items/bar_chart.rs",
    "chart": "crates/rust-widgets-plots/src/engine/chart_surface/chart.rs",
    "chart3d": "crates/rust-widgets-plots/src/spatial3d/chart3d_widget.rs",
    "chart_crosshair": "crates/rust-widgets-plots/src/engine/chart_surface/chart_crosshair.rs",
    "chart_reference_line":
        "crates/rust-widgets-plots/src/engine/chart_surface/chart_reference_line.rs",
    "compass_rose": "crates/rust-widgets-plots/src/meter/compass_rose.rs",
    "counter": "crates/rust-widgets-plots/src/meter/counter.rs",
    "dial": "crates/rust-widgets-plots/src/meter/dial.rs",
    "dial_needle": "crates/rust-widgets-plots/src/meter/dial_needle.rs",
    "gauge": "crates/rust-widgets-plots/src/meter/gauge.rs",
    "heatmap": "crates/rust-widgets-plots/src/items/heatmap.rs",
    "knob": "crates/rust-widgets-plots/src/meter/knob.rs",
    "line_chart": "crates/rust-widgets-plots/src/items/line_chart.rs",
    "mini_chart": "crates/rust-widgets-plots/src/items/mini_chart.rs",
    "parasite_plot": "crates/rust-widgets-plots/src/figure/parasite_plot_widget.rs",
    "pie_chart": "crates/rust-widgets-plots/src/polar/pie_chart.rs",
    "plot2d": "crates/rust-widgets-plots/src/engine/plot2d_widget.rs",
    "plot_figure": "crates/rust-widgets-plots/src/figure/plot_figure_widget.rs",
    "plot_legend": "crates/rust-widgets-plots/src/capability/part_controls.rs",
    "polar_chart": "crates/rust-widgets-plots/src/polar/polar_chart.rs",
    "radar_chart": "crates/rust-widgets-plots/src/polar/radar_chart.rs",
    "range_gauge": "crates/rust-widgets-plots/src/meter/range_gauge.rs",
    "rotary_wheel": "crates/rust-widgets-plots/src/meter/rotary_wheel.rs",
    "scale_slider": "crates/rust-widgets-plots/src/meter/scale_slider.rs",
    "sparkline": "crates/rust-widgets-plots/src/items/sparkline.rs",
    "thermometer": "crates/rust-widgets-plots/src/meter/thermometer.rs",
}

STRUCT_IMPL: dict[str, str] = {
    "about_dialog": "AboutDialog",
    "accordion": "Accordion",
    "action": "Action",
    "adaptive_scaffold": "AdaptiveScaffold",
    "alert_dialog": "AlertDialog",
    "animated_image": "AnimatedImage",
    "app_bar": "AppBar",
    "arc": "Arc",
    "auto_complete_edit": "AutoCompleteEdit",
    "avatar": "Avatar",
    "axis_picker": "AxisPicker",
    "badge": "Badge",
    "banner": "Banner",
    "bar_chart": "BarChart",
    "barcode_scanner": "BarcodeScanner",
    "bezier_curve_editor": "BezierCurveEditor",
    "bottom_navigation_bar": "BottomNavigationBar",
    "bottom_sheet": "BottomSheet",
    "breadcrumb": "Breadcrumb",
    "button": "Button",
    "calendar": "Calendar",
    "calendar_mark_layer": "CalendarMarkLayer",
    "canvas": "Canvas",
    "carousel": "Carousel",
    "cascader": "Cascader",
    "chart": "ChartWidget",
    "chart_crosshair": "ChartCrosshair",
    "chart_data_table": "ChartDataTable",
    "chart_reference_line": "ChartReferenceLine",
    "chart_tooltip": "ChartTooltip",
    "check_box": "CheckBox",
    "chip": "Chip",
    "chip_input": "ChipInput",
    "clock": "Clock",
    "code_editor": "CodeEditor",
    "collapsible_pane": "CollapsiblePane",
    "color_dialog": "ColorDialog",
    "color_history": "ColorHistory",
    "column_chooser": "ColumnChooser",
    "color_picker": "ColorPicker",
    "color_well": "ColorWell",
    "combo_box": "ComboBox",
    "command_link": "CommandLink",
    "command_palette": "CommandPalette",
    "command_palette_host": "CommandPaletteHost",
    "confirm_dialog": "ConfirmDialog",
    "context_menu": "Menu",
    "cupertino_alert_dialog": "CupertinoAlertDialog",
    "cupertino_date_picker": "CupertinoDatePicker",
    "cupertino_navigation_bar": "CupertinoNavigationBar",
    "cupertino_segmented_control": "CupertinoSegmentedControl",
    "cupertino_slider": "CupertinoSlider",
    "cupertino_switch": "CupertinoSwitch",
    "data_grid": "DataGrid",
    "data_view": "VirtualList",
    "date_edit": "DateEdit",
    "date_range_picker": "DateRangePicker",
    "date_time_edit": "DateTimeEdit",
    "dial": "Dial",
    "dialog": "Dialog",
    "dock_area": "DockArea",
    "dock_widget": "DockWidget",
    "drag_ghost_layer": "DragGhostLayer",
    "drop_down_popup_host": "DropDownPopupHost",
    "drop_zone": "DropZone",
    "dropdown": "Dropdown",
    "dropdown_menu": "DropdownMenu",
    "drum_column": "DrumColumn",
    "editable_combo_box": "EditableComboBox",
    "email_input": "LineEdit",
    "emoji_picker": "EmojiPicker",
    "empty_state": "EmptyState",
    "fab": "FAB",
    "file_dialog": "FileDialog",
    "filter_row": "FilterRow",
    "find_bar": "FindBar",
    "find_replace_bar": "FindReplaceBar",
    "find_replace_dialog": "FindReplaceDialog",
    "flex": "Flex",
    "floating_label": "FloatingLabel",
    "flow_layout": "FlowLayout",
    "font_combo_box": "FontComboBox",
    "font_dialog": "FontDialog",
    "freeform_shape": "FreeformShapeWidget",
    "gauge": "Gauge",
    "grid": "GridWidget",
    "grid_find_bar": "GridFindBar",
    "grid_status_bar": "GridStatusBar",
    "grid_table": "GridTableWidget",
    "grid_view_header": "GridViewHeader",
    "group_box": "GroupBox",
    "header_menu": "HeaderMenu",
    "heatmap": "Heatmap",
    "hero_animation": "HeroAnimation",
    "image_gallery": "ImageGallery",
    "image_view": "ImageView",
    "inplace_editor": "InplaceEditor",
    "input_dialog": "InputDialog",
    "key_sequence_editor": "KeySequenceEdit",
    "keyboard": "Keyboard",
    "label": "Label",
    "layer_panel": "LayerPanel",
    "lcd_number": "LCDNumber",
    "legend": "Legend",
    "line_chart": "LineChart",
    "line_edit": "LineEdit",
    "line_number_gutter": "LineNumberGutter",
    "list_box": "ListBox",
    "list_state_host": "ListStateHost",
    "list_view": "ListView",
    "mac_segmented_control": "MacSegmentedControl",
    "mac_source_list": "MacSourceList",
    "mac_stepper": "MacStepper",
    "mac_toolbar": "MacToolbar",
    "mac_window_chrome": "MacWindowChrome",
    "markdown_editor": "MarkdownEditor",
    "markdown_outline_panel": "MarkdownOutlinePanel",
    "markdown_toolbar": "MarkdownToolbar",
    "masked_edit": "MaskedEdit",
    "masonry_layout": "MasonryLayout",
    "material_navigation_rail": "MaterialNavigationRail",
    "material_snackbar": "MaterialSnackbar",
    "mdi_area": "MdiArea",
    "mention": "Mention",
    "menu": "Menu",
    "menu_bar": "MenuBar",
    "menu_button": "MenuButton",
    "menu_panel": "MenuPanel",
    "message_box": "MessageBox",
    "meter": "Meter",
    "mini_canvas": "MiniCanvas",
    "mini_chart": "MiniChart",
    "mobile_date_picker": "MobileDatePicker",
    "modal_bottom_sheet": "ModalBottomSheet",
    "multi_select_combo_box": "MultiSelectComboBox",
    "navigation_drawer": "NavigationDrawer",
    "navigation_stack": "NavigationStack",
    "notification_center": "NotificationCenter",
    "number_picker": "NumberPicker",
    "otp_input": "OtpInput",
    "pagination": "Pagination",
    "panel": "GroupBox",
    "password_edit": "LineEdit",
    "phone_input": "LineEdit",
    "pie_chart": "PieChart",
    "pie_menu": "PieMenu",
    "playlist_panel": "PlaylistPanel",
    "popover": "Popover",
    "popup_window": "PopupWindow",
    "preset_chip_bar": "PresetChipBar",
    "progress_bar": "ProgressBar",
    "progress_circle": "ProgressCircle",
    "progress_dialog": "ProgressDialog",
    "properties_panel": "PropertiesPanel",
    "property_grid": "PropertyGrid",
    "query_builder": "QueryBuilder",
    "radar_chart": "RadarChart",
    "radio_button": "RadioButton",
    "range_preset_bar": "RangePresetBar",
    "range_slider": "RangeSlider",
    "rating": "Rating",
    "refresh_control": "RefreshControl",
    "ribbon_bar": "RibbonBar",
    "rich_edit": "RichEdit",
    "roller": "Roller",
    "scroll_area": "ScrollArea",
    "scroll_bar": "ScrollBar",
    "search_bar": "SearchBar",
    "search_box": "SearchBox",
    "segmented_button": "SegmentedButton",
    "segmented_control": "SegmentedControl",
    "shape_canvas": "ShapeCanvas",
    "shortcut_editor": "ShortcutEditor",
    "signature_pad": "SignaturePad",
    "slider": "Slider",
    "snackbar": "Snackbar",
    "sparkline": "Sparkline",
    "speed_dial": "SpeedDial",
    "spin_box": "SpinBox",
    "spinner": "Spinner",
    "splash_screen": "SplashScreen",
    "split_button": "SplitButton",
    "split_layout": "Splitter",
    "splitter": "Splitter",
    "stacked_widget": "StackedWidget",
    "status_bar": "StatusBar",
    "stepper": "Stepper",
    "step_strip": "StepStrip",
    "summary_row": "SummaryRow",
    "swatch": "Swatch",
    "swipe_actions": "SwipeActions",
    "swipe_to_dismiss": "SwipeToDismiss",
    "switch": "Switch",
    "tab_bar": "TabBar",
    "tab_view": "TabView",
    "tab_widget": "TabWidget",
    "table": "TableWidget",
    "table_widget": "TableWidget",
    "tag": "Tag",
    "tag_group": "TagGroup",
    "tag_input": "TagInput",
    "text_area": "TextArea",
    "text_edit": "TextEdit",
    "time_edit": "TimeEdit",
    "time_picker": "TimeEdit",
    "timeline_widget": "TimelineWidget",
    "toast": "Toast",
    "toast_host": "ToastHost",
    "toast_stack": "ToastStack",
    "toggle_button": "ToggleButton",
    "tool_bar": "ToolBar",
    "tool_box": "ToolBox",
    "tool_button": "ToolButton",
    "tooltip_manager": "TooltipManager",
    "tree_find_bar": "TreeFindBar",
    "tree_table": "TreeTable",
    "tree_view": "TreeView",
    "virtual_list": "VirtualList",
    "virtual_table": "VirtualTable",
    "window": "Window",
    "wizard_dialog": "WizardDialog",
    "wrap_layout": "WrapLayout",
    "zoom_pan_controller": "ZoomPanController",
    "zoom_strip": "ZoomStrip",
    # Plots package structs not already listed above.
    "chart3d": "Chart3D",
    "compass_rose": "CompassRose",
    "counter": "Counter",
    "dial_needle": "DialNeedle",
    "knob": "Knob",
    "parasite_plot": "ParasitePlot",
    "plot2d": "Plot2D",
    "plot_figure": "PlotFigure",
    "plot_legend": "PlotLegendControl",
    "polar_chart": "PolarChart",
    "range_gauge": "RangeGauge",
    "rotary_wheel": "RotaryWheel",
    "scale_slider": "ScaleSlider",
    "thermometer": "Thermometer",
}


# Controls that publish events and have **not** implemented `event_signal_dyn`, with the reason.
# Every one of these is a named wire that `connect_event` accepts and nothing emits, so this is a
# to-do list rather than an exemption table: it may only shrink.
#
# Bulk conversion is deliberately not done here. Each arm has to know which of a control's Rust
# signals backs the published name, and a wrong arm is worse than no arm (it would report a wire
# as live and never fire). Converting them is a per-control task whose evidence is each
# control's own signal fields.
# Controls that resolve by **forwarding** to another control instead of listing arms, keyed by the
# control they forward to.
#
# `CupertinoSwitch` is a newtype over `Switch`: all behaviour, signals included, is delegated, so it
# has no `match` arms of its own. Without this table the gate would read its (empty) arm set and
# report every published name as unresolved — a false failure whose printed remedy ("add the missing
# arm") would have duplicated `Switch`'s arms into the wrapper, where they would go stale.
#
# The delegate target must itself be in `CONVERTED`: forwarding to an unconverted control resolves
# nothing, and that is exactly the mistake this table has to be able to catch.
DELEGATES: dict[str, str] = {
    "cupertino_switch": "switch",
    # `RangeGauge` is a thin wrapper over `Gauge` (principle #49) and forwards every dyn wire
    # through `<Gauge as Widget>::event_signal_dyn`; it has no arms of its own.
    "range_gauge": "gauge",
}

# Converted controls that live outside the root crate, keyed by control.
#
# `WEB-001` moved the web widgets into `crates/rust-widgets-suites/src/webview`, which owns its capability
# table. The census is generated from the root crate's `properties.rs`, so these controls are
# absent from it, and reading them out of the census would be reading the wrong crate's answer.
# The row therefore names the source file, the struct, and the capability constant that publishes
# the names — the same three facts the root-crate rows get from `CONVERTED` + `STRUCT_IMPL` +
# `CENSUS`, taken from the crate that owns them rather than dropped from the check.
#
# Dropping them would have been the quiet failure this gate exists to prevent: the three controls
# publish 24 event names between them and would simply stop being audited.
EXTERNAL: dict[str, tuple[str, str, str]] = {
    "web_engine_view": (
        "crates/rust-widgets-suites/src/webview/web_engine.rs",
        "WebEngineView",
        "WEB_ENGINE_VIEW_EVENTS",
    ),
    "web_find_bar": (
        "crates/rust-widgets-suites/src/webview/find_bar.rs",
        "WebFindBar",
        "WEB_FIND_BAR_EVENTS",
    ),
    "page_find_bar": (
        "crates/rust-widgets-suites/src/webview/find_bar.rs",
        "WebFindBar",
        "WEB_FIND_BAR_EVENTS",
    ),
    "web_history_panel": (
        "crates/rust-widgets-suites/src/webview/web_history_panel.rs",
        "WebHistoryPanel",
        "WEB_HISTORY_PANEL_EVENTS",
    ),
}

EXTERNAL_CAPABILITY_SOURCE = REPO / "crates/rust-widgets-suites/src/webview/capability.rs"

NOT_YET_CONVERTED_REASON = (
    "`event_signal_dyn` is unimplemented, so `forward_all` wires none of its names. "
    "`unwired_events_for` reports the whole shortfall, so the gap is visible rather than silent."
)

# Controls that publish events but have not implemented `event_signal_dyn`, mapped to the reason
# the gap is accepted. Empty is the intended resting state: every publishing control in the root
# crate is converted. Adding a row is a deliberate decision, not a place to park a new control.
NOT_YET_CONVERTED: dict[str, str] = {}

CENSUS = REPO / "tools/event_published_census.txt"
# The plots package owns a separate capability table, so its census is a separate file. It is
# merged into `read_census` rather than appended to the root census, which `derive_event_payloads.py`
# and `check_event_payload_types.py` resolve against root-crate signals only.
PLOTS_CENSUS = REPO / "tools/event_published_census_plots.txt"

# The one table of alias identity, read out of the crate instead of restated here.
#
# A gate that keeps its own copy of an alias proves the copy, not the crate. `capability.rs` holds
# `ALIAS_OF` (rows of alias / canonical / struct / file) as the single source, and the crate reads
# it through `canonical_of` / `aliases_of`; this parser is the tooling side of the same table.
ALIAS_SOURCE = REPO / "src/widget/capability.rs"
ALIAS_MARKER = "ALIAS_OF: &[AliasRow]"
ALIAS_ROW_RE = re.compile(r"AliasRow\s*\{(.*?)\}", re.S)
ALIAS_FIELD_RE = re.compile(r'(\w+)\s*:\s*"([^"]*)"')


def read_census_file(path: pathlib.Path) -> dict[str, list[str]]:
    """One census file as control -> published event names.

    A census row may end with `[alias_of=<canonical>]`; the annotation describes the control's
    identity, not a published name, so it is removed before the event list is split.
    """
    published: dict[str, list[str]] = {}
    for line in path.read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        annotation = line.find("[")
        if annotation != -1:
            line = line[:annotation]
        control, _, rest = line.partition(":")
        published[control.strip()] = [name.strip() for name in rest.split(",") if name.strip()]
    return published


def read_census() -> dict[str, list[str]]:
    """control -> published event names, from the root census and the plots census."""
    published = read_census_file(CENSUS)
    if PLOTS_CENSUS.is_file():
        plots = read_census_file(PLOTS_CENSUS)
        overlap = sorted(set(published) & set(plots))
        if overlap:
            raise ValueError(
                f"{PLOTS_CENSUS.name} repeats control(s) from {CENSUS.name}: {', '.join(overlap)}"
            )
        published.update(plots)
    return published


def read_event_aliases() -> dict[str, str]:
    """alias -> canonical, from the crate's own `EVENT_ALIASES` table in `capability.rs`.

    # Why the gate needs this

    A legacy spelling is *supposed* to stay resolvable: `connect_event` validates a document's
    name through `event_schema_for`, which walks `EVENT_ALIASES` to the published row, and then
    asks `event_signal_dyn` for that name. Treating the alias as "resolved but unpublished"
    would force every rename to break either the document or the gate, which is why the two
    tables are read together here. It is deliberately narrow: the alias only excuses a name
    whose **canonical** form the same control publishes.
    """
    source = ALIAS_SOURCE.read_text()
    start = source.find("EVENT_ALIASES: &[EventAlias]")
    if start == -1:
        return {}
    end = source.find("];", start)
    if end == -1:
        return {}
    block = source[start:end]
    pairs = re.findall(r'alias:\s*"([^"]+)"\s*,\s*canonical:\s*"([^"]+)"', block, re.S)
    return {alias: canonical for alias, canonical in pairs}


def read_alias_registry() -> dict[str, dict[str, str]]:
    """alias -> {alias_of, implementation, file}, from `ALIAS_OF` in `capability.rs`.

    The block is read up to its closing `];` first, so an `AliasRow` quoted in a doc comment
    elsewhere in the file cannot be mistaken for a row.

    Every failure here is raised rather than tolerated, because each one would make the alias
    checks below vacuous — and a vacuous check prints the same green line as a passing one. A
    missing table, a row without all four fields, a duplicated alias and an empty result are all
    reported by name.
    """
    source = ALIAS_SOURCE.read_text()
    start = source.find(ALIAS_MARKER)
    if start == -1:
        raise ValueError(f"{ALIAS_SOURCE.name}: no `{ALIAS_MARKER}` table to read")
    end = source.find("];", start)
    if end == -1:
        raise ValueError(f"{ALIAS_SOURCE.name}: `{ALIAS_MARKER}` is not closed by `];`")
    rows: dict[str, dict[str, str]] = {}
    for body in ALIAS_ROW_RE.findall(source[start:end]):
        fields = dict(ALIAS_FIELD_RE.findall(body))
        missing = {"alias", "alias_of", "implementation", "file"} - fields.keys()
        if missing:
            raise ValueError(
                f"{ALIAS_SOURCE.name}: an AliasRow is missing {', '.join(sorted(missing))}"
            )
        alias = fields["alias"]
        if alias in rows:
            raise ValueError(f"{ALIAS_SOURCE.name}: `{alias}` appears in two AliasRows")
        rows[alias] = fields
    if not rows:
        raise ValueError(f"{ALIAS_SOURCE.name}: `{ALIAS_MARKER}` yielded no parsable row")
    return rows


def external_published_names(const_name: str) -> set[str]:
    """The `name` literals of one `&[EventSchema]` constant in the webview capability table.

    Bracket-matched rather than regex-terminated so a constant that grows a row keeps being read as
    one whole list, and a constant that is missing reports nothing rather than the rest of the file.
    """
    if not EXTERNAL_CAPABILITY_SOURCE.exists():
        return set()
    source = EXTERNAL_CAPABILITY_SOURCE.read_text()
    match = re.search(rf"const\s+{re.escape(const_name)}\s*:[^=]*=\s*&\[", source)
    if match is None:
        return set()
    depth = 0
    for i in range(match.end() - 1, len(source)):
        if source[i] == "[":
            depth += 1
        elif source[i] == "]":
            depth -= 1
            if depth == 0:
                return set(re.findall(r'name:\s*"([a-z0-9_]+)"', source[match.end() : i]))
    return set()


def _struct_impl_body(source: str, struct_name: str) -> str | None:
    """The body of `impl Widget for <struct_name> { ... }`, matched by balanced braces.

    # Why this is brace-matched and why it is scoped to one struct

    The first version of `resolved_names` anchored on a non-greedy match to the first dedented
    closing brace, under `re.S`, and it was wrong in **two** ways, both found by converting the
    second and third controls that share `src/widget/cupertino/core.rs`:

    1. `re.S` lets `.` cross newlines, so the match ran from the first `fn` to the first dedented
       `}`, which could be the *next* control's body — one control's arms were read as another's.
    2. Even with that fixed, the caller passed the whole **file**, so a file with several converted
       controls produced the **union** of their arms. Every control in that file was then compared
       against arms belonging to its neighbours.

    A false failure is worse than no check here, because the remedy this gate prints (add the
    missing arm, or withdraw the name) would have **deleted working arms**. Returning one struct's
    own impl body is what makes the comparison per-control.
    """
    pattern = re.compile(
        r"impl\s+Widget\s+for\s+" + re.escape(struct_name) + r"(?:<[^>]*>)?\s*\{"
    )
    match = pattern.search(source)
    if match is None:
        # A layout owner such as `DockArea` is not a `Widget`: it publishes a capability row and
        # resolves its names from an inherent `event_signal_dyn` (C-001). Reading that block is
        # the same per-struct scoping, applied to the owner shape the crate documents.
        pattern = re.compile(r"impl\s+" + re.escape(struct_name) + r"(?:<[^>]*>)?\s*\{")
        match = pattern.search(source)
    if match is None:
        return None
    open_at = match.end() - 1
    depth = 0
    for i in range(open_at, len(source)):
        if source[i] == "{":
            depth += 1
        elif source[i] == "}":
            depth -= 1
            if depth == 0:
                return source[open_at:i]
    return None


def _dynamic_bodies(region: str) -> list[str]:
    """Every `event_signal_dyn` body in `region`, matched by balanced braces."""
    bodies: list[str] = []
    for start in re.finditer(r"fn event_signal_dyn\(", region):
        open_at = region.find("{", start.end())
        if open_at == -1:
            continue
        depth = 0
        for i in range(open_at, len(region)):
            if region[i] == "{":
                depth += 1
            elif region[i] == "}":
                depth -= 1
                if depth == 0:
                    bodies.append(region[open_at : i + 1])
                    break
    return bodies


def resolved_names(source: str, struct_name: str | None = None) -> set[str]:
    """The event-name literals a control's `event_signal_dyn` matches on.

    Only string literals in the `match` arms are counted, which is what distinguishes a delivered
    arm from a comment or a doc example mentioning the same name.

    When `struct_name` is given the read is scoped to that control's own `impl Widget` block, so a
    file holding several converted controls does not report the union of their arms. When it is
    `None` the whole source is scanned, which is right for a single-control file and is what the
    injection path uses.
    """
    region = source if struct_name is None else _struct_impl_body(source, struct_name)
    if region is None:
        return set()
    names: set[str] = set()
    for body in _dynamic_bodies(region):
        # Every arm's **first** alternative counts too: an arm may spell a legacy name
        # alongside the canonical one (`"line_crossed" | "on_line_crossed" =>`). Matching only
        # the literal immediately before `=>` saw the second spelling and missed the first,
        # which is exactly the direction this gate exists to catch — a published name whose
        # arm is invisible to it reads as "does not resolve".
        for arm in _ARM_NAMES.finditer(body):
            names.update(re.findall(r'"([a-z0-9_]+)"', arm.group(1)))
    return names


_ARM_NAMES = re.compile(r'^\s*((?:"[a-z0-9_]+"\s*\|\s*)*"[a-z0-9_]+")\s*=>', re.M)
_REF_NAME = re.compile(r'EventSignalRef::(?:mapped|unit)\(\s*"([a-z0-9_]+)"')


def declared_name_mismatches(
    source: str, struct_name: str | None = None
) -> list[tuple[list[str], str, int]]:
    """Arms whose `EventSignalRef` declares a name the arm does not match on.

    # Why this is a separate check from `resolved_names`

    `resolved_names` reads the arm literals only. The `EventSignalRef` built inside the arm carries
    its **own** `&'static str`, and `EventSignalBinder::wire_one` refuses a reference that declares a
    name other than the one it was asked for — deliberately, so a copy-paste mistake wires nothing
    instead of wiring the wrong signal. An arm whose declared name disagrees with its own pattern is
    therefore valid-but-inert: `forward_all` walks the published names, the arm resolves, and the
    wire is then dropped. `video_player` had exactly this on `on_chapter_entered` (declared
    `chapter_entered`), which is why this check exists rather than a comment asking for care.
    """
    region = source if struct_name is None else _struct_impl_body(source, struct_name)
    if region is None:
        return []
    found: list[tuple[list[str], str, int]] = []
    for body in _dynamic_bodies(region):
        arms = list(_ARM_NAMES.finditer(body))
        for index, arm in enumerate(arms):
            stop = arms[index + 1].start() if index + 1 < len(arms) else len(body)
            reference = _REF_NAME.search(body, arm.end(), stop)
            if reference is None:
                continue
            names = re.findall(r'"([a-z0-9_]+)"', arm.group(1))
            if reference.group(1) not in names:
                found.append((names, reference.group(1), arm.start()))
    return found


def main() -> int:
    inject = None
    inject_unconverted = None
    for argument in sys.argv[1:]:
        if argument.startswith("--inject="):
            inject = argument.split("=", 1)[1]
        elif argument.startswith("--inject-unconverted="):
            inject_unconverted = argument.split("=", 1)[1]

    try:
        aliases = read_alias_registry()
        event_aliases = read_event_aliases()
    except ValueError as error:
        print(f"❌ {error}")
        return 1

    published = read_census()
    failures: list[str] = []
    checked = 0
    converted_set = set(CONVERTED)
    if inject_unconverted is not None:
        # Self-test for direction 2: a publishing control that is neither converted nor accepted
        # must fail. Without this, the branch could only be exercised by a real regression.
        if not published.get(inject_unconverted):
            print(
                f"❌ --inject-unconverted={inject_unconverted}: no publishing control of that "
                "name"
            )
            return 1
        if inject_unconverted not in converted_set:
            print(
                f"❌ --inject-unconverted={inject_unconverted}: the control is not in CONVERTED, "
                "so the injection changes nothing"
            )
            return 1
        converted_set.discard(inject_unconverted)
    converted = sorted(converted_set)
    unconverted = sorted(
        control
        for control, names in published.items()
        if names and control not in converted_set
    )

    # Direction 0: the alias registry and this table must name one identity each.
    #
    # Checked before the arms for two reasons. An alias whose canonical row is not converted has
    # no arm set to compare against, and an alias missing from `CONVERTED` would land in direction
    # 2 below — reported as a control nobody decided about, which is the exact gap W-08 recorded.
    for alias, row in sorted(aliases.items()):
        canonical = row["alias_of"]
        if canonical not in CONVERTED:
            failures.append(
                f"{alias}: the alias registry names `{canonical}` as its control, which is not "
                "converted — the alias has no arms to resolve against"
            )
            continue
        if alias not in CONVERTED:
            failures.append(
                f"{alias}: `capability.rs` names it an alias of `{canonical}` but it is not in "
                "CONVERTED, so nothing checks that its published names resolve"
            )
            continue
        if CONVERTED[alias] != row["file"]:
            failures.append(
                f"{alias}: CONVERTED says `{CONVERTED[alias]}`, the alias registry says "
                f"`{row['file']}`"
            )
        if CONVERTED[canonical] != row["file"]:
            failures.append(
                f"{alias}: the alias registry implements it in `{row['file']}`, but `{canonical}` "
                f"is recorded in `{CONVERTED[canonical]}`"
            )
        if STRUCT_IMPL.get(alias) != row["implementation"]:
            failures.append(
                f"{alias}: the alias registry names the struct `{row['implementation']}`, "
                f"STRUCT_IMPL names `{STRUCT_IMPL.get(alias, '<none>')}`"
            )
        if STRUCT_IMPL.get(canonical) != row["implementation"]:
            failures.append(
                f"{alias}: the alias registry says it shares `{row['implementation']}` with "
                f"`{canonical}`, whose STRUCT_IMPL row is "
                f"`{STRUCT_IMPL.get(canonical, '<none>')}`"
            )

    # The arms belong to the struct, not to the row. `LineEdit::event_signal_dyn` resolves
    # `text_changed`, which `line_edit` publishes and `email_input` does not; comparing an alias
    # row against its own names alone would report four dead arms and print a remedy ("withdraw
    # the name") that would delete the canonical row's live ones. What a struct may resolve is
    # therefore everything the rows sharing it publish.
    published_by_impl: dict[tuple[str, str | None], set[str]] = {}
    for control, relative in CONVERTED.items():
        key = (relative, STRUCT_IMPL.get(control))
        published_by_impl.setdefault(key, set()).update(published.get(control, []))

    for control, relative in sorted(CONVERTED.items()):
        path = REPO / relative
        if not path.exists():
            failures.append(f"{control}: {relative} does not exist")
            continue
        declared = set(published.get(control, []))
        if not declared:
            failures.append(f"{control}: the census publishes no events for it")
            continue
        arm_source = path.read_text()

        # A delegating control resolves by forwarding, so its own impl has no arms. The gate
        # checks the *forward* instead: the body must call the delegate's `event_signal_dyn`, and
        # the delegate must itself be converted — forwarding to an unconverted control resolves
        # nothing, which is the same silent failure in a new shape.
        delegate = DELEGATES.get(control)
        if delegate is not None:
            if delegate not in CONVERTED:
                failures.append(
                    f"{control}: forwards to `{delegate}`, which is not a converted control, so "
                    "the forward resolves nothing"
                )
                continue
            if not re.search(r"(?:\.|::)\s*event_signal_dyn\s*\(", arm_source):
                failures.append(
                    f"{control}: is listed as forwarding to `{delegate}` but its "
                    "`event_signal_dyn` does not call through to one"
                )
            # `declared` is checked against the delegate's own resolution, which the delegate's
            # own iteration already validates, so nothing further is compared here.
            checked += 1
            continue

        if inject is not None and inject.startswith(f"{control}."):
            injected = inject.split(".", 1)[1]
            # Pretend the arm is absent by renaming its literal in the text this reads.
            #
            # The replacement must be a *bare* name: the arm reads
            # `"action_pressed" => ...`, not `"empty_state.action_pressed" => ...`. The first
            # version of this line interpolated the whole `--inject=<control>.<event>` string, so
            # it matched nothing and injection silently passed — a green result from a check that
            # had compared nothing, which is the failure mode the injection mode exists to catch.
            before = arm_source
            arm_source = arm_source.replace(f'"{injected}" =>', '"__injected__" =>', 1)
            if arm_source == before:
                failures.append(
                    f"{control}: --inject={injected} matched no arm literal, so the injection "
                    "could not make the check fail"
                )

        resolved = resolved_names(arm_source, STRUCT_IMPL.get(control))
        checked += 1

        for names, declared_name, _offset in declared_name_mismatches(
            arm_source, STRUCT_IMPL.get(control)
        ):
            failures.append(
                f"{control}: the arm for {names} builds an `EventSignalRef` declaring "
                f"`{declared_name}`, which the binder refuses — the arm resolves and the wire is "
                "dropped"
            )

        for name in sorted(declared - resolved):
            failures.append(
                f"{control}: `{name}` is published but `event_signal_dyn` does not resolve it"
            )
        impl_published = published_by_impl[(relative, STRUCT_IMPL.get(control))]
        legacy = {
            name
            for name in resolved - impl_published
            if event_aliases.get(name) in impl_published
        }
        for name in sorted(resolved - impl_published - legacy):
            failures.append(
                f"{control}: `event_signal_dyn` resolves `{name}`, which neither this control nor "
                "any control sharing its struct publishes — nothing can subscribe to it"
            )

    # Converted controls owned by another crate: the same two comparisons, against that crate's own
    # capability constant instead of the root census (see [`EXTERNAL`]).
    for control, (relative, struct_name, const_name) in sorted(EXTERNAL.items()):
        path = REPO / relative
        if not path.exists():
            failures.append(f"{control}: {relative} does not exist")
            continue
        external_declared = external_published_names(const_name)
        if not external_declared:
            failures.append(
                f"{control}: `{const_name}` names no event in "
                f"{EXTERNAL_CAPABILITY_SOURCE.relative_to(REPO)}, so there is nothing to compare"
            )
            continue
        external_source = path.read_text()
        external_resolved = resolved_names(external_source, struct_name)
        checked += 1

        for names, declared_name, _offset in declared_name_mismatches(external_source, struct_name):
            failures.append(
                f"{control}: the arm for {names} builds an `EventSignalRef` declaring "
                f"`{declared_name}`, which the binder refuses — the arm resolves and the wire is "
                "dropped"
            )
        for name in sorted(external_declared - external_resolved):
            failures.append(
                f"{control}: `{name}` is published but `event_signal_dyn` does not resolve it"
            )
        external_legacy = {
            name
            for name in external_resolved - external_declared
            if event_aliases.get(name) in external_declared
        }
        for name in sorted(external_resolved - external_declared - external_legacy):
            failures.append(
                f"{control}: `event_signal_dyn` resolves `{name}`, which `{const_name}` does not "
                "publish — nothing can subscribe to it"
            )

    # Direction 2: the gap must be named, so it is a fact rather than an impression. A control
    # that publishes events and appears in neither list is a control nobody has decided about,
    # which is exactly how "subscribed successfully and never fires" stays invisible.
    if unconverted:
        print(
            f"unconverted controls (each is a published name no subscription can reach): "
            f"{len(unconverted)}"
        )
        for control in unconverted[:5]:
            print(f"  {control}: {len(published[control])} published name(s)")
        if len(unconverted) > 5:
            print(f"  … and {len(unconverted) - 5} more")
        print(f"  reason for every one: {NOT_YET_CONVERTED_REASON}")
        for control in unconverted:
            reason = NOT_YET_CONVERTED.get(control)
            if reason is None:
                failures.append(
                    f"{control}: publishes {len(published[control])} event(s) but is neither "
                    "converted nor listed in NOT_YET_CONVERTED with a reason"
                )
            else:
                print(f"  {control}: accepted gap — {reason}")

    print(f"converted controls checked: {checked}")
    for control in converted:
        print(f"  {control}: {len(published.get(control, []))} published names")
    print(f"converted controls in other crates: {len(EXTERNAL)}")
    for control, (_relative, _struct, const_name) in sorted(EXTERNAL.items()):
        print(f"  {control}: {len(external_published_names(const_name))} published names ({const_name})")
    print(f"alias identities checked: {len(aliases)}")
    for alias in sorted(aliases):
        print(f"  {alias} -> {aliases[alias]['alias_of']} ({aliases[alias]['implementation']})")

    if failures:
        print()
        print(f"❌ {len(failures)} name(s) disagree between the capability table and the control:")
        for failure in failures:
            print(f"   {failure}")
        print()
        print("   Add the missing arm, or withdraw the name from the capability.")
        return 1

    if inject is not None:
        # An injection that produced no failure means this check is not comparing. Failing here is
        # the point of the mode. The message names both halves so the reader can tell a mistyped
        # control (not in `CONVERTED`) from a mistyped event (no arm to rename).
        control, _, event = inject.partition(".")
        if control not in CONVERTED:
            print(
                f"❌ --inject={inject}: `{control}` is not in CONVERTED, so there was no arm to "
                "remove and nothing was proved"
            )
        else:
            print(
                f"❌ --inject={inject}: `{control}` has no `{event}` arm to remove, so the "
                "injection proved nothing"
            )
        return 1

    print()
    print("✅ every converted control resolves every event name its capability publishes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
