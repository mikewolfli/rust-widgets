# BLUE33 — 图表全集 crate（rust-widgets-plots）开发计划

> 状态：计划已建立（本轮只产出计划文档，**未修改任何代码**）。
> 原则基线：`docs/plans/principle.md`（106 条工程原则）。
> 完成率回写位置：§11 追踪表（原则 #7）。

---

## §0 计划信息与人工确认项

### 0.1 【⚠️Plan信息不足，需要人工确认】

| # | 事项 | 事实 | 本计划采用的默认口径（待确认） |
|---|------|------|------------------------------|
| C1 | 指令要求以 `docs/blue/principle.md` 为原则，但该路径**不存在**（`docs/` 下无 `blue/` 目录） | 项目规则与本仓惯例中的权威原则文件是 `docs/plans/principle.md`（106 条工程原则） | 以 `docs/plans/principle.md` 为原则基线。如需另建 `docs/blue/principle.md`，请确认其内容来源（复制/改名/新建），本计划再行对齐 |

### 0.2 术语红线（本计划与后续全部轮次强制）

- 本计划的移植来源是工作区同级的一个外部 C++ 科学绘图参考仓库，下文统称**「源库」**；文档、代码、注释中**不得出现源库与其底层框架的任何名称字样**（用户指令，全程红线）。
- 指代源库概念时一律用**功能描述**（如「源库 2D 曲线项」），不引用其类名、文件名与仓库路径。
- 违反判定：对文档/新增代码做大小写不敏感检索，命中即违规。

---

## §1 术语与命名约定

1. **自有命名**：全部新增类型采用「领域通用术语 + Rust 惯例」命名（如 `SpectrogramItem`、`WheelZoomer`、`BoxPlotItem`），**不逐类映射源库类名**；同义概念以语义合并，不复制源库专有名词组合。
2. **迁移类型沿用现名**：本体已有的图表控件与引擎类型（`LineChart`、`BarChart`、`PieChart`、`ChartWidget` 等）已是自有命名，迁移**不改名**，避免无收益的全量改名（原则 #51：实测无重复收益的间接层不引入）。
3. **两层命名区分**：控件层沿用现名（`LineChart` 等）；新增的可组合图元（item 框架）统一带 `Item` 后缀（`CurveItem`、`BoxPlotItem`），与本体的 `*Chart` 控件名零冲突（原则 #49 的分层注释随模块文档落地）。
4. **与本体既有控件避撞**：本体已有 `WidgetKind::{Slider, ScrollBar, Clock, Compass, Meter, Gauge, Dial, MiniChart}` 等变体。表盘族新增控件命名必须避开（采用 `ScaleSlider`、`RotaryWheel`、`Thermometer` 等，见 §5）。

---

## §2 取证记录（本轮亲自扫描，2026-12-14）

### 2.1 源库规模（移植范围的客观底账）

| 模块 | 规模 | 内容 |
|------|------|------|
| 基础库（core） | 28 个模块 | 区间、样本、箱线统计、点类型、贝塞尔、裁剪、色映射（22 种科学预设 + 色环）、刻度划分/引擎（线性/对数/日期）、变换、映射、日期刻度、系列/栅格数据容器 |
| 2D 绘图（plot） | 158 个头文件（约 155 类） | 绘图容器、坐标轴系统（4 轴 + 多轴序号）、布局引擎、图例、刻度绘制、绘图项族（曲线/柱/直方图/区间/值着色/光谱/箱线/交易/矢量场/形状/区域/标记/网格）、极坐标族（15 类）、样条族（7 件套）+ 拟合/抽稀、交互族（拾取状态机/缩放/平移/重定标/数据点拾取）、表盘族（滑杆/滚轮/旋钮/表盘/罗盘/计数器/温度计/模拟时钟）、渲染导出 |
| 3D 绘图（plot3d） | 38 个头文件（约 35 类） | 曲面/函数/参数曲面/3D 柱/瀑布/3D 线、坐标系统、主题（10 预设）、色映射适配、修饰物族（锥/十字线/点/箭头/长方体）、网格映射/自动定标、IO、多视口 |
| 条件编译面 | 8 个开关 | 极坐标/控件族/SVG/OpenGL/3D 各自独立开关——对应本计划的 feature 拆分依据 |

### 2.2 本体现状（迁移与复用的地基）

| 事实 | 证据 |
|------|------|
| 图表两层结构已存在：控件层（`line_chart/bar_chart/pie_chart/radar_chart/sparkline/heatmap/chart/`、`gauge`）+ 引擎层（`types/charts/layout/svg/adapter`），引擎公开可达 `rust_widgets::widget::chart_widgets::*` | `src/widget/chart_widgets/mod.rs` 模块文档 |
| 引用面共 **32 个文件**（迁移边界清单见 §4.2） | 本轮 grep 全量扫描 |
| 子仓集成先例：嵌套包模式（路径依赖本体、`WidgetKind` 留本体、实现与 capability 自带、宿主显式引入） | `crates/rust-widgets-suites/Cargo.toml`、`src/finance/` |
| finance 系列（`CandlestickChart/VolumeChart/DepthChart/IndicatorChart/OrderBook/QuoteBoard`）在 suites，**不迁移**（用户指令） | `crates/rust-widgets-suites/src/finance/` |
| 3D 底座已存在：`Vec3/Vertex3D/Mesh3D/Camera/project_point/viewport_matrix`（`render/mesh3d.rs`）、`render/projection.rs`、`render/math3d.rs`、GPU 阶梯（`gpu/backend_ladder.rs`、`gpu/adapter.rs`） | 本轮 grep 取证 |
| PDF 导出模块已存在（`src/pdf/`），SVG 导出引擎随 `chart_widgets/svg.rs` 迁移 | 目录扫描 |
| 本体既有同名控件（避免重复实现）：`Clock`（`display_widgets/clock.rs`）、`Slider`（`display_widgets/slider.rs`）、`Compass`（kind 已登记，special 场景） | 本轮 grep 取证 |
| 本体仅 `timeline_widget` 引用引擎的 `nice_tick_step`（纯数学） | `src/widget/special_widgets/timeline_widget.rs:384` |

---

## §3 目标架构

### 3.1 crate 定位与依赖方向

```
crates/rust-widgets-plots        ← 新嵌套包（模式对齐 rust-widgets-suites）
    依赖: rust_widgets = { path = "../.." }   ← 单向，本体绝不反向依赖
    宿主: demo / cli / cookbook 显式添加依赖后引入
```

- **本体保留**：`WidgetKind` 变体（元数据）、JSON 类型名推断、a11y 角色映射、路由 kind 名——这些是 kind 层事实，不是实现（先例：finance 系列）。
- **plots 承接**：全部图表实现（控件 + 引擎 + 图元 + 交互 + 表盘 + 3D）与图表 capability 面。
- 本体单独构建时，图表 kind 无构造入口——与 finance 系列现状完全一致，不是新缺陷（决策 D2）。

### 3.2 目录结构

```
crates/rust-widgets-plots/
├── Cargo.toml / README.md
└── src/
    ├── lib.rs
    ├── base/          基础层：区间/样本/点/裁剪/贝塞尔/色映射/刻度/日期/系列/栅格/样条
    ├── engine/        引擎层：图元框架/点映射器/绘图布局/轴绘制/图例/overlay/导出
    ├── items/         2D 图元族：曲线/柱/直方/区间/值着色/光谱/箱线/交易/矢量场/形状/区域/标记/网格
    ├── polar/         极坐标族
    ├── interact/      交互族：选择器/缩放/平移/重定标/数据点拾取
    ├── meter/         表盘族：滑杆/滚轮/旋钮/计数器/温度计 + 指针/玫瑰组件
    ├── figure/        多图容器：网格/分割器/寄生图/多图导出
    ├── spatial3d/     3D 族：曲面/函数/参数曲面/柱/瀑布/线/坐标系统/主题/修饰物/IO
    ├── widget/        控件层：迁移的图表控件 + 新容器（Plot2D/PolarChart/Chart3D/PlotFigure）
    ├── binding.rs     图表数据绑定桥（迁自本体 data_binding/chart.rs）
    ├── companions.rs  图表伴侣（迁自本体：ChartCrosshair/AxisPicker）
    ├── capability.rs  图表 capability 面（迁移 + 新增）
    └── sample.rs      图表样例填充（迁自本体 sample_fill 图表部分）
```

### 3.3 feature 设计（对齐源库条件编译面，原则 #47 别名纪律）

| feature | 内容 | 默认 |
|---------|------|------|
| `charts` | 引擎层 + 迁移控件 + 2D 图元 + SVG 导出 | ✅ |
| `interact` | 交互族 | ✅ |
| `polar` | 极坐标族 | ❌ |
| `meter` | 表盘族 | ❌ |
| `figure` | 多图容器/寄生图 | ❌ |
| `spatial3d` | 3D 族 | ❌ |
| `export-png` / `export-pdf` | 位图导出 / PDF 导出（复用本体 `pdf`） | ❌ |

- 设备 profile（`full_widgets`/`mini`/`embedded`）不适用于本 crate：精简宿主**不引入本依赖**即等价裁剪（suites 同款口径）。
- 验证矩阵遵守原则 #48：每个 feature 组合用 `--no-default-features --features <组>` 实测。

---

## §4 迁移清单（本体 → plots，除 finance）

### 4.1 迁移文件表（每行 = 一个 M1 条目的子项）

| 源路径（本体） | 目标路径（plots） | 备注 |
|----------------|-------------------|------|
| `src/widget/chart_widgets/types.rs` | `src/engine/types.rs` | 引擎数据模型 |
| `src/widget/chart_widgets/charts.rs` | `src/engine/charts.rs` | 引擎渲染器（`nice_tick_step` 留本体，见 D5） |
| `src/widget/chart_widgets/layout.rs` | `src/engine/layout.rs` | `ChartLayout` |
| `src/widget/chart_widgets/svg.rs` | `src/engine/svg.rs` | SVG 导出 |
| `src/widget/chart_widgets/adapter.rs` | `src/engine/adapter.rs` | `ChartContext` 适配器 |
| `src/widget/chart_widgets/line_chart.rs` | `src/widget/line_chart.rs` | 控件 |
| `src/widget/chart_widgets/bar_chart.rs` | `src/widget/bar_chart.rs` | 控件 |
| `src/widget/chart_widgets/pie_chart.rs` | `src/widget/pie_chart.rs` | 控件 |
| `src/widget/chart_widgets/radar_chart.rs` | `src/widget/radar_chart.rs` | 控件 |
| `src/widget/chart_widgets/sparkline.rs` | `src/widget/sparkline.rs` | 控件 |
| `src/widget/chart_widgets/heatmap.rs` | `src/widget/heatmap.rs` | 控件 |
| `src/widget/chart_widgets/gauge.rs` | `src/meter/gauge.rs` | 控件（归表盘族） |
| `src/widget/chart_widgets/chart/`（4 文件） | `src/widget/chart_surface/` | `ChartWidget` + 十字线 + 参考线 |
| `src/widget/chart_widgets/tests.rs` | `tests/` 对应拆分 | 测试随迁 |
| `src/widget/display_widgets/mini_chart.rs` | `src/widget/mini_chart.rs` | `MiniChart` 控件 |
| `src/widget/advanced_widgets/dial.rs` | `src/meter/dial.rs` | `Dial` 控件 |
| `src/widget/companions/axis_picker.rs` | `src/companions/axis_picker.rs` | `AxisPicker` + `AxisEdge` 单一定义（原则 #54）随迁 |
| `src/widget/data_binding/chart.rs` | `src/binding.rs` | 图表绑定桥 |
| `src/widget/sample_fill.rs` 图表部分 | `src/sample.rs` | 仅图表条目；非图表条目留在本体 |

### 4.2 缺口补齐登记表（用户指令 2026-12-14：迁移图表相对源库的功能缺失，参照源库补齐）

> 迁移完成后逐控件对照源库功能面做缺口审计（B33-M1-08）；审计产出的缺口逐条登记在下表，
> 并生成补齐条目 `B33-GAP-<序>`（登记时给出目标类型自有命名与验收标准）。
> 规则：缺口描述只写功能语义，不引用源库名称字样；补齐实现一律落 `crates/rust-widgets-plots`，遵循 §1 自有命名。

| GAP ID | 所属迁移控件 | 缺口（功能语义） | 补齐条目 | 状态 |
|--------|--------------|------------------|----------|------|
| （审计后逐条登记） | | | | ☐ |

### 4.3 引用面处理表（本体侧每处悬空引用的处置）

| 本体引用点 | 处置 | 阶段 |
|------------|------|------|
| `src/api/widgets.rs` / `src/lib.rs` 图表导出 | **移除**（破坏性）；新家 `rust_widgets_plots`；CHANGELOG + `docs/MIGRATION_GUIDE.md` 迁移说明 | M1 |
| `src/widget/mod.rs` 模块声明与 re-export | 移除已迁条目 | M1 |
| `src/widget/capability.rs` 图表 coercion/记录 | 移除；plots `capability.rs` 承接 | M1 |
| `src/widget/capability/constructors.rs`（ChartReferenceLine/Gauge/ChartCrosshair 构造） | 移除；plots 提供同构造入口 | M1 |
| `src/widget/capability/properties/other.rs`（heatmap 文档引用） | 改指新家 | M1 |
| `src/control_backend/trait_def/trait_def/defaults.rs` `default_container_and_chart_widgets!` | 宏收窄为 container-only；plots 提供图表 FFI defaults | M1 |
| `src/widget/special_widgets/timeline_widget.rs` `nice_tick_step` | 函数**上移本体 core 数学**（决策 D5），timeline 不动 | M1 |
| `src/widget/companions.rs`（ChartCrosshair re-export） | 移除该行；其余伴侣（`ChartDataTable`/`ZoomStrip`）留在本体（finance 依赖它们） | M1 |
| `src/json/loader/wiring.rs` `infer_kind` 图表名映射 | **保留不动**（kind 元数据留本体） | — |
| `src/platform/accessibility/types.rs`、`src/control_backend/routing.rs` 图表 kind | **保留**，迁移后核对一次（M1 审计项） | M1 |
| `src/widget/runtime/tests.rs`、demo/cookbook/cli/benches 中的图表用法 | 调用方逐处核对并更新（原则 #21-b） | M1 |

---

## §5 新增功能清单（源库功能全集 → 自有命名）

> 「迁移」条目见 §4；本节全部为**新增**。每族只列正收益项（原则 #51），排除项在 §8。

### 5.1 基础层（`base/`）

| 目标类型/函数 | 功能 | 对应源库概念（功能描述） |
|---------------|------|--------------------------|
| `Interval` + `IntervalBound` | 区间类型：边界标志、交/并/延展/规范化、有效性 | 源库基础库区间类型 |
| `SetSample`/`IntervalSample`/`BoxSample`/`VectorSample` | 样本数据结构族 | 源库样本容器 |
| `BoxStats` | 箱线图统计量计算（中位数/四分位/须） | 源库箱线统计器 |
| `Point3`/`PolarPoint` | 三维点、极坐标点 | 源库点类型 |
| `polygon_clip`/`segment_clip` | 多边形/线段裁剪 | 源库裁剪器 |
| `bezier_eval` | de Casteljau 贝塞尔求值 | 源库贝塞尔 |
| `ColorMap` trait + `LinearColorMap`/`HsvColorMap`/`RgbColorMap` + `ColorMapPreset`（22 种科学预设）+ `ColorCycle` | 色映射族 | 源库色映射 + 预设 + 色环 |
| `ScaleDivision` | 三层刻度（minor/medium/major）+ 边界 | 源库刻度划分 |
| `ScaleTransform`（线性/对数/幂）+ `ScaleMapping` | 数据 ↔ 像素变换链 | 源库变换 + 映射 |
| `ScaleEngine` trait + `LinearScaleEngine`/`LogScaleEngine`/`DateScaleEngine` | 自动刻度划分引擎 | 源库刻度引擎族 |
| `DateAxis` | 日期时间刻度间隔决策（年/月/日/时/分/秒） | 源库日期工具 |
| `SeriesData` trait + `PointSeries`/`IntervalSeries`/`SetSeries`/`SampleSeries` | 数据系列抽象与适配器 | 源库系列容器 |
| `RasterData` trait + `MatrixRaster`/`GridRaster` | 栅格数据抽象（矩阵/网格） | 源库栅格容器族 |
| `Spline` + `SplineBasis`/`SplineCubic`/`SplineLocal` + `SplineParametrization` + `SplinePolynomial` | 样条族 | 源库样条七件套 |
| `CurveFitter` trait + `SplineCurveFitter`/`WeedingFitter` | 曲线拟合 + Douglas-Peucker 抽稀 | 源库拟合/抽稀器 |

### 5.2 引擎层（`engine/`，在迁移基础上扩展）

| 目标类型 | 功能 |
|----------|------|
| `PlotItem` trait | 图元协议：包围盒/图例/提示/可见性/裁剪绘制/脏区通知 |
| `PointMapper` | 数据→像素映射：多边形裁剪、越界过滤、折线分段 |
| `PlotLayout` | 绘图区布局引擎：标题/页脚/图例/轴/画布五区 + 轴间隔分配 |
| `AxisScaleDraw`/`RoundScaleDraw` | 线性/圆弧刻度绘制 + 标签格式化钩子 |
| `LegendModel`/`LegendEntry`/`PlotLegendItem` | 图例数据模型 + 绘图内图例图元 + 动态网格布局 |
| `OverlayPainter` | overlay 渲染协议（交互层共用） |
| 导出：`render_svg`（扩展迁移实现）/`render_png`（`export-png`）/`render_pdf`（`export-pdf`） | 渲染导出（PDF 复用本体 `src/pdf/`） |

### 5.3 2D 图元族（`items/`）

| 目标类型 | 功能 |
|----------|------|
| `CurveItem` | 曲线：折线/阶梯/棒图/点/符号五种样式 + 基线填充 + 拟合器集成 |
| `BarsItem` | 柱状：单组/多组分组/堆叠 + 柱符号 |
| `HistogramItem` | 直方图（区间样本柱） |
| `IntervalCurveItem` | 区间曲线（上下界带/区间条） |
| `SpectroCurveItem` | 值着色点曲线（点按值取色） |
| `SpectrogramItem` | 光谱图：栅格数据→色映射图像 + 等值线模式 |
| `BoxPlotItem` | 箱线图 |
| `TradingItem` | 交易曲线（OHLC/烛台，引擎层；不依赖 finance） |
| `VectorFieldItem` | 矢量场（矢量符号：箭头/风向标/矩形） |
| `ShapeItem` | 形状图元（多边形/圆/矩形/路径，填充+描边） |
| `ZoneItem` | 区间带图元（x/y 区间高亮） |
| `MarkerItem`/`ArrowMarkerItem` | 点/文本标记、箭头标记 |
| `GridItem`/`AxisScaleItem` | 笛卡尔网格、镜像刻度轴图元 |
| `MarkerSymbol`/`BarSymbol`/`IntervalBar`/`VectorSymbol` | 符号族统一定义 |

### 5.4 极坐标族（`polar/`，feature `polar`）

| 目标类型 | 功能 |
|----------|------|
| `PolarChart` | 极坐标容器：径向/角向刻度、布局、图元注册 |
| `PolarCurve`/`PolarMarker` | 极坐标曲线/标记 |
| `PolarGrid` | 极坐标网格（同心圆+辐射线） |
| `PolarSpectrogram` | 极坐标光谱图 |
| `PolarFitter` | 角度环绕拟合（跨 ±180° 平滑） |
| 极坐标交互与导出 | 拾取/缩放/平移（复用 `interact`）+ SVG 导出 |

### 5.5 交互族（`interact/`，feature `interact`）

| 目标类型 | 功能 |
|----------|------|
| `EventPattern` | 鼠标/键盘组合模式定义 |
| `SelectionMachine` trait + `PointSelect`/`RectSelect`/`PolygonSelect`/`ClickPattern` | 选择器状态机族 |
| `PlotPicker` | 橡皮筋 + 跟随文本 + overlay 渲染 |
| `WheelZoomer`/`AxisZoomer`/`CanvasZoomer` | 滚轮轴缩放/矩形轴缩放/画布整体缩放 |
| `DragPanner`/`CachedPanner` | 实时平移/像素缓存平移 |
| `AxisRescaler` | 缩放后固定尺寸重定标 |
| `DataPointPicker`/`PickerGroup` | 数据点拾取（最近点搜索 + 组管理） |
| `DirectPainter` | 局部快速重绘（**前提**：本体渲染管线支持审计，见 M4-08） |

### 5.6 表盘族（`meter/`，feature `meter`）

| 目标类型 | 功能 |
|----------|------|
| `ScaleSlider` | 带刻度滑杆（槽/把手/刻度双布局；区别于本体无刻度协议的 `Slider`） |
| `RotaryWheel` | 无限旋转滚轮（环绕模式、鼠标/触摸） |
| `Knob` | 旋钮（旋钮+指示+刻度环） |
| `Dial`（迁移）+ `DialNeedle`（新增指针组件族） | 表盘 + 简/旋转/金属指针 |
| `CompassRose` | 玫瑰装饰绘制组件（圆/扇形玫瑰） |
| `Counter` | 计数器（+/- 按钮数字输入） |
| `Thermometer` | 温度计（管/液体/刻度/警示区） |
| `RangeGauge` | 双值区间仪表（迁移 `Gauge` 的区间化扩展，仅在实测有调用方时保留） |

### 5.7 多图容器族（`figure/`，feature `figure`）

| 目标类型 | 功能 |
|----------|------|
| `PlotFigure` | 多图网格容器（比例控制、标题/页脚区） |
| `FigureGrid`/`FigureSplitter` | 网格布局 + 可拖分割 |
| `ParasitePlot` | 寄生绘图（共享画布区、任意多轴、宿主-寄生关系管理） |
| `FigureExport` | 多图整体导出 |

### 5.8 3D 族（`spatial3d/`，feature `spatial3d`）

> 全部建立在本体既有底座上：`rust_widgets::render::{mesh3d, projection, math3d}` + `rust_widgets::gpu`（阶梯选卡，原则 #45/#46）。

| 目标类型 | 功能 |
|----------|------|
| `Chart3D` | 3D 容器（视图变换/光照/渲染循环/图元列表，容器不持数据） |
| `Surface3D`/`Function3D`/`ParametricSurface3D` | 曲面图元 + z=f(x,y) 采样 + 参数曲面 |
| `Bar3D`/`Waterfall3D`/`Line3D`/`Label3D` | 3D 柱/瀑布/线/标签 |
| `CoordSystem3D`/`Axis3D`/`Legend3D` | 3D 坐标系统/轴/图例 |
| `Theme3D`（10 预设）+ `Color3D` trait + `ColorMap3DAdapter` | 3D 主题（默认/暗色/科学/暖/冷/绘图风/大地/海洋/高对比/演示）+ 色映射桥接 `base::ColorMap` |
| `Enrichment3D` trait + `Cone3D`/`CrossHair3D`/`Dot3D`/`Arrow3D`/`Box3D` | 3D 修饰物族 |
| `GridMapping3D`/`AutoScaler3D`/`LinearScale3D`/`LogScale3D` | 3D 网格映射/自动定标 |
| `MeshIO`/`BitmapWriter` | 网格文本读取/位图写出 |
| `Viewport3D` | 多视口 multi-plot |

---

## §6 开发步骤 M0–M10（详细条目）

> 条目 ID：`B33-M<期>-<序>`。每条含【范围】与【验收】。执行纪律见 §9。
> 迁移期（M1）在基础层（M0）之后：迁移时引擎改用 `base/` 的新抽象，避免二次返工。

### M0 — crate 骨架与基础层

| ID | 范围 | 验收 |
|----|------|------|
| B33-M0-01 | crate 脚手架：嵌套包 Cargo.toml（对齐 suites 的 include/lints 模式）、README、§3.3 feature 定义 | `cargo check -p rust-widgets-plots` 通过；空 feature 组合 `--no-default-features` 通过 |
| B33-M0-02 | `Interval` + `IntervalBound`：边界标志、交/并/延展/规范化 | 边界用例单测全绿（空区间、退化区间、浮点边界） |
| B33-M0-03 | 样本族 + `BoxStats` | 统计量单测（奇偶长度、重复值） |
| B33-M0-04 | `Point3`/`PolarPoint` + 数值工具 | 类型转换与角度规范化单测 |
| B33-M0-05 | `polygon_clip`/`segment_clip` | 裁剪用例单测（全出/全入/跨界/退化） |
| B33-M0-06 | `bezier_eval` | 求值精度单测（端点插值性质） |
| B33-M0-07 | 色映射族（含 22 预设表） | 预设端点色单测 + 中点插值单测 |
| B33-M0-08 | `ScaleDivision` + `ScaleTransform`（线性/对数/幂） | 对数轴刻度单测；零/负输入诚实处理（无 panic） |
| B33-M0-09 | `ScaleEngine` 族 + `DateAxis` | 自动刻度单测（多数量级、日期跨月/跨年边界） |
| B33-M0-10 | `SeriesData` 族 + `RasterData` 族 | 越界访问返回 `None` 单测；空数据不 panic |
| B33-M0-11 | 样条族 + `CurveFitter`/`WeedingFitter` | 端点过点性质单测 + 抽稀误差上界单测 |

### M1 — 迁移期（本体 → plots，除 finance）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M1-01 | 引擎层五文件迁移（§4.1 前五行）+ 改接 `base/` 抽象 | `cargo check -p rust-widgets-plots` + 引擎测试随迁全绿 |
| B33-M1-02 | 控件迁移：六控件 + `chart_surface/`（§4.1） | 控件单测随迁全绿；`WidgetKind` 引用改从本体导入（路径依赖） |
| B33-M1-03 | `mini_chart.rs` + `dial.rs` 迁移 | 同上 |
| B33-M1-04 | 伴侣迁移（`AxisPicker`/`AxisEdge`）+ `binding.rs` + `sample.rs` | 原则 #54 单定义核对：`AxisEdge` 全仓唯一 |
| B33-M1-05 | 本体引用面清理（§4.2 全表逐行） | 本体 `cargo check` 零悬空引用；grep 图表旧路径命中为零 |
| B33-M1-06 | 调用方核对与更新：demo/cookbook/cli/benches/examples | 调用方逐处 grep 清单入日志（原则 #21-b） |
| B33-M1-07 | 迁移收尾：CHANGELOG + `docs/MIGRATION_GUIDE.md` 破坏性迁移说明；本体与 plots 双方全量验证一次 | 双 `cargo check`/`test` 全绿；迁移文档落地 |
| B33-M1-08 | **缺口审计与补齐登记**：§4.1 每个迁移控件/引擎件逐一对照源库对应功能面（属性/样式/数据形态/交互/导出五个维度），产出缺口表填入 §4.2，并生成 `B33-GAP-xx` 条目；缺口补齐实现按条目执行（落在 M2 前插入的 GAP 批次或并入对应族期次） | §4.2 表逐控件填写完整（无缺口也要写「核对无缺口」及对照维度证据）；每条 GAP 有自有命名目标与验收标准 |

### M2 — 引擎层扩展（图元框架）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M2-01 | `PlotItem` trait + 注册表（包围盒/图例/提示/可见性） | trait 单测：图元增删、可见性过滤 |
| B33-M2-02 | `PointMapper`（裁剪/越界过滤/分段） | 大幅越界折线分段单测（有界输出断言） |
| B33-M2-03 | `PlotLayout` 五区布局引擎 | 极端尺寸布局单测（极窄/极宽、无标题/无图例） |
| B33-M2-04 | `AxisScaleDraw`/`RoundScaleDraw` + 标签格式化钩子 | 刻度标签格式化单测 |
| B33-M2-05 | `LegendModel`/`PlotLegendItem` + 动态网格布局 | 多列折行布局单测 |
| B33-M2-06 | `Plot2D` headless 容器（图元+轴+网格+图例聚合） | 组装冒烟：3 图元 + 双轴 + 图例 → SVG 快照对比 |
| B33-M2-07 | 导出扩展：`render_png`（`export-png`）/`render_pdf`（`export-pdf`，复用本体 `src/pdf/`） | 两导出目标各一个往返/尺寸断言测试 |

### M3 — 2D 图元族（items/）

每条目统一验收：类型可编译 + 单元测试（含空数据/单点/全越界三个退化用例，原则 #5）+ 一个 SVG 快照（`tests/snapshots/plots/`）。

| ID | 范围 |
|----|------|
| B33-M3-01 | `CurveItem`（五样式 + 基线填充 + 拟合器集成） |
| B33-M3-02 | `BarsItem`（分组/堆叠/柱符号） |
| B33-M3-03 | `HistogramItem` |
| B33-M3-04 | `IntervalCurveItem` |
| B33-M3-05 | `SpectroCurveItem` |
| B33-M3-06 | `SpectrogramItem`（图像/等值线两模式） |
| B33-M3-07 | `BoxPlotItem` |
| B33-M3-08 | `TradingItem`（OHLC/烛台引擎层） |
| B33-M3-09 | `VectorFieldItem` + `VectorSymbol` 族 |
| B33-M3-10 | `ShapeItem` |
| B33-M3-11 | `ZoneItem` |
| B33-M3-12 | `MarkerItem`/`ArrowMarkerItem` |
| B33-M3-13 | `GridItem`/`AxisScaleItem` |
| B33-M3-14 | `MarkerSymbol`/`BarSymbol`/`IntervalBar` 符号统一定义 |

### M4 — 交互族

| ID | 范围 | 验收 |
|----|------|------|
| B33-M4-01 | `EventPattern` | 模式匹配单测 |
| B33-M4-02 | 选择器状态机族 | 每状态机：状态转移表单测（含中途取消） |
| B33-M4-03 | `PlotPicker`（橡皮筋/跟随文本/overlay） | overlay 几何单测 + 状态文本单测 |
| B33-M4-04 | `WheelZoomer`/`AxisZoomer`/`CanvasZoomer` | 缩放界限钳制单测；禁用轴不缩放单测 |
| B33-M4-05 | `DragPanner`/`CachedPanner` | 平移边界单测；缓存失效单测 |
| B33-M4-06 | `AxisRescaler` | 固定尺寸重定标单测（缩放→回弹路径） |
| B33-M4-07 | `DataPointPicker`/`PickerGroup` | 最近点搜索单测（含空序列） |
| B33-M4-08 | `DirectPainter` | **前置审计**：本体渲染管线是否支持脏区局部重绘；支持则实现，不支持则具名延后（§8）并记录审计证据 |

### M5 — 极坐标族（feature `polar`）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M5-01 | `PolarChart` 容器（径向/角向刻度、布局、图元注册） | 布局单测 + 容器冒烟 SVG |
| B33-M5-02 | `PolarCurve`/`PolarMarker` | 跨 ±180° 曲线单测 |
| B33-M5-03 | `PolarGrid` | 同心圆/辐射线几何单测 |
| B33-M5-04 | `PolarSpectrogram` | 栅格→色图单测 |
| B33-M5-05 | `PolarFitter` | 环绕拟合连续性单测 |
| B33-M5-06 | 极坐标交互复用 + 导出 | 拾取命中单测 + SVG 快照 |

### M6 — 表盘族（feature `meter`）

每条目统一验收：交互事件单测（键盘/滚轮/拖动）+ 数值钳制单测 + capability 属性面单测。

| ID | 范围 |
|----|------|
| B33-M6-01 | 抽象滑块协议（范围/步进/翻转/刻度） |
| B33-M6-02 | `ScaleSlider` |
| B33-M6-03 | `RotaryWheel` |
| B33-M6-04 | `Knob` |
| B33-M6-05 | `DialNeedle` 指针组件族（迁移 `Dial` 的指针扩展） |
| B33-M6-06 | `CompassRose` 玫瑰绘制组件 |
| B33-M6-07 | `Counter` |
| B33-M6-08 | `Thermometer` |

### M7 — 多图容器族（feature `figure`）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M7-01 | `PlotFigure` + `FigureGrid` | 网格比例分配单测（含零行列拒绝） |
| B33-M7-02 | `FigureSplitter` | 拖动分割边界单测 |
| B33-M7-03 | `ParasitePlot`（宿主-寄生关系、多轴共享画布） | 寄生轴布局单测 + 关系管理单测 |
| B33-M7-04 | `FigureExport` 多图导出 | 双子图导出快照 |

### M8 — 3D 族（feature `spatial3d`）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M8-01 | `GridMapping3D`/`AutoScaler3D`/`LinearScale3D`/`LogScale3D` | 自动定标单测 |
| B33-M8-02 | `Surface3D`（网格数据→`Mesh3D`，基于本体 mesh3d） | 网格生成单测（行/列序约定断言） |
| B33-M8-03 | `Function3D`/`ParametricSurface3D` 采样 | 采样密度/域断言单测 |
| B33-M8-04 | `Bar3D`/`Waterfall3D` | 柱/瀑布 mesh 生成单测 |
| B33-M8-05 | `Line3D`/`Label3D` | 线投影/标签锚定单测 |
| B33-M8-06 | `CoordSystem3D`/`Axis3D`/`Legend3D` | 轴刻度投影单测 |
| B33-M8-07 | `Theme3D`（10 预设）+ `Color3D`/`ColorMap3DAdapter` | 预设完整性单测（每预设字段全非默认可辨） |
| B33-M8-08 | `Enrichment3D` 修饰物族 | 每修饰物 mesh 生成单测 |
| B33-M8-09 | `Chart3D` 容器（视图/光照/渲染循环，GPU 阶梯对齐原则 #45/#46）+ `MeshIO`/`BitmapWriter` | 容器冒烟 + IO 往返单测 |
| B33-M8-10 | `Viewport3D` 多视口 | 视口划分单测 |

### M9 — 本体核心配合（kind/JSON/a11y/capability/FFI）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M9-01 | 本体 `kind.rs` 新增控件级变体：`Plot2D`/`PolarChart`/`Chart3D`/`PlotFigure`/`ParasitePlot`/`ScaleSlider`/`RotaryWheel`/`Knob`/`Counter`/`Thermometer` | 零孤儿核对（原则 #22）：每变体 → plots 实现路径映射表；name/分组方法补全 |
| B33-M9-02 | JSON `infer_kind` 新映射 + a11y 角色映射 + routing 清单扩充 | 推断单测（每个新 kind 一个名字）+ a11y 单测 |
| B33-M9-03 | plots `capability.rs`：迁移图表记录 + 新增控件记录（属性/事件类型对称，原则 #95/#96） | JSON 往返测试全绿 |
| B33-M9-04 | capability schema 导出覆盖新控件（`export_capability_schema` 示例路径） | schema 导出含全部新控件且可载入 |
| B33-M9-05 | demo/gallery/cookbook 接入新图表（`charts` 默认组 + 各 feature 组各一例） | 每组一个可运行 demo；`main` 保持入口桩模式 |

### M10 — 收尾

| ID | 范围 | 验收 |
|----|------|------|
| B33-M10-01 | 全量验证矩阵：本体 + plots，各 feature 组合 `--no-default-features --features <组>`（原则 #48），`cargo check`/`test`/`clippy` 零警告（原则 #10） | 输出全绿证据入 `docs/log/` |
| B33-M10-02 | 文档：README、`docs/WIDGET_GALLERY.md`、模块分层注释（原则 #49 两层职责声明） | 文档与代码一致性抽查 |
| B33-M10-03 | §11 追踪表完成率回写（原则 #7）+ 未闭合条目逐条原因（原则 #105 口径） | 追踪表零空白 |

---

## §7 本体核心配合改动清单（汇总）

1. **kind.rs 新变体**（B33-M9-01 列表）；迁移图表的既有变体**原地保留**。
2. **JSON/a11y/routing**：新 kind 的名字映射与角色映射（B33-M9-02）。
3. **引用面收缩**（M1 执行 §4.2）：本体对已迁类型的导出、coercion、构造、FFI 默认项全部移除或改指。
4. **`nice_tick_step` 上移本体 core 数学**（决策 D5）：本体 timeline 与 plots 引擎共用单一定义（原则 #54）。
5. **新增 kind 的 a11y/schema/FFI 面**与本体既有控件同规格接入（B33-M9-02/03/04）。
6. **本体不新增对 plots 的依赖**（决策 D1 结构约束）；本体侧只为新 kind 保留元数据。

---

## §8 具名排除与延后（原则 #105：不计入闭合）

| 排除项 | 理由（实测收益为零或负） | 性质 |
|--------|--------------------------|------|
| SIMD argmin/argmax 专用实现 | Rust 迭代器 + 本体既有性能面覆盖；仅当基准测试证明热点时再立项 | 延后（证据门控） |
| 源库 pyplot 桥（对接 Python 绘图生态的胶水） | 纯 Rust 语境无对应宿主，零调用方 | 排除 |
| 源库样式表录制器 | 对接其底层框架特有样式机制，本仓无该机制 | 排除 |
| 源库 GL 画布变体三件套（GL/OpenGL 画布 widget） | 本体 GPU 路线（`src/gpu` 阶梯）已承载 GPU 承载面；按原则 #53 以运行时能力表达，不为「支持 GPU 的平台」单独开 API 分叉 | 排除（能力并入 `Chart3D`/`spatial3d`） |
| 源库矢量导出胶水（GL2PS 类） | 以 SVG/PDF 导出替代（正收益替代，非缺口） | 排除 |
| 模拟时钟（表盘族） | 本体已有 `Clock`（`display_widgets/clock.rs`），不重复实现（原则 #51 判据：无实测重复） | 排除 |
| 本体 `Compass` 的迁移 | kind 登记为 special（地图承载场景），非图表家族；`CompassRose` 组件留在 plots 供图元使用 | 排除（本体保留） |
| `DirectPainter`（若 M4-08 审计不支持脏区重绘） | 审计证据为准；不支持时实现即「reported success for something that did not happen」 | 延后（审计门控） |
| `RangeGauge`（若无实测调用方） | 原则 #51：无调用方的抽象不建 | 延后（调用方门控） |
| 源库 designer/合成文件/示例工程/基准工程 | 非图表功能本体 | 排除 |

---

## §9 验证纪律（对齐原则 #55–#59、#102–#104）

1. **中间轮次不跑全量门控**；每条目只做定点验证（`cargo check -p rust-widgets-plots`、单测过滤）。
2. **最后一次性全量**：本体 + plots 的 `check`/`test`/`clippy` 与 feature 矩阵（M10-01），且只在最后一次代码改动之后跑（原则 #102）。
3. **一切长命令显式超时**（原则 #58）：全量 ≥30 分钟、定点 ≥10 分钟；门禁脚本内部走 `tools/lib_timeout.sh`。
4. **退化输入三件套**为每个新类型的默认测试门槛：空数据、单点、全越界（原则 #5）。
5. **SVG 快照**为图元默认验收介质（分辨率无关、可 diff），路径 `tests/snapshots/plots/`。
6. 文档/门控脚本改动不触发全量重跑（原则 #102 口径）。

---

## §10 风险与决策记录

| ID | 决策/风险 | 内容 |
|----|-----------|------|
| D1 | 迁移是破坏性变更 | 本体公开 API 移除图表导出。原则 #21 放行条件逐条满足：a) 收益=图表全集单 crate 收口（本计划 §2 实测底账）；b) 调用方逐处核对（B33-M1-06 清单入日志）；c) 迁移说明（B33-M1-07）；d) 门控与测试同步更新（M1-05）。**结构约束：本体不反向依赖 plots**（嵌套包模型）。 |
| D2 | kind 零孤儿口径 | 迁移后本体单独构建时图表 kind 无构造入口——与 finance 系列现状一致，非缺陷；零孤儿审计对象是 **plots 对其所声明 kind 的实现完整性**（B33-M9-01）。 |
| D3 | 3D 的 GPU 依赖 | `spatial3d` 必须走本体 `gpu` 阶梯（PRIMARY→GL→CPU），降级可见（原则 #45/#46）；GPU 不可用宿主 = feature 不启用，诚实报错而非假实现。 |
| D4 | 3D 的 unsafe | 若 mesh 上传/GPU 接线需要 unsafe，前置安全前提必须注释声明（用户编码约束 4）；优先用本体既有安全封装（`Mesh3D::new` 已带校验）。 |
| D5 | `nice_tick_step` 归属 | 上移本体 core 数学（通用「nice 数」算法），本体 timeline 与 plots 引擎共用单一定义；**不**复制两份（原则 #54）。 |
| D6 | 单文件行数阈值 | 任何新文件 >5000 行即拆（原则 #9）；`items/` 按图元一族一文件天然规避。 |
| D7 | 引擎与图元两套并存 | 迁移引擎（`engine/charts.rs` 的 headless 渲染器，服务于控件）与新增图元框架（`items/`，服务于 `Plot2D` 组合）是**两个显式分层**，按原则 #49 在两处模块文档写明职责边界与互不替代的理由；若实施中实测出真实重复，按 #101 合并。 |
| D8 | 表盘族与本体既有控件 | 本体 `Slider`/`Clock`/`Compass` 不动；plots 新表盘控件命名避开（§1.4），capability 属性面各自独立。 |
| D9 | 迁移图表以源库功能面为对照基线 | 用户指令（2026-12-14）：迁移的图表相对源库有功能缺失的，参照源库补齐。执行机制 = M1-08 五维度缺口审计（属性/样式/数据形态/交互/导出）→ §4.2 登记 → `B33-GAP-xx` 条目逐条闭环；补齐实现遵循自有命名与红线（§0.2/§1），不逐类照抄源库 API 形态。 |

---

## §11 追踪表（完成率随执行轮回写）

> 状态图例：`☐ 未开始` / `◐ 进行中` / `☑ 已闭合`。闭合口径 = 该条目【验收】全部实测通过并留证据（原则 #1/#105）。

| 期 | 条目范围 | 计数 | 状态 | 完成率 |
|----|----------|------|------|--------|
| M0 | B33-M0-01 … 11 | 11 | ☐ | 0/11 |
| M1 | B33-M1-01 … 08 | 8 | ☐ | 0/8 |
| GAP | B33-GAP-xx（M1-08 审计产出，动态计数） | 0 | ☐ | 0/0 |
| M2 | B33-M2-01 … 07 | 7 | ☐ | 0/7 |
| M3 | B33-M3-01 … 14 | 14 | ☐ | 0/14 |
| M4 | B33-M4-01 … 08 | 8 | ☐ | 0/8 |
| M5 | B33-M5-01 … 06 | 6 | ☐ | 0/6 |
| M6 | B33-M6-01 … 08 | 8 | ☐ | 0/8 |
| M7 | B33-M7-01 … 04 | 4 | ☐ | 0/4 |
| M8 | B33-M8-01 … 10 | 10 | ☐ | 0/10 |
| M9 | B33-M9-01 … 05 | 5 | ☐ | 0/5 |
| M10 | B33-M10-01 … 03 | 3 | ☐ | 0/3 |
| **合计** | | **84 + GAP 动态** | | **0/84** |

### 11.1 人工确认项追踪

| ID | 事项 | 状态 |
|----|------|------|
| C1 | `docs/blue/principle.md` 不存在，暂以 `docs/plans/principle.md` 为基线 | ⚠️ 待确认 |

---

## §12 每轮汇报模板（硬性规则 5 对齐）

每完成一个文件/模块，汇报必须包含三段：

```
【✅已完成：Plan第 B33-Mx-yy】
已实现内容：<一句话范围 + 文件路径>
核对清单：与本文档条目逐条对照（完成/进行中/未开始）
当前剩余未完成条目：<剩余 B33 条目列表（含计数，口径按 §11）>
```

未闭合条目不得标绿；具名排除/延后项按 §8 口径单独列出，不计入闭合（原则 #105）。
