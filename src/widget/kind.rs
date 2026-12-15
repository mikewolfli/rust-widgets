// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget kind enum — discrete categories supported by the widget model layer.

#[cfg(all(feature = "serde", widgets_unstripped))]
use serde::{Deserialize, Serialize};

/// Discrete widget categories supported by the widget model layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(all(feature = "serde", widgets_unstripped), derive(Serialize, Deserialize))]
pub enum WidgetKind {
    /// Top-level window.
    Window,
    /// Secondary window, usually modal, that hosts its own child widgets.
    #[cfg(widgets_unstripped)]
    Dialog,
    /// Modal alert that shows a short message and a fixed set of response buttons.
    #[cfg(widgets_unstripped)]
    MessageBox,
    /// Modal dialog for browsing the filesystem and picking a file.
    #[cfg(widgets_unstripped)]
    FileDialog,
    /// Modal dialog with a color wheel, swatches and RGBA value entry for picking a color.
    ///
    /// kind-role: base — the control registered for this kind is `color_picker`;
    /// the kind name itself has no factory entry (see `color_dialog` alias).
    #[cfg(widgets_unstripped)]
    ColorDialog,
    /// Modal dialog for browsing installed typefaces and picking a font.
    #[cfg(widgets_unstripped)]
    FontDialog,
    /// Modal prompt that collects a single line of text from the user.
    #[cfg(widgets_unstripped)]
    InputDialog,
    /// Modal dialog with a progress bar and a cancel button for long-running work.
    #[cfg(widgets_unstripped)]
    ProgressDialog,
    /// Borderless window that floats above other windows.
    #[cfg(widgets_unstripped)]
    PopupWindow,
    /// Push button that fires its clicked signal when activated.
    Button,
    /// Label with an independent on/off box, used for multi-choice settings.
    CheckBox,
    /// Round choice control, mutually exclusive with the other radio buttons in its group.
    RadioButton,
    /// Non-interactive text display.
    Label,
    /// Single-line text input field.
    LineEdit,
    /// Framed multi-line plain-text editor.
    #[cfg(widgets_unstripped)]
    TextEdit,
    /// Multi-line editor with character and paragraph formatting attributes.
    #[cfg(widgets_unstripped)]
    RichEdit,
    /// Text field with a drop-down list of selectable items.
    ComboBox,
    /// Numeric entry with increment/decrement arrows and a range constraint.
    SpinBox,
    /// Scrollable list from which one or more items can be selected.
    ListBox,
    /// Item view backed by a model with a customizable item delegate.
    #[cfg(widgets_unstripped)]
    ListView,
    /// Item view that presents a model as expandable hierarchical rows.
    #[cfg(widgets_unstripped)]
    TreeView,
    /// Visual fill indicator for the progress of a bounded operation.
    ProgressBar,
    /// Handle dragged along a groove to pick a value from a continuous range.
    Slider,
    /// Thumb on a rail that scrolls a related viewport.
    ScrollBar,
    /// Scrollable container that clips and offsets a larger child widget.
    ScrollArea,
    /// Plain rectangular container used for grouping child widgets.
    ///
    /// kind-role: base — `Panel` is a `pub type` for `GroupBox` under a second
    /// name. In a full build `create_panel` mounts the `panel` factory name, which
    /// reports `WidgetKind::GroupBox`; `Panel` is kept as a distinct variant only
    /// as the always-available kind for a stripped profile, where the `panel` name
    /// is the one `create_panel` mounts.
    ///
    /// It publishes no capability row of its own, so `capability_by_kind(Panel)`
    /// misses and `factory_name_for_kind(Panel)` is answered by the `panel` alias
    /// row in `capability::alias_factory_name` — not by a `Panel`-kinded
    /// capability, because none exists. That alias row is load-bearing:
    /// `theme::apply_active_theme` skips a widget whose factory name is empty, so
    /// without it a `Panel`-kinded widget silently received no theme role.
    Panel,
    /// Container that draws a border or 3D frame around its child.
    ///
    /// kind-role: base — a `Frame` is the drawing shell specialised controls
    /// embed; it publishes no capability of its own.
    Frame,
    /// A single dockable panel that holds one child widget and can sit at a dock edge.
    ///
    /// Alias target: `DockWidget` (`pub type DockPanel = DockWidget`), so this variant names the
    /// same single-panel type under the `panel` spelling. It is **not** a multi-region container
    /// that arranges several panels — an earlier doc comment here described one, which no type in
    /// this crate implements.
    #[cfg(widgets_unstripped)]
    DockPanel,
    /// Frame with a title label drawn over its top border, grouping related controls.
    GroupBox,
    /// Container of tabbed pages in which only the selected page is visible.
    #[cfg(widgets_unstripped)]
    TabWidget,
    /// Draggable divider that splits a container into resizable panes.
    #[cfg(widgets_unstripped)]
    Splitter,
    /// Workspace that hosts multiple independent child windows.
    #[cfg(widgets_unstripped)]
    MdiArea,
    /// Horizontal strip of top-level menu titles.
    #[cfg(widgets_unstripped)]
    MenuBar,
    /// Drop-down list of commands or submenus.
    #[cfg(widgets_unstripped)]
    Menu,
    /// Individual item inside a menu.
    ///
    /// kind-role: child — `MenuItem` rows are created by their owning `Menu`,
    /// never constructed directly from a factory name. It therefore has no
    /// capability row either; `factory_name_for_kind(MenuItem)` resolves through
    /// the `menu_item` alias row in `capability::alias_factory_name`, which the
    /// theme layer needs in order to classify the row at all.
    #[cfg(widgets_unstripped)]
    MenuItem,
    /// Menu opened at the pointer position in response to a secondary click.
    ///
    /// Alias kind: `ContextMenu` is [`Self::Menu`] in its role spelling
    /// (`pub type ContextMenu = Menu`). The resolution lives in exactly one place — the
    /// `ContextMenu` arm of `capability::alias_factory_name`, paired with the
    /// `context_menu` -> `menu` row in `capability::ALIAS_OF` (G-305). That arm is the
    /// fact source; this comment only points at it.
    #[cfg(widgets_unstripped)]
    ContextMenu,
    /// Strip of icon buttons and other controls for quick actions.
    #[cfg(widgets_unstripped)]
    ToolBar,
    /// Strip at the bottom of a window that shows transient status messages.
    #[cfg(widgets_unstripped)]
    StatusBar,
    /// Free-form surface that draws user-supplied shapes.
    #[cfg(widgets_unstripped)]
    Canvas,
    /// Cell-based view that arranges its model into rows and columns.
    #[cfg(widgets_unstripped)]
    Table,
    /// Rectangular layout container that arranges children into cells.
    #[cfg(widgets_unstripped)]
    Grid,
    /// Chart surface widget.
    #[cfg(widgets_unstripped)]
    Chart,
    /// Radar (spider) chart — series plotted over shared dimension axes.
    ///
    /// A separate kind rather than a `Chart` variant: `ChartWidget` plots a value
    /// against its position in an ordered series, while this plots a value against
    /// *which dimension* it belongs to, and draws each series as a closed polygon.
    /// The two data models are not the same shape (see the module docs of
    /// `chart_widgets::radar_chart`), which is the condition rule #80 sets.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    RadarChart,
    /// Heat map — a matrix of values rendered as a grid of coloured cells.
    ///
    /// A separate kind rather than a `Chart` variant because both of its axes are
    /// **categorical**: there is no ordered value axis to interpolate along, the cell at
    /// `(row, column)` *is* the datum, and the colour of that cell is a function of the
    /// value through a colour scale. `ChartWidget`'s model is one value per index, and a
    /// heat map's is one value per coordinate pair — not the same shape (rule #80).
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Heatmap,
    /// Board of columns holding draggable cards.
    ///
    /// A separate kind rather than a `ListView` variant: the model is two-level and
    /// a drag changes both the column and the index (see the module docs of
    /// `chart_widgets::kanban_board`). It is also the first consumer of
    /// `event::dnd`.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    KanbanBoard,
    /// Button that latches between checked and unchecked states when clicked.
    #[cfg(widgets_unstripped)]
    ToggleButton,
    /// List box whose rows carry independent check boxes.
    #[cfg(widgets_unstripped)]
    CheckListBox,
    /// Spin box that edits a floating-point value.
    #[cfg(widgets_unstripped)]
    DoubleSpinBox,
    /// Rotary knob that maps its angle to a bounded value.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Dial,
    /// Multi-page dialog that walks the user through ordered steps.
    #[cfg(widgets_unstripped)]
    Wizard,
    /// Field that opens a calendar popup for selecting a date.
    #[cfg(widgets_unstripped)]
    DatePicker,
    /// Field that opens a popup for selecting a time of day.
    #[cfg(widgets_unstripped)]
    TimePicker,
    /// Field for selecting a combined date and time value.
    #[cfg(widgets_unstripped)]
    DateTimePicker,
    /// Modal dialog for choosing a directory from the filesystem.
    #[cfg(widgets_unstripped)]
    DirectoryDialog,
    /// Single-column virtual scrolling list.
    ///
    /// `DataView` is a type alias for [`VirtualList`](crate::widget::view_widgets::virtual_list),
    /// so it renders one column of model rows and has no display-mode switching.
    #[cfg(widgets_unstripped)]
    DataView,
    /// Shell for choosing a glyph, with the glyph table supplied by the caller.
    ///
    /// Ships no glyph data — this crate bundles no binary assets, and the Unicode
    /// emoji table would dwarf the library. The picker supplies the grid, search,
    /// categories, recents and keyboard navigation; `set_glyphs` supplies the
    /// symbols (see `display_widgets::emoji_picker`).
    #[cfg(widgets_unstripped)]
    EmojiPicker,
    /// Text field that completes `@`-mentions from a candidate list.
    ///
    /// A separate kind from `AutoCompleteEdit`: that control matches its suggestions
    /// against the whole field and replaces all of it, while this completes the
    /// *token before the caret* and supports several mentions in one field (see
    /// `input_widgets::mention`).
    #[cfg(widgets_unstripped)]
    Mention,
    /// Builder that edits a recursive filter as a list of condition rows.
    #[cfg(widgets_unstripped)]
    QueryBuilder,
    /// Two-column editor that lists named properties with an editable value cell.
    #[cfg(widgets_unstripped)]
    PropertyGrid,
    /// Side panel of expandable grouped commands, typically shown alongside a design surface.
    #[cfg(widgets_unstripped)]
    Toolbox,
    /// Container that shows one child page at a time, selected programmatically.
    #[cfg(widgets_unstripped)]
    StackedWidget,
    /// Collapsible section with a clickable header that expands or hides its content.
    #[cfg(widgets_unstripped)]
    CollapsiblePane,
    /// Individual panel that can be detached and re-docked inside a DockPanel.
    #[cfg(widgets_unstripped)]
    DockWidget,
    /// Progress indicator for a background operation.
    ///
    /// Alias target: `ProgressBar` (`pub type ActivityIndicator = ProgressBar`), and that alias is
    /// **not** an animated spinner — it is a plain progress bar whose value the caller advances.
    /// The earlier "Animated indicator" wording promised an animation the type does not have; a
    /// caller wanting a spinner wants [`Self::Spinner`].
    #[cfg(widgets_unstripped)]
    ActivityIndicator,
    /// Month grid for browsing and selecting calendar dates.
    #[cfg(widgets_unstripped)]
    Calendar,
    /// Hierarchical view that lists one column of children per selected branch.
    #[cfg(widgets_unstripped)]
    ColumnView,
    /// Read-only list of the edit commands available in the current undo stack.
    #[cfg(widgets_unstripped)]
    UndoView,
    /// Button styled as a key command link, optionally with an explanatory subtitle.
    #[cfg(widgets_unstripped)]
    CommandLink,
    /// Seven-segment display that renders a numeric string as digit segments.
    #[cfg(widgets_unstripped)]
    LCDNumber,
    /// Combo box populated with the installed typefaces and rendered in each font.
    #[cfg(widgets_unstripped)]
    FontComboBox,
    /// Web engine view widget for displaying web content.
    ///
    /// # Why this is the only `WebEngine*` variant
    ///
    /// The other `WebEngine*` names (`WebEnginePage`, `WebEngineSettings`, …) were
    /// once variants here, marked `kind-role: base`. They were not kinds at all:
    /// each named a newtype wrapper around this view whose `Widget::base()`
    /// forwards to the wrapped view, so `kind()` answered `WebEngineView` for
    /// every one of them. Nothing could ever produce those variants, which made
    /// them orphans (rule #22) — and because `factory_name_for_kind` resolves a
    /// kind through `capability_by_kind`, `create_web_engine_page(..)` silently
    /// produced id `0` rather than a control.
    ///
    /// The wrappers themselves are real and stay: they are the render pipeline's
    /// named symbols for one view. They live in the `rust-widgets-suites` webview group
    /// (`webview/web_engine.rs`), not in this package, and are `#[doc(hidden)]` there; the one
    /// registered canonical name is `web_engine_view` (the `web_view` spelling is an alias).
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    WebEngineView,
    /// Action widget for menu and toolbar actions.
    #[cfg(widgets_unstripped)]
    Action,
    /// Compact button with an icon and optional caption, used on toolbars.
    #[cfg(widgets_unstripped)]
    ToolButton,
    /// Multi-level chooser that walks a path down a tree of options.
    #[cfg(widgets_unstripped)]
    Cascader,
    /// Freeform shape widget — a path-based non-rectangular clickable shape.
    #[cfg(widgets_unstripped)]
    FreeformShape,
    /// Standalone tab bar widget (decoupled from TabWidget).
    #[cfg(widgets_unstripped)]
    TabBar,
    /// Pie menu / radial menu widget.
    #[cfg(widgets_unstripped)]
    PieMenu,
    /// RibbonBar (Office-style ribbon) widget.
    #[cfg(widgets_unstripped)]
    RibbonBar,
    /// Line widget — horizontal or vertical divider line (BLUE13 R2.13).
    Line,
    /// Meter widget — gauge with arc and needle (BLUE13 R2.14).
    Meter,
    /// MiniChart widget — simplified line/bar chart (BLUE13 R2.10).
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    MiniChart,
    /// ImageView widget — displays an Image as a widget (BLUE13 R2.12).
    ImageView,
    /// MiniCanvas widget — simplified drawing surface (BLUE13 R2.11).
    MiniCanvas,
    /// Arc widget — circular progress/indicator (BLUE13 R2.1).
    Arc,
    /// Spinner widget — rotating loading indicator (BLUE13 R2.2).
    Spinner,
    /// Roller widget — scroll-wheel style selector (BLUE13 R2.3).
    Roller,
    /// Dropdown widget — standalone dropdown list selector (BLUE13 R2.4).
    Dropdown,
    /// TextArea widget — multi-line text input (BLUE13 R2.5).
    TextArea,
    /// Keyboard widget — on-screen virtual keyboard (BLUE13 R2.6).
    Keyboard,
    /// Switch/Toggle widget for on/off binary state.
    Switch,
    /// Text field with a leading search icon and a trailing clear button.
    #[cfg(widgets_unstripped)]
    SearchBox,
    /// Compact rounded label that carries a short tag or token, optionally removable.
    #[cfg(widgets_unstripped)]
    Chip,
    /// Small overlay marker carrying a count or status dot, anchored to another widget.
    #[cfg(widgets_unstripped)]
    Badge,
    /// Grey placeholder block shown while the real content is still loading.
    #[cfg(widgets_unstripped)]
    SkeletonLoader,
    /// Round, elevated button that floats over content for the primary page action.
    #[cfg(widgets_unstripped)]
    FAB,
    /// Modal panel that slides up from the bottom edge and can be dragged back down.
    #[cfg(widgets_unstripped)]
    BottomSheet,
    /// Row of tabs fixed along the bottom edge, as used by mobile apps.
    #[cfg(widgets_unstripped)]
    BottomNavigationBar,
    /// Sidebar that slides in from the edge to hold primary navigation entries.
    #[cfg(widgets_unstripped)]
    NavigationDrawer,
    /// Bar pinned to the top of a window that holds the title and primary actions.
    #[cfg(widgets_unstripped)]
    AppBar,
    /// Date picker laid out for touch input rather than a desktop calendar grid.
    #[cfg(widgets_unstripped)]
    MobileDatePicker,
    /// Thin rule that separates adjacent sections of content.
    #[cfg(widgets_unstripped)]
    Divider,
    /// Numeric field flanked by plus and minus buttons that nudge the value by fixed steps.
    #[cfg(widgets_unstripped)]
    Stepper,
    /// Row of selectable stars or icons that records a discrete rating value.
    #[cfg(widgets_unstripped)]
    Rating,
    /// Avatar widget — circular/square user image placeholder with initials fallback.
    #[cfg(widgets_unstripped)]
    Avatar,
    /// EmptyState widget — placeholder shown when a view has no content.
    #[cfg(widgets_unstripped)]
    EmptyState,
    /// Carousel/SwipeView widget — horizontal swipeable page carousel with dot indicators.
    #[cfg(widgets_unstripped)]
    Carousel,
    /// ColorHistory widget — a color history picker with a swatch grid.
    #[cfg(widgets_unstripped)]
    ColorHistory,
    /// ColorWell widget — compact color swatch that shows the current color and emits a signal when clicked.
    #[cfg(widgets_unstripped)]
    ColorWell,
    /// TagInput widget — text input that creates tags/chips on Enter or comma, with removable tags.
    #[cfg(widgets_unstripped)]
    TagInput,
    /// IME preedit text overlay widget for composition text input.
    #[cfg(widgets_unstripped)]
    ImePreedit,
    /// InplaceEditor — an in-place text editing control for table/cell editing.
    #[cfg(widgets_unstripped)]
    InplaceEditor,
    /// QRCode widget — displays a deterministic QR code pattern from a data string.
    #[cfg(widgets_unstripped)]
    QRCode,
    /// MasonryLayout widget — a Pinterest-style waterfall grid layout.
    #[cfg(widgets_unstripped)]
    MasonryLayout,
    /// CupertinoSwitch — iOS-style switch.
    ///
    /// It **does** have its own capability row and constructor
    /// (`cupertino_switch_capability` / `create_cupertino_switch`), and `switch_capability`
    /// deliberately does not alias it. An earlier comment here claimed the kind was reported by
    /// `switch` with iOS styling and that "there is no separate constructor" — both false.
    #[cfg(widgets_unstripped)]
    CupertinoSwitch,
    /// MaterialSnackbar — Material Design snackbar notification.
    #[cfg(widgets_unstripped)]
    MaterialSnackbar,
    /// AdaptiveScaffold — cross-platform adaptive scaffold with AppBar + content + bottom nav.
    #[cfg(widgets_unstripped)]
    AdaptiveScaffold,
    /// WizardDialog — step-by-step wizard control with back/next/finish navigation.
    #[cfg(widgets_unstripped)]
    WizardDialog,
    /// SafeArea — mobile safe area widget that insets content to avoid notches, status bars, and home indicators.
    #[cfg(widgets_unstripped)]
    SafeArea,
    /// CupertinoAlertDialog — iOS-style alert dialog with title, message, and buttons.
    #[cfg(widgets_unstripped)]
    CupertinoAlertDialog,
    /// CupertinoSlider — iOS-style slider with rounded track and circular knob.
    #[cfg(widgets_unstripped)]
    CupertinoSlider,
    /// MaterialNavigationRail — Material Design side navigation rail for tablets.
    #[cfg(widgets_unstripped)]
    MaterialNavigationRail,
    /// Tooltip — a popup label that appears on hover for context info.
    #[cfg(widgets_unstripped)]
    Tooltip,
    /// SegmentedButton — a horizontal group of selectable segments (Material 3 style).
    ///
    /// Distinct from [`Self::SegmentedControl`]: this one's segments carry an `id` and an icon and
    /// it supports multi-select, whereas `SegmentedControl`'s carry an id and a label and it is
    /// single-select with a sliding indicator. `SegmentedControl` used to report **this** kind,
    /// which made `capability_by_kind` ambiguous between two controls and gave the accessibility
    /// role of a segmented control the answer for a toggle button.
    #[cfg(widgets_unstripped)]
    SegmentedButton,
    /// NavigationStack — a push/pop page navigation container.
    #[cfg(widgets_unstripped)]
    NavigationStack,
    /// ProgressCircle — a circular progress indicator.
    #[cfg(widgets_unstripped)]
    ProgressCircle,
    /// Icon — a widget for rendering simple geometric icon representations.
    #[cfg(widgets_unstripped)]
    Icon,
    /// DropdownMenu — a cascading/linked dropdown selector with item list.
    #[cfg(widgets_unstripped)]
    DropdownMenu,
    /// MaskedEdit — a formatted text input with mask-based input constraints.
    #[cfg(widgets_unstripped)]
    MaskedEdit,
    /// MenuButton — a button that opens a dropdown menu when clicked.
    #[cfg(widgets_unstripped)]
    MenuButton,
    /// Popover — a floating bubble card with an anchor arrow.
    #[cfg(widgets_unstripped)]
    Popover,
    /// AutoCompleteEdit — a text input with auto-completion dropdown.
    #[cfg(widgets_unstripped)]
    AutoCompleteEdit,
    /// MultiSelectComboBox — a combo box that allows multiple selections.
    #[cfg(widgets_unstripped)]
    MultiSelectComboBox,
    /// RangeSlider — a dual-handle range slider for min-max selection.
    #[cfg(widgets_unstripped)]
    RangeSlider,
    /// FloatingLabel — a text input with a floating label (Material Design style).
    #[cfg(widgets_unstripped)]
    FloatingLabel,
    /// FontPreview — a font preview panel for font selection dialogs.
    #[cfg(widgets_unstripped)]
    FontPreview,
    /// CupertinoNavigationBar — iOS-style large title navigation bar.
    #[cfg(widgets_unstripped)]
    CupertinoNavigationBar,
    /// CupertinoSegmentedControl — iOS-style pill-shaped segmented control.
    #[cfg(widgets_unstripped)]
    CupertinoSegmentedControl,
    /// SwipeToDismiss — swipe-to-dismiss/delete gesture container.
    #[cfg(widgets_unstripped)]
    SwipeToDismiss,
    /// TabView — iOS-style segmented tab page view.
    #[cfg(widgets_unstripped)]
    TabView,
    /// SearchBar — iOS-style search bar with cancel button.
    #[cfg(widgets_unstripped)]
    SearchBar,
    /// ShortcutEditor — a keyboard shortcut editor widget.
    #[cfg(widgets_unstripped)]
    ShortcutEditor,
    /// RefreshControl — pull-to-refresh control for scrollable views.
    #[cfg(widgets_unstripped)]
    RefreshControl,
    /// ModalBottomSheet — Material-style modal bottom sheet with drag-to-dismiss.
    #[cfg(widgets_unstripped)]
    ModalBottomSheet,
    /// LineChart — a 2D line chart for visualizing data series.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    LineChart,
    /// Sparkline — a compact inline sparkline chart without axes.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Sparkline,
    /// BarChart — a vertical bar chart for categorical data visualization.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    BarChart,
    /// CandlestickChart — a K-line chart of OHLC bars with indicator overlays.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    CandlestickChart,
    /// VolumeChart — a volume histogram, aligned to a CandlestickChart's bars.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    VolumeChart,
    /// DepthChart — a cumulative bid/ask depth curve.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    DepthChart,
    /// OrderBook — a live bid/ask ladder with sizes at each level.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    OrderBook,
    /// QuoteBoard — a table of instruments with price, change and volume.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    QuoteBoard,
    /// IndicatorChart — a technical-indicator pane (MACD, RSI, KDJ).
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    IndicatorChart,
    /// FindReplaceDialog — a find/replace dialog with text input, toggles, and action buttons.
    #[cfg(widgets_unstripped)]
    FindReplaceDialog,
    /// PropertiesPanel — a categorized property editor panel with grid layout.
    #[cfg(widgets_unstripped)]
    PropertiesPanel,
    /// PieChart — a circular statistical chart with colored sectors.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    PieChart,
    /// CupertinoDatePicker — iOS UIPickerView-style scrolling wheel date picker.
    #[cfg(widgets_unstripped)]
    CupertinoDatePicker,
    /// EditableComboBox — a combo box that allows typing custom values.
    #[cfg(widgets_unstripped)]
    EditableComboBox,
    /// DateRangePicker — a calendar-based date range selection widget.
    #[cfg(widgets_unstripped)]
    DateRangePicker,
    /// AnimatedImage — plays animated images (GIF/APNG/WebP frame sequences).
    #[cfg(widgets_unstripped)]
    AnimatedImage,
    /// HeroAnimation — shared element transition with interpolated position/size/opacity.
    #[cfg(widgets_unstripped)]
    HeroAnimation,
    /// BezierCurveEditor — interactive cubic bezier curve editor for custom easing curves.
    #[cfg(widgets_unstripped)]
    BezierCurveEditor,
    /// LottieWidget — Lottie JSON animation player.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    LottieWidget,
    /// RiveWidget — Rive animation runtime widget.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    RiveWidget,
    /// VideoPlayer — video player widget with playback controls.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    VideoPlayer,
    /// ImageGallery — image gallery/browser with thumbnails.
    #[cfg(widgets_unstripped)]
    ImageGallery,
    /// AudioVisualizer — real-time audio waveform/spectrum visualization.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    AudioVisualizer,
    /// CameraPreview — camera viewfinder preview area with controls.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    CameraPreview,
    /// BarcodeScanner — barcode/QR code scanner viewfinder with detection.
    #[cfg(widgets_unstripped)]
    BarcodeScanner,
    /// GridTable — feature-rich virtualized table with grid lines, headers, sorting, and selection.
    #[cfg(widgets_unstripped)]
    GridTable,
    /// NumberPicker — vertically scrolling digit wheel for numeric selection.
    ///
    /// Distinct from `SpinBox`, which is a typed field with step buttons: a picker
    /// keeps a scroll offset and shows its neighbours, so its interaction is a
    /// drag or a flick rather than a click per increment.
    #[cfg(widgets_unstripped)]
    NumberPicker,
    /// OtpInput — segmented single-character code entry that advances per keystroke.
    #[cfg(widgets_unstripped)]
    OtpInput,
    /// Banner — persistent full-width notice that stays until the user dismisses it.
    #[cfg(widgets_unstripped)]
    Banner,
    /// Pagination — numbered page navigation bar for paged content.
    ///
    /// Holds no content itself; `Carousel` is the control that contains the pages and
    /// changes which one is visible. This is the index for content another control
    /// owns.
    #[cfg(widgets_unstripped)]
    Pagination,
    /// ColorPicker — an inline HSVA colour picker.
    ///
    /// Distinct from `ColorDialog`, which is the modal window that *hosts* a
    /// picker. Conflating the two made the accessibility role, the factory lookup
    /// and the CSS selector all answer "dialog" for a control that is embedded in
    /// a form.
    #[cfg(widgets_unstripped)]
    ColorPicker,
    /// Toast — a single transient notification message.
    ///
    /// `ToastStack` is the container that queues and lays out toasts; this is one
    /// message, which is what a `toast("saved")` call actually creates.
    #[cfg(widgets_unstripped)]
    Toast,
    /// SplashScreen — the startup screen shown while an application initialises.
    ///
    /// Carries a logo, a title and an optional progress indicator, and is dismissed
    /// when the application is ready rather than by user action.
    #[cfg(widgets_unstripped)]
    SplashScreen,
    /// TreeTable — hierarchical rows combined with tabular columns in one view.
    ///
    /// Distinct from `TreeView` (a pure tree) and `Table`/`GridTable` (flat grids):
    /// the rows form a tree with expand/collapse, and each row carries column cells.
    #[cfg(widgets_unstripped)]
    TreeTable,
    /// Breadcrumb — a horizontal navigation trail of segments.
    ///
    /// Distinct from `Panel`, the plain container this control previously reported
    /// as its kind: the two share no behaviour, and conflating them made the
    /// accessibility role and the factory lookup answer "panel" for a navigation
    /// trail. Each trail segment is clickable and emits its id on activation.
    #[cfg(widgets_unstripped)]
    Breadcrumb,
    /// SignaturePad — a touch-friendly freehand drawing surface for capturing
    /// signatures. Records a list of pen strokes with optional smoothing, supports
    /// undo, clear and export to a polyline description.
    #[cfg(widgets_unstripped)]
    SignaturePad,
    /// DropZone — a named drop target that accepts a [`crate::event::dnd::DragPayload`]
    /// filtered by MIME type, emits an accept/commit signal, and renders a hover
    /// highlight while a compatible drag is over it.
    #[cfg(widgets_unstripped)]
    DropZone,
    /// SegmentedControl — a single-select segmented bar whose indicator slides between segments.
    ///
    /// Distinct from [`Self::SegmentedButton`] (see there) and from
    /// [`Self::CupertinoSegmentedControl`], which is the iOS-styled rendition of this control.
    ///
    /// # Why the variant is declared last
    ///
    /// `WidgetKind`'s declaration order reaches further than it looks: it is the iteration order of
    /// several `match`-free scans and, through `kind_canonical_name`, the order names are produced
    /// in. Inserting a variant in the middle therefore reshuffled unrelated controls' rendering —
    /// measured: adding this one next to `SegmentedButton` moved `calendar`'s selected-day highlight
    /// by one column in its snapshot. Appending keeps every previously-declared variant at its old
    /// position, so adding a control cannot rearrange the ones already there.
    #[cfg(widgets_unstripped)]
    SegmentedControl,
    /// Spacer — an empty, invisible area that consumes free space in a linear layout.
    ///
    /// Its whole behaviour is the two layout channels every control already has:
    /// [`Widget::hints`](crate::widget::Widget::hints) says how much room it asks for and
    /// [`Widget::default_layout_params`](crate::widget::Widget::default_layout_params) says
    /// it should absorb the leftover. Painting nothing is the contract, not an omission.
    #[cfg(widgets_unstripped)]
    Spacer,
    /// Center — centres its single content child, optionally at a fraction of the parent.
    #[cfg(widgets_unstripped)]
    Center,
    /// Align — places its single content child at one of nine anchor positions.
    #[cfg(widgets_unstripped)]
    Align,
    /// SizedBox — a box with a fixed width and height.
    #[cfg(widgets_unstripped)]
    SizedBox,
    /// Padding — insets its content child by four independent edge paddings.
    #[cfg(widgets_unstripped)]
    Padding,
    /// Expanded — a child that takes the leftover room along the main axis, weighted.
    #[cfg(widgets_unstripped)]
    Expanded,
    /// Flexible — a child that may shrink to its floor but only grows up to its preferred size.
    #[cfg(widgets_unstripped)]
    Flexible,
    /// IntrinsicWidth — a box whose width is its content's own width.
    #[cfg(widgets_unstripped)]
    IntrinsicWidth,
    /// AspectRatio — a box that derives one extent from the other through a fixed ratio.
    #[cfg(widgets_unstripped)]
    AspectRatio,
    /// Flex — a linear layout that distributes children by weight along one axis.
    #[cfg(widgets_unstripped)]
    Flex,
    /// FlowLayout — places children in reading order, starting a new run when full.
    #[cfg(widgets_unstripped)]
    FlowLayout,
    /// WrapLayout — places fixed-size children and wraps them onto the next run when full.
    ///
    /// Distinct from [`Self::FlowLayout`]: a flow run is sized by its children's own hints and
    /// its direction follows the writing mode, whereas a wrap run is a fixed-size grid of cells
    /// whose line breaking is the control's published configuration.
    #[cfg(widgets_unstripped)]
    WrapLayout,
    /// Tag — a compact pill-shaped label used to categorise or filter content.
    #[cfg(widgets_unstripped)]
    Tag,
    /// A wrapping row of removable tags with aggregated close/selection signals (D2-001).
    #[cfg(widgets_unstripped)]
    TagGroup,
    /// Gauge — a radial dial showing one value against a range.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Gauge,
    /// Clock — an analog clock face showing a time of day.
    #[cfg(widgets_unstripped)]
    Clock,
    /// Accordion — a vertical stack of collapsible sections, one expanded at a time or many.
    #[cfg(widgets_unstripped)]
    Accordion,
    /// AlertDialog — a modal notice with one acknowledging action.
    #[cfg(widgets_unstripped)]
    AlertDialog,
    /// ConfirmDialog — a modal question with an accept and a cancel action.
    #[cfg(widgets_unstripped)]
    ConfirmDialog,
    /// AboutDialog — the standard application-information dialog.
    #[cfg(widgets_unstripped)]
    AboutDialog,
    /// Swatch — a selectable grid of colour cells shared by the colour controls.
    Swatch,
    /// FilterRow — one editor per column that publishes the row's filter conditions.
    FilterRow,
    /// Legend — a checkable series key for charts and canvas hosts.
    Legend,
    /// ChartTooltip — a follow-pointer bubble carrying chart series values.
    ChartTooltip,
    /// TooltipManager — the host pipeline that turns hover into a delayed tooltip.
    TooltipManager,
    /// ZoomPanController — zoom, pan and region-of-interest state for an image view.
    ZoomPanController,
    /// ToastHost — the bounded, expiring queue in front of a toast stack.
    ToastHost,
    /// TileLoader — tile addressing, caching and load results for a map view.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    TileLoader,
    /// ZoomControl — the three-button zoom strip beside a map.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    ZoomControl,
    /// ScaleBar — the metric/imperial distance legend for a map.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    ScaleBar,
    /// Compass — a clickable bearing dial that requests north-up.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    Compass,
    /// TimelineAxis — a date/value axis with pixel conversion and scale changes.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    TimelineAxis,
    /// DependencyEditor — editable predecessor/successor edges for a Gantt chart.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    DependencyEditor,
    /// DiffFileList — the multi-file selector beside a diff viewer.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    DiffFileList,
    /// MarkdownOutlinePanel — a heading outline that navigates a markdown editor.
    MarkdownOutlinePanel,
    /// FindBar — query, match and replacement controls for an editor.
    FindBar,
    /// WebFindBar — the web family's own find bar (searches a page, not an editor buffer).
    // kind-role: external: registered by the `rust-widgets-suites` (webview group) package (plan A), so this
    // package's factory does not carry a constructor for it.
    WebFindBar,
    /// ShapeCanvas — a scene that hosts, selects and orders shapes.
    ShapeCanvas,
    /// KanbanCardView — a real card control for a kanban column.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    KanbanCardView,
    /// KanbanColumnHeader — a real column header with rename, count and WIP limit.
    // kind-role: external: registered by the `rust-widgets-suites` package (or, for
    // `WebEngineView`, by the `rust-widgets-suites` webview group), so this package's factory does not carry a
    // constructor for it.
    KanbanColumnHeader,
    /// RangePresetBar — quick date-range chips beside a range picker.
    RangePresetBar,
    /// GridViewHeader — a shared table header with sorting, resizing and filtering.
    GridViewHeader,
    /// MenuPanel — a reusable drop-down menu panel a host anchors itself (COMP-A01).
    MenuPanel,
    /// SpeedDial — a floating trigger that fans out its actions (COMP-A02).
    SpeedDial,
    /// SwipeActions — a multi-action background for a swiped row (COMP-A03).
    SwipeActions,
    /// DrawerSectionHeader — the small heading row that groups a drawer's items (COMP-A04).
    DrawerSectionHeader,
    /// LayerPanel — the companion list for a canvas's layers (COMP-I01).
    LayerPanel,
    /// PlaylistPanel — the companion list for a media player's queue (COMP-I03).
    PlaylistPanel,
    /// Form — a validated container that lays out labelled fields and aggregates validity.
    // kind-role: external: registered by the `rust-widgets-suites` package (the `form_widgets`
    // group), so this package's factory does not carry a constructor for it.
    Form,
    /// FormSet — an ordered set of forms with one active page and aggregate validity.
    // kind-role: external: registered by the `rust-widgets-suites` package (the `form_widgets`
    // group), so this package's factory does not carry a constructor for it.
    FormSet,
    /// Plot2D — composable 2D plot container from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Plot2D,
    /// PolarChart — polar plot container from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    PolarChart,
    /// Chart3D — 3D chart container from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Chart3D,
    /// PlotFigure — multi-plot figure container from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    PlotFigure,
    /// ParasitePlot — shared-canvas parasite plot container from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    ParasitePlot,
    /// ScaleSlider — scale ruler slider control from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    ScaleSlider,
    /// RotaryWheel — infinite rotary wheel control from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    RotaryWheel,
    /// Knob — rotary knob control from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Knob,
    /// Counter — numeric +/- counter control from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Counter,
    /// Thermometer — thermometer meter control from the plotting suite.
    #[cfg(widgets_unstripped)]
    // kind-role: external: registered by the `rust-widgets-plots` package, so this
    // package's factory does not carry a constructor for it.
    Thermometer,

}

impl WidgetKind {
    /// The category a designer palette groups this kind under.
    ///
    /// # What the token is, and what it is not
    ///
    /// It is a **grouping label for a palette** — the answer to "which section does a freshly
    /// dropped control belong in?" — not a semantic type, not a permission, and not something a
    /// document stores. It is therefore a stable lower-case ASCII token rather than an enum: a
    /// designer renders the sections it receives, in the order it receives them, and a new token
    /// needs no protocol change (the manifest field carries the string).
    ///
    /// # Where the answer comes from
    ///
    /// The control's own family in this crate (`basic`, `input`, `view`, `container`, `layout`,
    /// `menu`, `navigation`, `dialog`, `window`, `chart`, `media`, `advanced`, `cupertino`,
    /// `overlay`, `companion`, `special`, `misc`), plus `external` for kinds a package registers
    /// rather than this crate. Where a control's family and its purpose disagree — a `Slider` and
    /// a `ScrollBar` are built under `display_widgets` but are inputs to a user — the purpose wins,
    /// because the palette groups by what a user picks the control for.
    ///
    /// The match is exhaustive, so a new variant cannot arrive without a category. The
    /// `cfg(widgets_unstripped)` arms mirror the variant declarations: a stripped profile has no
    /// such kind to categorise.
    pub const fn designer_category(self) -> &'static str {
        match self {
            #[cfg(widgets_unstripped)]
            Self::Calendar => "advanced",
            #[cfg(widgets_unstripped)]
            Self::DatePicker => "advanced",
            #[cfg(widgets_unstripped)]
            Self::DateTimePicker => "advanced",
            #[cfg(widgets_unstripped)]
            Self::PieMenu => "advanced",
            #[cfg(widgets_unstripped)]
            Self::RibbonBar => "advanced",
            #[cfg(widgets_unstripped)]
            Self::TabBar => "advanced",
            #[cfg(widgets_unstripped)]
            Self::TimePicker => "advanced",
            Self::Button => "basic",
            Self::CheckBox => "basic",
            Self::Frame => "basic",
            Self::Label => "basic",
            Self::RadioButton => "basic",
            #[cfg(widgets_unstripped)]
            Self::ToggleButton => "basic",
            #[cfg(widgets_unstripped)]
            Self::BarChart => "chart",
            #[cfg(widgets_unstripped)]
            Self::CandlestickChart => "chart",
            #[cfg(widgets_unstripped)]
            Self::Chart => "chart",
            Self::DependencyEditor => "chart",
            #[cfg(widgets_unstripped)]
            Self::DepthChart => "chart",
            #[cfg(widgets_unstripped)]
            Self::Gauge => "chart",
            #[cfg(widgets_unstripped)]
            Self::Heatmap => "chart",
            #[cfg(widgets_unstripped)]
            Self::IndicatorChart => "chart",
            #[cfg(widgets_unstripped)]
            Self::KanbanBoard => "chart",
            Self::KanbanCardView => "chart",
            Self::KanbanColumnHeader => "chart",
            #[cfg(widgets_unstripped)]
            Self::LineChart => "chart",
            #[cfg(widgets_unstripped)]
            Self::OrderBook => "chart",
            #[cfg(widgets_unstripped)]
            Self::PieChart => "chart",
            #[cfg(widgets_unstripped)]
            Self::QuoteBoard => "chart",
            #[cfg(widgets_unstripped)]
            Self::RadarChart => "chart",
            #[cfg(widgets_unstripped)]
            Self::Sparkline => "chart",
            Self::TimelineAxis => "chart",
            #[cfg(widgets_unstripped)]
            Self::VolumeChart => "chart",
            Self::ChartTooltip => "companion",
            Self::DrawerSectionHeader => "companion",
            Self::FilterRow => "companion",
            Self::LayerPanel => "companion",
            Self::Legend => "companion",
            Self::MenuPanel => "companion",
            Self::PlaylistPanel => "companion",
            Self::SpeedDial => "companion",
            Self::Swatch => "companion",
            Self::SwipeActions => "companion",
            Self::ToastHost => "companion",
            Self::TooltipManager => "companion",
            Self::ZoomPanController => "companion",
            #[cfg(widgets_unstripped)]
            Self::Accordion => "container",
            #[cfg(widgets_unstripped)]
            Self::Carousel => "container",
            #[cfg(widgets_unstripped)]
            Self::CollapsiblePane => "container",
            #[cfg(widgets_unstripped)]
            Self::DockPanel => "container",
            #[cfg(widgets_unstripped)]
            Self::DockWidget => "container",
            Self::GroupBox => "container",
            #[cfg(widgets_unstripped)]
            Self::MdiArea => "container",
            Self::Panel => "container",
            Self::ScrollArea => "container",
            #[cfg(widgets_unstripped)]
            Self::Splitter => "container",
            #[cfg(widgets_unstripped)]
            Self::StackedWidget => "container",
            #[cfg(widgets_unstripped)]
            Self::TabWidget => "container",
            #[cfg(widgets_unstripped)]
            Self::Toolbox => "container",
            #[cfg(widgets_unstripped)]
            Self::CupertinoAlertDialog => "cupertino",
            #[cfg(widgets_unstripped)]
            Self::CupertinoDatePicker => "cupertino",
            #[cfg(widgets_unstripped)]
            Self::CupertinoNavigationBar => "cupertino",
            #[cfg(widgets_unstripped)]
            Self::CupertinoSegmentedControl => "cupertino",
            #[cfg(widgets_unstripped)]
            Self::CupertinoSlider => "cupertino",
            #[cfg(widgets_unstripped)]
            Self::CupertinoSwitch => "cupertino",
            #[cfg(widgets_unstripped)]
            Self::MaterialNavigationRail => "cupertino",
            #[cfg(widgets_unstripped)]
            Self::MaterialSnackbar => "cupertino",
            #[cfg(widgets_unstripped)]
            Self::AboutDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::AlertDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::BottomSheet => "dialog",
            #[cfg(widgets_unstripped)]
            Self::ColorDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::ConfirmDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::Dialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::DirectoryDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::FileDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::FindReplaceDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::FontDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::InputDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::MessageBox => "dialog",
            #[cfg(widgets_unstripped)]
            Self::ModalBottomSheet => "dialog",
            #[cfg(widgets_unstripped)]
            Self::PopupWindow => "dialog",
            #[cfg(widgets_unstripped)]
            Self::ProgressDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::Wizard => "dialog",
            #[cfg(widgets_unstripped)]
            Self::WizardDialog => "dialog",
            #[cfg(widgets_unstripped)]
            Self::ActivityIndicator => "display",
            Self::Arc => "display",
            #[cfg(widgets_unstripped)]
            Self::Badge => "display",
            #[cfg(widgets_unstripped)]
            Self::Clock => "display",
            #[cfg(widgets_unstripped)]
            Self::Divider => "display",
            #[cfg(widgets_unstripped)]
            Self::EmojiPicker => "display",
            #[cfg(widgets_unstripped)]
            Self::EmptyState => "display",
            #[cfg(widgets_unstripped)]
            Self::FloatingLabel => "display",
            #[cfg(widgets_unstripped)]
            Self::FontPreview => "display",
            #[cfg(widgets_unstripped)]
            Self::Icon => "display",
            Self::ImageView => "display",
            #[cfg(widgets_unstripped)]
            Self::LCDNumber => "display",
            Self::Line => "display",
            Self::Meter => "display",
            Self::MiniCanvas => "display",
            Self::MiniChart => "display",
            Self::ProgressBar => "display",
            #[cfg(widgets_unstripped)]
            Self::ProgressCircle => "display",
            Self::Roller => "display",
            #[cfg(widgets_unstripped)]
            Self::SkeletonLoader => "display",
            Self::Spinner => "display",
            #[cfg(widgets_unstripped)]
            Self::Stepper => "display",
            #[cfg(widgets_unstripped)]
            Self::Tag => "display",
            #[cfg(widgets_unstripped)]
            Self::TagGroup => "display",
            Self::Form => "external",
            Self::FormSet => "external",
            #[cfg(widgets_unstripped)]
            Self::WebEngineView => "external",
            #[cfg(widgets_unstripped)]
            Self::AutoCompleteEdit => "input",
            #[cfg(widgets_unstripped)]
            Self::Cascader => "input",
            #[cfg(widgets_unstripped)]
            Self::CheckListBox => "input",
            #[cfg(widgets_unstripped)]
            Self::Chip => "input",
            #[cfg(widgets_unstripped)]
            Self::ColorHistory => "input",
            #[cfg(widgets_unstripped)]
            Self::ColorPicker => "input",
            #[cfg(widgets_unstripped)]
            Self::ColorWell => "input",
            Self::ComboBox => "input",
            #[cfg(widgets_unstripped)]
            Self::CommandLink => "input",
            #[cfg(widgets_unstripped)]
            Self::Dial => "input",
            #[cfg(widgets_unstripped)]
            Self::DoubleSpinBox => "input",
            Self::Dropdown => "input",
            #[cfg(widgets_unstripped)]
            Self::EditableComboBox => "input",
            #[cfg(widgets_unstripped)]
            Self::FontComboBox => "input",
            #[cfg(widgets_unstripped)]
            Self::ImePreedit => "input",
            #[cfg(widgets_unstripped)]
            Self::InplaceEditor => "input",
            Self::Keyboard => "input",
            Self::LineEdit => "input",
            Self::ListBox => "input",
            #[cfg(widgets_unstripped)]
            Self::MaskedEdit => "input",
            #[cfg(widgets_unstripped)]
            Self::Mention => "input",
            #[cfg(widgets_unstripped)]
            Self::MultiSelectComboBox => "input",
            #[cfg(widgets_unstripped)]
            Self::NumberPicker => "input",
            #[cfg(widgets_unstripped)]
            Self::OtpInput => "input",
            #[cfg(widgets_unstripped)]
            Self::RangeSlider => "input",
            #[cfg(widgets_unstripped)]
            Self::Rating => "input",
            #[cfg(widgets_unstripped)]
            Self::RichEdit => "input",
            Self::ScrollBar => "input",
            #[cfg(widgets_unstripped)]
            Self::SearchBar => "input",
            #[cfg(widgets_unstripped)]
            Self::SearchBox => "input",
            #[cfg(widgets_unstripped)]
            Self::SegmentedControl => "input",
            #[cfg(widgets_unstripped)]
            Self::ShortcutEditor => "input",
            Self::Slider => "input",
            Self::SpinBox => "input",
            Self::Switch => "input",
            #[cfg(widgets_unstripped)]
            Self::TagInput => "input",
            Self::TextArea => "input",
            #[cfg(widgets_unstripped)]
            Self::TextEdit => "input",
            #[cfg(widgets_unstripped)]
            Self::Align => "layout",
            #[cfg(widgets_unstripped)]
            Self::AspectRatio => "layout",
            #[cfg(widgets_unstripped)]
            Self::Center => "layout",
            #[cfg(widgets_unstripped)]
            Self::Expanded => "layout",
            #[cfg(widgets_unstripped)]
            Self::Flex => "layout",
            #[cfg(widgets_unstripped)]
            Self::Flexible => "layout",
            #[cfg(widgets_unstripped)]
            Self::FlowLayout => "layout",
            #[cfg(widgets_unstripped)]
            Self::IntrinsicWidth => "layout",
            #[cfg(widgets_unstripped)]
            Self::MasonryLayout => "layout",
            #[cfg(widgets_unstripped)]
            Self::Padding => "layout",
            #[cfg(widgets_unstripped)]
            Self::SafeArea => "layout",
            #[cfg(widgets_unstripped)]
            Self::SizedBox => "layout",
            #[cfg(widgets_unstripped)]
            Self::Spacer => "layout",
            #[cfg(widgets_unstripped)]
            Self::WrapLayout => "layout",
            #[cfg(widgets_unstripped)]
            Self::AnimatedImage => "media",
            #[cfg(widgets_unstripped)]
            Self::AudioVisualizer => "media",
            #[cfg(widgets_unstripped)]
            Self::CameraPreview => "media",
            #[cfg(widgets_unstripped)]
            Self::HeroAnimation => "media",
            #[cfg(widgets_unstripped)]
            Self::LottieWidget => "media",
            #[cfg(widgets_unstripped)]
            Self::RiveWidget => "media",
            #[cfg(widgets_unstripped)]
            Self::VideoPlayer => "media",
            #[cfg(widgets_unstripped)]
            Self::Action => "menu",
            #[cfg(widgets_unstripped)]
            Self::ContextMenu => "menu",
            #[cfg(widgets_unstripped)]
            Self::DropdownMenu => "menu",
            #[cfg(widgets_unstripped)]
            Self::Menu => "menu",
            #[cfg(widgets_unstripped)]
            Self::MenuBar => "menu",
            #[cfg(widgets_unstripped)]
            Self::MenuButton => "menu",
            #[cfg(widgets_unstripped)]
            Self::MenuItem => "menu",
            #[cfg(widgets_unstripped)]
            Self::StatusBar => "menu",
            #[cfg(widgets_unstripped)]
            Self::ToolBar => "menu",
            #[cfg(widgets_unstripped)]
            Self::ToolButton => "menu",
            #[cfg(widgets_unstripped)]
            Self::Avatar => "misc",
            #[cfg(widgets_unstripped)]
            Self::BarcodeScanner => "misc",
            #[cfg(widgets_unstripped)]
            Self::BezierCurveEditor => "misc",
            #[cfg(widgets_unstripped)]
            Self::DateRangePicker => "misc",
            #[cfg(widgets_unstripped)]
            Self::DropZone => "misc",
            #[cfg(widgets_unstripped)]
            Self::MobileDatePicker => "misc",
            #[cfg(widgets_unstripped)]
            Self::QRCode => "misc",
            Self::RangePresetBar => "misc",
            #[cfg(widgets_unstripped)]
            Self::SegmentedButton => "misc",
            #[cfg(widgets_unstripped)]
            Self::AdaptiveScaffold => "navigation",
            #[cfg(widgets_unstripped)]
            Self::AppBar => "navigation",
            #[cfg(widgets_unstripped)]
            Self::BottomNavigationBar => "navigation",
            #[cfg(widgets_unstripped)]
            Self::NavigationDrawer => "navigation",
            #[cfg(widgets_unstripped)]
            Self::NavigationStack => "navigation",
            #[cfg(widgets_unstripped)]
            Self::Pagination => "navigation",
            #[cfg(widgets_unstripped)]
            Self::TabView => "navigation",
            #[cfg(widgets_unstripped)]
            Self::Banner => "overlay",
            #[cfg(widgets_unstripped)]
            Self::FAB => "overlay",
            #[cfg(widgets_unstripped)]
            Self::Popover => "overlay",
            #[cfg(widgets_unstripped)]
            Self::RefreshControl => "overlay",
            #[cfg(widgets_unstripped)]
            Self::SplashScreen => "overlay",
            #[cfg(widgets_unstripped)]
            Self::SwipeToDismiss => "overlay",
            #[cfg(widgets_unstripped)]
            Self::Tooltip => "overlay",
            #[cfg(widgets_unstripped)]
            Self::Breadcrumb => "special",
            #[cfg(widgets_unstripped)]
            Self::Canvas => "special",
            Self::Compass => "special",
            Self::DiffFileList => "special",
            Self::FindBar => "special",
            #[cfg(widgets_unstripped)]
            Self::FreeformShape => "special",
            #[cfg(widgets_unstripped)]
            Self::Grid => "special",
            Self::MarkdownOutlinePanel => "special",
            Self::ScaleBar => "special",
            Self::ShapeCanvas => "special",
            #[cfg(widgets_unstripped)]
            Self::SignaturePad => "special",
            Self::TileLoader => "special",
            #[cfg(widgets_unstripped)]
            Self::Toast => "special",
            Self::WebFindBar => "special",
            Self::ZoomControl => "special",
            #[cfg(widgets_unstripped)]
            Self::ColumnView => "view",
            #[cfg(widgets_unstripped)]
            Self::DataView => "view",
            #[cfg(widgets_unstripped)]
            Self::GridTable => "view",
            Self::GridViewHeader => "view",
            #[cfg(widgets_unstripped)]
            Self::ImageGallery => "view",
            #[cfg(widgets_unstripped)]
            Self::ListView => "view",
            #[cfg(widgets_unstripped)]
            Self::PropertiesPanel => "view",
            #[cfg(widgets_unstripped)]
            Self::PropertyGrid => "view",
            #[cfg(widgets_unstripped)]
            Self::QueryBuilder => "view",
            #[cfg(widgets_unstripped)]
            Self::Table => "view",
            #[cfg(widgets_unstripped)]
            Self::TreeTable => "view",
            #[cfg(widgets_unstripped)]
            Self::TreeView => "view",
            #[cfg(widgets_unstripped)]
            Self::UndoView => "view",
            Self::Window => "window",
            #[cfg(widgets_unstripped)]
            Self::Plot2D => "chart",
            #[cfg(widgets_unstripped)]
            Self::PolarChart => "chart",
            #[cfg(widgets_unstripped)]
            Self::Chart3D => "chart",
            #[cfg(widgets_unstripped)]
            Self::PlotFigure => "chart",
            #[cfg(widgets_unstripped)]
            Self::ParasitePlot => "chart",
            #[cfg(widgets_unstripped)]
            Self::ScaleSlider => "input",
            #[cfg(widgets_unstripped)]
            Self::RotaryWheel => "input",
            #[cfg(widgets_unstripped)]
            Self::Knob => "input",
            #[cfg(widgets_unstripped)]
            Self::Counter => "input",
            #[cfg(widgets_unstripped)]
            Self::Thermometer => "input",
        }
    }

    /// The `Debug` spelling of this kind, as a `'static` string.
    ///
    /// The stylesheet and theme layers address controls by this spelling (`Button`, not
    /// `button`), and the JSON loader used to obtain it with `format!("{:?}", kind)` — a heap
    /// allocation per node to name a value that is a compile-time constant.
    ///
    /// The match is exhaustive on purpose: a new variant fails to compile here, so the string
    /// can never silently go missing. `css_name_matches_the_debug_spelling` additionally pins
    /// every reachable kind against `format!("{:?}")`, because the compiler checks that each
    /// variant is *named*, not that it is named *correctly*.
    pub const fn css_name(self) -> &'static str {
        match self {
            Self::Window => "Window",
            #[cfg(widgets_unstripped)]
            Self::Dialog => "Dialog",
            #[cfg(widgets_unstripped)]
            Self::MessageBox => "MessageBox",
            #[cfg(widgets_unstripped)]
            Self::FileDialog => "FileDialog",
            #[cfg(widgets_unstripped)]
            Self::ColorDialog => "ColorDialog",
            #[cfg(widgets_unstripped)]
            Self::FontDialog => "FontDialog",
            #[cfg(widgets_unstripped)]
            Self::InputDialog => "InputDialog",
            #[cfg(widgets_unstripped)]
            Self::ProgressDialog => "ProgressDialog",
            #[cfg(widgets_unstripped)]
            Self::PopupWindow => "PopupWindow",
            Self::Button => "Button",
            Self::CheckBox => "CheckBox",
            Self::RadioButton => "RadioButton",
            Self::Label => "Label",
            Self::LineEdit => "LineEdit",
            #[cfg(widgets_unstripped)]
            Self::TextEdit => "TextEdit",
            #[cfg(widgets_unstripped)]
            Self::RichEdit => "RichEdit",
            Self::ComboBox => "ComboBox",
            Self::SpinBox => "SpinBox",
            Self::ListBox => "ListBox",
            #[cfg(widgets_unstripped)]
            Self::ListView => "ListView",
            #[cfg(widgets_unstripped)]
            Self::TreeView => "TreeView",
            Self::ProgressBar => "ProgressBar",
            Self::Slider => "Slider",
            Self::ScrollBar => "ScrollBar",
            Self::ScrollArea => "ScrollArea",
            Self::Panel => "Panel",
            Self::Frame => "Frame",
            #[cfg(widgets_unstripped)]
            Self::DockPanel => "DockPanel",
            Self::GroupBox => "GroupBox",
            #[cfg(widgets_unstripped)]
            Self::TabWidget => "TabWidget",
            #[cfg(widgets_unstripped)]
            Self::Splitter => "Splitter",
            #[cfg(widgets_unstripped)]
            Self::MdiArea => "MdiArea",
            #[cfg(widgets_unstripped)]
            Self::MenuBar => "MenuBar",
            #[cfg(widgets_unstripped)]
            Self::Menu => "Menu",
            #[cfg(widgets_unstripped)]
            Self::MenuItem => "MenuItem",
            #[cfg(widgets_unstripped)]
            Self::ContextMenu => "ContextMenu",
            #[cfg(widgets_unstripped)]
            Self::ToolBar => "ToolBar",
            #[cfg(widgets_unstripped)]
            Self::StatusBar => "StatusBar",
            #[cfg(widgets_unstripped)]
            Self::Canvas => "Canvas",
            #[cfg(widgets_unstripped)]
            Self::Table => "Table",
            #[cfg(widgets_unstripped)]
            Self::Grid => "Grid",
            #[cfg(widgets_unstripped)]
            Self::Chart => "Chart",
            #[cfg(widgets_unstripped)]
            Self::RadarChart => "RadarChart",
            #[cfg(widgets_unstripped)]
            Self::Heatmap => "Heatmap",
            #[cfg(widgets_unstripped)]
            Self::KanbanBoard => "KanbanBoard",
            #[cfg(widgets_unstripped)]
            Self::ToggleButton => "ToggleButton",
            #[cfg(widgets_unstripped)]
            Self::CheckListBox => "CheckListBox",
            #[cfg(widgets_unstripped)]
            Self::DoubleSpinBox => "DoubleSpinBox",
            #[cfg(widgets_unstripped)]
            Self::Dial => "Dial",
            #[cfg(widgets_unstripped)]
            Self::Wizard => "Wizard",
            #[cfg(widgets_unstripped)]
            Self::DatePicker => "DatePicker",
            #[cfg(widgets_unstripped)]
            Self::TimePicker => "TimePicker",
            #[cfg(widgets_unstripped)]
            Self::DateTimePicker => "DateTimePicker",
            #[cfg(widgets_unstripped)]
            Self::DirectoryDialog => "DirectoryDialog",
            #[cfg(widgets_unstripped)]
            Self::DataView => "DataView",
            #[cfg(widgets_unstripped)]
            Self::EmojiPicker => "EmojiPicker",
            #[cfg(widgets_unstripped)]
            Self::Mention => "Mention",
            #[cfg(widgets_unstripped)]
            Self::QueryBuilder => "QueryBuilder",
            #[cfg(widgets_unstripped)]
            Self::PropertyGrid => "PropertyGrid",
            #[cfg(widgets_unstripped)]
            Self::Toolbox => "Toolbox",
            #[cfg(widgets_unstripped)]
            Self::StackedWidget => "StackedWidget",
            #[cfg(widgets_unstripped)]
            Self::CollapsiblePane => "CollapsiblePane",
            #[cfg(widgets_unstripped)]
            Self::DockWidget => "DockWidget",
            #[cfg(widgets_unstripped)]
            Self::ActivityIndicator => "ActivityIndicator",
            #[cfg(widgets_unstripped)]
            Self::Calendar => "Calendar",
            #[cfg(widgets_unstripped)]
            Self::ColumnView => "ColumnView",
            #[cfg(widgets_unstripped)]
            Self::UndoView => "UndoView",
            #[cfg(widgets_unstripped)]
            Self::CommandLink => "CommandLink",
            #[cfg(widgets_unstripped)]
            Self::LCDNumber => "LCDNumber",
            #[cfg(widgets_unstripped)]
            Self::FontComboBox => "FontComboBox",
            #[cfg(widgets_unstripped)]
            Self::WebEngineView => "WebEngineView",
            #[cfg(widgets_unstripped)]
            Self::Action => "Action",
            #[cfg(widgets_unstripped)]
            Self::ToolButton => "ToolButton",
            #[cfg(widgets_unstripped)]
            Self::Cascader => "Cascader",
            #[cfg(widgets_unstripped)]
            Self::FreeformShape => "FreeformShape",
            #[cfg(widgets_unstripped)]
            Self::TabBar => "TabBar",
            #[cfg(widgets_unstripped)]
            Self::PieMenu => "PieMenu",
            #[cfg(widgets_unstripped)]
            Self::RibbonBar => "RibbonBar",
            Self::Line => "Line",
            Self::Meter => "Meter",
            Self::MiniChart => "MiniChart",
            Self::ImageView => "ImageView",
            Self::MiniCanvas => "MiniCanvas",
            Self::Arc => "Arc",
            Self::Spinner => "Spinner",
            Self::Roller => "Roller",
            Self::Dropdown => "Dropdown",
            Self::TextArea => "TextArea",
            Self::Keyboard => "Keyboard",
            Self::Switch => "Switch",
            #[cfg(widgets_unstripped)]
            Self::SearchBox => "SearchBox",
            #[cfg(widgets_unstripped)]
            Self::Chip => "Chip",
            #[cfg(widgets_unstripped)]
            Self::TagGroup => "TagGroup",
            #[cfg(widgets_unstripped)]
            Self::Badge => "Badge",
            #[cfg(widgets_unstripped)]
            Self::SkeletonLoader => "SkeletonLoader",
            #[cfg(widgets_unstripped)]
            Self::FAB => "FAB",
            #[cfg(widgets_unstripped)]
            Self::BottomSheet => "BottomSheet",
            #[cfg(widgets_unstripped)]
            Self::BottomNavigationBar => "BottomNavigationBar",
            #[cfg(widgets_unstripped)]
            Self::NavigationDrawer => "NavigationDrawer",
            #[cfg(widgets_unstripped)]
            Self::AppBar => "AppBar",
            #[cfg(widgets_unstripped)]
            Self::MobileDatePicker => "MobileDatePicker",
            #[cfg(widgets_unstripped)]
            Self::Divider => "Divider",
            #[cfg(widgets_unstripped)]
            Self::Stepper => "Stepper",
            #[cfg(widgets_unstripped)]
            Self::Rating => "Rating",
            #[cfg(widgets_unstripped)]
            Self::Avatar => "Avatar",
            #[cfg(widgets_unstripped)]
            Self::EmptyState => "EmptyState",
            #[cfg(widgets_unstripped)]
            Self::Carousel => "Carousel",
            #[cfg(widgets_unstripped)]
            Self::ColorHistory => "ColorHistory",
            #[cfg(widgets_unstripped)]
            Self::ColorWell => "ColorWell",
            #[cfg(widgets_unstripped)]
            Self::TagInput => "TagInput",
            #[cfg(widgets_unstripped)]
            Self::ImePreedit => "ImePreedit",
            #[cfg(widgets_unstripped)]
            Self::InplaceEditor => "InplaceEditor",
            #[cfg(widgets_unstripped)]
            Self::QRCode => "QRCode",
            #[cfg(widgets_unstripped)]
            Self::MasonryLayout => "MasonryLayout",
            #[cfg(widgets_unstripped)]
            Self::CupertinoSwitch => "CupertinoSwitch",
            #[cfg(widgets_unstripped)]
            Self::MaterialSnackbar => "MaterialSnackbar",
            #[cfg(widgets_unstripped)]
            Self::AdaptiveScaffold => "AdaptiveScaffold",
            #[cfg(widgets_unstripped)]
            Self::WizardDialog => "WizardDialog",
            #[cfg(widgets_unstripped)]
            Self::SafeArea => "SafeArea",
            #[cfg(widgets_unstripped)]
            Self::CupertinoAlertDialog => "CupertinoAlertDialog",
            #[cfg(widgets_unstripped)]
            Self::CupertinoSlider => "CupertinoSlider",
            #[cfg(widgets_unstripped)]
            Self::MaterialNavigationRail => "MaterialNavigationRail",
            #[cfg(widgets_unstripped)]
            Self::Tooltip => "Tooltip",
            #[cfg(widgets_unstripped)]
            Self::SegmentedButton => "SegmentedButton",
            #[cfg(widgets_unstripped)]
            Self::NavigationStack => "NavigationStack",
            #[cfg(widgets_unstripped)]
            Self::ProgressCircle => "ProgressCircle",
            #[cfg(widgets_unstripped)]
            Self::Icon => "Icon",
            #[cfg(widgets_unstripped)]
            Self::DropdownMenu => "DropdownMenu",
            #[cfg(widgets_unstripped)]
            Self::MaskedEdit => "MaskedEdit",
            #[cfg(widgets_unstripped)]
            Self::MenuButton => "MenuButton",
            #[cfg(widgets_unstripped)]
            Self::Popover => "Popover",
            #[cfg(widgets_unstripped)]
            Self::AutoCompleteEdit => "AutoCompleteEdit",
            #[cfg(widgets_unstripped)]
            Self::MultiSelectComboBox => "MultiSelectComboBox",
            #[cfg(widgets_unstripped)]
            Self::RangeSlider => "RangeSlider",
            #[cfg(widgets_unstripped)]
            Self::FloatingLabel => "FloatingLabel",
            #[cfg(widgets_unstripped)]
            Self::FontPreview => "FontPreview",
            #[cfg(widgets_unstripped)]
            Self::CupertinoNavigationBar => "CupertinoNavigationBar",
            #[cfg(widgets_unstripped)]
            Self::CupertinoSegmentedControl => "CupertinoSegmentedControl",
            #[cfg(widgets_unstripped)]
            Self::SwipeToDismiss => "SwipeToDismiss",
            #[cfg(widgets_unstripped)]
            Self::TabView => "TabView",
            #[cfg(widgets_unstripped)]
            Self::SearchBar => "SearchBar",
            #[cfg(widgets_unstripped)]
            Self::ShortcutEditor => "ShortcutEditor",
            #[cfg(widgets_unstripped)]
            Self::RefreshControl => "RefreshControl",
            #[cfg(widgets_unstripped)]
            Self::ModalBottomSheet => "ModalBottomSheet",
            #[cfg(widgets_unstripped)]
            Self::LineChart => "LineChart",
            #[cfg(widgets_unstripped)]
            Self::Sparkline => "Sparkline",
            #[cfg(widgets_unstripped)]
            Self::BarChart => "BarChart",
            #[cfg(widgets_unstripped)]
            Self::CandlestickChart => "CandlestickChart",
            #[cfg(widgets_unstripped)]
            Self::VolumeChart => "VolumeChart",
            #[cfg(widgets_unstripped)]
            Self::DepthChart => "DepthChart",
            #[cfg(widgets_unstripped)]
            Self::OrderBook => "OrderBook",
            #[cfg(widgets_unstripped)]
            Self::QuoteBoard => "QuoteBoard",
            #[cfg(widgets_unstripped)]
            Self::IndicatorChart => "IndicatorChart",
            #[cfg(widgets_unstripped)]
            Self::FindReplaceDialog => "FindReplaceDialog",
            #[cfg(widgets_unstripped)]
            Self::PropertiesPanel => "PropertiesPanel",
            #[cfg(widgets_unstripped)]
            Self::PieChart => "PieChart",
            #[cfg(widgets_unstripped)]
            Self::CupertinoDatePicker => "CupertinoDatePicker",
            #[cfg(widgets_unstripped)]
            Self::EditableComboBox => "EditableComboBox",
            #[cfg(widgets_unstripped)]
            Self::DateRangePicker => "DateRangePicker",
            #[cfg(widgets_unstripped)]
            Self::AnimatedImage => "AnimatedImage",
            #[cfg(widgets_unstripped)]
            Self::HeroAnimation => "HeroAnimation",
            #[cfg(widgets_unstripped)]
            Self::BezierCurveEditor => "BezierCurveEditor",
            #[cfg(widgets_unstripped)]
            Self::LottieWidget => "LottieWidget",
            #[cfg(widgets_unstripped)]
            Self::RiveWidget => "RiveWidget",
            #[cfg(widgets_unstripped)]
            Self::VideoPlayer => "VideoPlayer",
            #[cfg(widgets_unstripped)]
            Self::ImageGallery => "ImageGallery",
            #[cfg(widgets_unstripped)]
            Self::AudioVisualizer => "AudioVisualizer",
            #[cfg(widgets_unstripped)]
            Self::CameraPreview => "CameraPreview",
            #[cfg(widgets_unstripped)]
            Self::BarcodeScanner => "BarcodeScanner",
            #[cfg(widgets_unstripped)]
            Self::GridTable => "GridTable",
            #[cfg(widgets_unstripped)]
            Self::NumberPicker => "NumberPicker",
            #[cfg(widgets_unstripped)]
            Self::OtpInput => "OtpInput",
            #[cfg(widgets_unstripped)]
            Self::Banner => "Banner",
            #[cfg(widgets_unstripped)]
            Self::Pagination => "Pagination",
            #[cfg(widgets_unstripped)]
            Self::ColorPicker => "ColorPicker",
            #[cfg(widgets_unstripped)]
            Self::Toast => "Toast",
            #[cfg(widgets_unstripped)]
            Self::SplashScreen => "SplashScreen",
            #[cfg(widgets_unstripped)]
            Self::TreeTable => "TreeTable",
            #[cfg(widgets_unstripped)]
            Self::Breadcrumb => "Breadcrumb",
            #[cfg(widgets_unstripped)]
            Self::SignaturePad => "SignaturePad",
            #[cfg(widgets_unstripped)]
            Self::DropZone => "DropZone",
            #[cfg(widgets_unstripped)]
            Self::SegmentedControl => "SegmentedControl",
            #[cfg(widgets_unstripped)]
            Self::Spacer => "Spacer",
            #[cfg(widgets_unstripped)]
            Self::Center => "Center",
            #[cfg(widgets_unstripped)]
            Self::Align => "Align",
            #[cfg(widgets_unstripped)]
            Self::SizedBox => "SizedBox",
            #[cfg(widgets_unstripped)]
            Self::Padding => "Padding",
            #[cfg(widgets_unstripped)]
            Self::Expanded => "Expanded",
            #[cfg(widgets_unstripped)]
            Self::Flexible => "Flexible",
            #[cfg(widgets_unstripped)]
            Self::IntrinsicWidth => "IntrinsicWidth",
            #[cfg(widgets_unstripped)]
            Self::AspectRatio => "AspectRatio",
            #[cfg(widgets_unstripped)]
            Self::Flex => "Flex",
            #[cfg(widgets_unstripped)]
            Self::FlowLayout => "FlowLayout",
            #[cfg(widgets_unstripped)]
            Self::WrapLayout => "WrapLayout",
            #[cfg(widgets_unstripped)]
            Self::Tag => "Tag",
            #[cfg(widgets_unstripped)]
            Self::Gauge => "Gauge",
            #[cfg(widgets_unstripped)]
            Self::Clock => "Clock",
            #[cfg(widgets_unstripped)]
            Self::Accordion => "Accordion",
            #[cfg(widgets_unstripped)]
            Self::AlertDialog => "AlertDialog",
            #[cfg(widgets_unstripped)]
            Self::ConfirmDialog => "ConfirmDialog",
            #[cfg(widgets_unstripped)]
            Self::AboutDialog => "AboutDialog",
            Self::Swatch => "Swatch",
            Self::FilterRow => "FilterRow",
            Self::Legend => "Legend",
            Self::ChartTooltip => "ChartTooltip",
            Self::TooltipManager => "TooltipManager",
            Self::ZoomPanController => "ZoomPanController",
            Self::ToastHost => "ToastHost",
            Self::TileLoader => "TileLoader",
            Self::ZoomControl => "ZoomControl",
            Self::ScaleBar => "ScaleBar",
            Self::Compass => "Compass",
            Self::TimelineAxis => "TimelineAxis",
            Self::DependencyEditor => "DependencyEditor",
            Self::DiffFileList => "DiffFileList",
            Self::MarkdownOutlinePanel => "MarkdownOutlinePanel",
            Self::FindBar => "FindBar",
            Self::WebFindBar => "WebFindBar",
            Self::ShapeCanvas => "ShapeCanvas",
            Self::KanbanCardView => "KanbanCardView",
            Self::KanbanColumnHeader => "KanbanColumnHeader",
            Self::RangePresetBar => "RangePresetBar",
            Self::GridViewHeader => "GridViewHeader",
            Self::MenuPanel => "MenuPanel",
            Self::SpeedDial => "SpeedDial",
            Self::SwipeActions => "SwipeActions",
            Self::DrawerSectionHeader => "DrawerSectionHeader",
            Self::LayerPanel => "LayerPanel",
            Self::PlaylistPanel => "PlaylistPanel",
            Self::Form => "Form",
            Self::FormSet => "FormSet",
            #[cfg(widgets_unstripped)]
            Self::Plot2D => "Plot2D",
            #[cfg(widgets_unstripped)]
            Self::PolarChart => "PolarChart",
            #[cfg(widgets_unstripped)]
            Self::Chart3D => "Chart3D",
            #[cfg(widgets_unstripped)]
            Self::PlotFigure => "PlotFigure",
            #[cfg(widgets_unstripped)]
            Self::ParasitePlot => "ParasitePlot",
            #[cfg(widgets_unstripped)]
            Self::ScaleSlider => "ScaleSlider",
            #[cfg(widgets_unstripped)]
            Self::RotaryWheel => "RotaryWheel",
            #[cfg(widgets_unstripped)]
            Self::Knob => "Knob",
            #[cfg(widgets_unstripped)]
            Self::Counter => "Counter",
            #[cfg(widgets_unstripped)]
            Self::Thermometer => "Thermometer",
        }
    }

    /// Whether a user can reach this control with the keyboard.
    ///
    /// # Why this lives on the kind instead of on every control
    ///
    /// [`Widget::is_focusable`](crate::widget::Widget::is_focusable) is what the registry asks
    /// when a control mounts, and [the pointer router](crate::widget::runtime::dispatch_pointer_event)
    /// asks the same question before moving focus on a press. Before this predicate existed the
    /// trait's default answered `false` for **every** control, so no click could focus a field and
    /// Tab had an empty order to walk. One predicate on the kind keeps the two readers agreeing and
    /// lets a control override the trait when its kind is not enough.
    ///
    /// The positive list is deliberately about *interaction*: text entries, buttons and toggles,
    /// value editors, item views and menu entries take keyboard input; containers, decorations and
    /// read-only indicators do not. A kind that is not listed answers `false`, so a future control
    /// that forgets to think about focus cannot silently swallow Tab.
    pub const fn wants_keyboard_focus(self) -> bool {
        match self {
            Self::Button
            | Self::CheckBox
            | Self::RadioButton
            | Self::LineEdit
            | Self::ComboBox
            | Self::SpinBox
            | Self::ListBox
            | Self::Slider
            | Self::Dropdown
            | Self::TextArea
            | Self::Switch => true,
            #[cfg(widgets_unstripped)]
            Self::TextEdit
            | Self::RichEdit
            | Self::ListView
            | Self::TreeView
            | Self::MenuItem
            | Self::Table
            | Self::KanbanBoard
            | Self::ToggleButton
            | Self::CheckListBox
            | Self::DoubleSpinBox
            | Self::Dial
            | Self::DatePicker
            | Self::TimePicker
            | Self::DateTimePicker
            | Self::DataView
            | Self::EmojiPicker
            | Self::Mention
            | Self::QueryBuilder
            | Self::PropertyGrid
            | Self::CollapsiblePane
            | Self::Calendar
            | Self::ColumnView
            | Self::UndoView
            | Self::CommandLink
            | Self::FontComboBox
            | Self::Action
            | Self::ToolButton
            | Self::Cascader
            | Self::TabBar
            | Self::MenuButton
            | Self::MaskedEdit
            | Self::AutoCompleteEdit
            | Self::MultiSelectComboBox
            | Self::RangeSlider
            | Self::FloatingLabel
            | Self::CupertinoSwitch
            | Self::SegmentedButton
            | Self::EditableComboBox
            | Self::SearchBar
            | Self::SearchBox
            | Self::TagInput
            | Self::InplaceEditor
            | Self::ShortcutEditor
            | Self::Stepper
            | Self::Rating
            | Self::ColorWell
            | Self::NumberPicker
            | Self::OtpInput
            | Self::GridTable
            | Self::TreeTable
            | Self::Breadcrumb
            | Self::SegmentedControl
            | Self::CupertinoSlider
            | Self::MaterialNavigationRail
            | Self::CupertinoSegmentedControl
            | Self::DateRangePicker
            | Self::CupertinoDatePicker
            // Companion controls that handle `Event::KeyPress` themselves (arrow navigation,
            // toggle keys, editing commits). The rest of the companions either take no keyboard
            // input or have no control of their own in a stripped build.
            | Self::Swatch
            | Self::FilterRow
            | Self::DiffFileList
            | Self::MarkdownOutlinePanel
            | Self::FindBar
            | Self::WebFindBar
            | Self::ShapeCanvas
            | Self::KanbanCardView
            | Self::KanbanColumnHeader
            | Self::RangePresetBar
            | Self::GridViewHeader
            | Self::MenuPanel
            | Self::SpeedDial
            | Self::LayerPanel
            // A form set walks its pages with the arrow keys and submits with Enter; a form
            // itself is a container whose fields own the focus, so only the set opts in.
            | Self::FormSet
            | Self::PlaylistPanel
            // Controls that own a focus-gated `Event::KeyPress` arm but whose kind was missing
            // from this table (W5-02). The pointer router only focuses a kind that answers
            // `true` here, so without these entries a click never made the control the focus
            // owner and its key branch could never run.
            | Self::PropertiesPanel
            | Self::ImageGallery
            | Self::ScrollBar
            | Self::ScrollArea
            | Self::Banner
            | Self::EmptyState
            | Self::ColorHistory
            | Self::ScaleSlider
            | Self::RotaryWheel
            | Self::Knob
            | Self::Counter
            | Self::Thermometer => true,
            _ => false,
        }
    }

    /// Whether this control carries editable text and therefore joins the IME's focus.
    ///
    /// A toolkit input-method context must only consume keys while a control that accepts
    /// committed text owns focus; filtering keys for a button would swallow its activation. The
    /// list is the text-entry family, and a kind outside it answers `false` so a new entry control
    /// must opt in deliberately.
    pub const fn accepts_ime_input(self) -> bool {
        match self {
            Self::LineEdit => true,
            Self::TextArea => true,
            // A combo box's editor and a spin box's hosted field both implement the
            // IME preedit/commit path (`combobox.rs`, `spinbox.rs`); leaving them out
            // of this table made those arms unreachable on a platform that gates
            // preedit/commit on this answer (UX-01).
            Self::ComboBox | Self::SpinBox => true,
            #[cfg(widgets_unstripped)]
            Self::TextEdit
            | Self::RichEdit
            | Self::SearchBar
            | Self::SearchBox
            | Self::TagInput
            | Self::MaskedEdit
            | Self::FloatingLabel
            | Self::AutoCompleteEdit
            | Self::Mention
            | Self::EditableComboBox
            | Self::FontComboBox
            | Self::Cascader
            | Self::OtpInput
            | Self::InplaceEditor
            // Companions with an editable text field: the find bar's query/replace, the filter
            // row's per-column operand, the two in-place editors on a kanban control and the
            // layer panel's in-place rename.
            | Self::FilterRow
            | Self::FindBar
            | Self::WebFindBar
            | Self::KanbanCardView
            | Self::KanbanColumnHeader
            | Self::LayerPanel => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    // Used only by the `widgets_unstripped` test below, so a stripped profile (where the registry
    // the test needs does not exist) must not import it — that import was an `unused_imports`
    // warning on `--features embedded`/`mini`, which those profiles compile with `-D warnings`.
    #[cfg(widgets_unstripped)]
    use super::WidgetKind;

    /// Controls whose own event handler has an IME preedit/commit arm must answer `true` here.
    ///
    /// A platform gates preedit/commit on [`WidgetKind::accepts_ime_input`], so a missing entry
    /// turns the control's arms into dead code: that was UX-01 for `ComboBox`/`SpinBox` and
    /// U3-02 for `Cascader`/`FontComboBox`/the two find bars.
    #[cfg(widgets_unstripped)]
    #[test]
    fn every_control_with_an_ime_arm_accepts_ime_input() {
        assert!(WidgetKind::ComboBox.accepts_ime_input());
        assert!(WidgetKind::SpinBox.accepts_ime_input());
        assert!(WidgetKind::Cascader.accepts_ime_input());
        assert!(WidgetKind::FontComboBox.accepts_ime_input());
        // The editor's own find bar is a `FindBar` kind.
        assert!(WidgetKind::FindBar.accepts_ime_input());
        // A plain panel is not a text field; the whitelist must stay narrow.
        assert!(!WidgetKind::Panel.accepts_ime_input());
    }

    /// Every registered kind must name itself exactly as `Debug` does.
    ///
    /// [`WidgetKind::css_name`] duplicates the spelling the compiler derives, because deriving
    /// is what allocates. The exhaustive match guarantees a variant is *named*; only this test
    /// can show it is named *correctly*. The registry is the right list to check: it holds every
    /// The registry is the right list to check: it holds every
    /// kind a JSON document can produce, and the loader's stylesheet pass is the only consumer
    /// of the string.
    ///
    /// Gated on the registry's own gate: `WidgetFactory::shared` is absent from the stripped
    /// profiles **and** from a registry-less unstripped build (`android` with no device profile),
    /// where this test would otherwise fail to compile rather than skip.
    #[cfg(full_widgets)]
    #[test]
    fn css_name_matches_the_debug_spelling_for_every_registered_kind() {
        let capabilities = crate::widget::WidgetFactory::shared().capabilities();
        assert!(
            capabilities.len() > 100,
            "the registry has {} entries, which would make this check vacuous",
            capabilities.len()
        );
        for capability in capabilities {
            assert_eq!(
                capability.kind.css_name(),
                format!("{:?}", capability.kind),
                "{:?} names itself differently from its Debug spelling",
                capability.kind
            );
        }
    }

    /// Accepting IME input implies taking keyboard focus.
    ///
    /// # What this pins
    ///
    /// [`WidgetKind::accepts_ime_input`] lists the text-entry family, while
    /// [`WidgetKind::wants_keyboard_focus`] decides whether the registry and the pointer router
    /// can give the control focus at all (`Widget::is_focusable` defaults to it). The two tables
    /// disagreed for `SearchBox`, `TagInput` and `InplaceEditor`: they accepted committed text but
    /// were never focusable, so a click did not focus them, Tab skipped them, and the IME channel
    /// could never reach the control that asked for it. The relation is an invariant, not an
    /// implementation detail: a kind that accepts text but cannot own focus is unreachable by
    /// construction.
    ///
    /// The sweep runs over the registry, which holds every kind a JSON document can produce, and
    /// additionally names the three kinds that exposed the disagreement so a future edit to the
    /// table cannot make the check vacuous.
    ///
    /// `full_widgets`: the registry (`WidgetFactory::shared`) is not compiled in a stripped or
    /// registry-less build.
    #[cfg(full_widgets)]
    #[test]
    fn every_ime_accepting_kind_also_wants_keyboard_focus() {
        let capabilities = crate::widget::WidgetFactory::shared().capabilities();
        assert!(
            capabilities.len() > 100,
            "the registry has {} entries, which would make this check vacuous",
            capabilities.len()
        );
        for capability in capabilities {
            if capability.kind.accepts_ime_input() {
                assert!(
                    capability.kind.wants_keyboard_focus(),
                    "{:?} accepts IME input but is not focusable, so typing can never reach it",
                    capability.kind
                );
            }
        }
        for kind in [WidgetKind::SearchBox, WidgetKind::TagInput, WidgetKind::InplaceEditor] {
            assert!(kind.accepts_ime_input(), "{kind:?} belongs to the text-entry family");
            assert!(
                kind.wants_keyboard_focus(),
                "{kind:?} must join the tab order to receive typing"
            );
        }
    }
}
