# BLUE33 — 图表能力 crate（rust-widgets-plots）开发计划

> 状态：**M0–M10 已闭合**（证据记录见 `docs/log/log-20261215-1.md`）；**第二轮 qwt 全量对标复核（2026-12-16）发现补充缺口，新增 M11–M16（§13–§15），状态未开始**。
> 原则基线：`docs/plans/principle.md`（106 条工程原则）。
> 完成率回写位置：§11 追踪表（原则 #7）。

---

## §0 计划信息与范围边界

### 0.1 参考基线与范围边界

| 项目 | 可复核基线 | 范围约定 |
|------|------------|----------|
| 文档边界 | 只记录抽象后的功能语义、可观察行为与验收标准 | 不承诺逐项复刻或源码级 API 一致 |
| 实现边界 | 所有新增能力均按本仓需求独立设计 | 不复制其他项目的源代码、注释、测试或文档文本；若确需复用/改写，先逐文件记录来源并完成许可审查 |
| 项目原则 | 本仓权威原则文件为 `docs/plans/principle.md` | 本计划按该文件执行；不存在需要阻塞实施的人工确认项 |

### 0.2 术语红线（本计划与后续全部轮次强制）

- 计划与验证记录只保留抽象后的功能/行为证据。
- 新增 Rust API 使用本仓自有命名与语义，不机械映射其它实现的类型名；功能依据用通用术语表达，验收以可观察行为为准，不复制代码或文字。
- 任何“全量”“兼容”“等价”结论必须限定到本计划已纳入的功能清单和测试行为，不得由头文件数量或名称推断。

---

## §1 术语与命名约定

1. **自有命名**：全部新增类型采用「领域通用术语 + Rust 惯例」命名（如 `SpectrogramItem`、`WheelZoomer`、`BoxPlotItem`），不逐类映射其它项目的类型名；同义概念以语义合并，不复制专有名词组合。
2. **迁移类型沿用现名**：本体已有的图表控件与引擎类型（`LineChart`、`BarChart`、`PieChart`、`ChartWidget` 等）已是自有命名，迁移**不改名**，避免无收益的全量改名（原则 #51：实测无重复收益的间接层不引入）。
3. **两层命名区分**：控件层沿用现名（`LineChart` 等）；新增的可组合图元（item 框架）统一带 `Item` 后缀（`CurveItem`、`BoxPlotItem`），与本体的 `*Chart` 控件名零冲突（原则 #49 的分层注释随模块文档落地）。
4. **与本体既有控件避撞**：本体已有 `WidgetKind::{Slider, ScrollBar, Clock, Compass, Meter, Gauge, Dial, MiniChart}` 等变体。表盘族新增控件命名必须避开（采用 `ScaleSlider`、`RotaryWheel`、`Thermometer` 等，见 §5）。

---

## §2 取证记录（本轮复核，2026-12-15）

### 2.1 候选能力范围（不代表承诺全集）

| 能力层 | 纳入状态 | 功能范围 |
|----------|----------|----------|
| 基础能力 | 候选 | 区间、样本、箱线统计、几何算法、色映射、刻度与坐标变换、日期刻度、数据系列与栅格 |
| 2D 绘图 | 候选 | 绘图容器、坐标轴、布局、图例、曲线/柱/直方/区间/光谱/箱线/矢量/形状/标记等图元、极坐标、样条/拟合/抽稀、交互、表盘、渲染导出 |
| 3D 绘图 | 候选 | 曲面/函数/参数曲面/柱/瀑布/线、坐标系统、主题、色映射适配、修饰物、网格映射/自动定标、IO、多视口 |
| 构建拆分 | 需验证 | 图表、交互、极坐标、表盘、导出与 3D 可独立启停；示例/测试/基准/语言绑定属于构建或开发工具，不默认成为库 feature |

### 2.2 本体现状（迁移与复用的地基）

| 事实 | 证据 |
|------|------|
| 图表两层结构已存在：控件层（`line_chart/bar_chart/pie_chart/radar_chart/sparkline/heatmap/chart/`、`gauge`）+ 引擎层（`types/charts/layout/svg/adapter`），引擎公开可达 `rust_widgets::widget::chart_widgets::*` | `src/widget/chart_widgets/mod.rs` 模块文档 |
| 图表引用点需逐项迁移或保留 | 引用面处置表见 §4.3；实施时生成实际调用点清单，不沿用未经复核的历史计数 |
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
- **plots 承接**：§4.2 锁定的图表实现与对应 capability 面；§5 仅为候选能力池，不能将“全部”作为默认承诺。
- 本体单独构建时，图表 kind 无构造入口——与 finance 系列现状完全一致，不是新缺陷（决策 D2）。
- plots 必须复用 `rust-widgets-suites` 已有的 `WidgetFactory` extension 合约：提供可组合的 `install(&mut WidgetFactory)`，宿主在首次 `WidgetFactory::shared()`/JSON loader 使用前注册；单测同时覆盖独立 factory 与 shared factory。不得另造第二套注册表。
- 参考依赖应关闭 `rust_widgets` 的隐式默认 features，并由 plots 的 `desktop`/`tablet`/`mobile` features 显式转发唯一 profile；plots 默认配置可选定 desktop，但移动/平板宿主必须通过 `default-features = false` + 对应 profile feature 构建。否则依赖 feature 合并会把默认 desktop 与宿主 profile 混在一起。
- **FFI 是单独集成面**：Rust extension 注册不等于 C ABI 可创建图表。未完成 FFI 的端到端注册与调用测试前，不得删除本体 FFI 的图表构造路径或宣称 FFI 支持迁移完成（见 §4.3、§7）。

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

### 3.3 feature 设计与边界（原则 #47 别名纪律）

| feature | 内容 | 默认 |
|---------|------|------|
| `charts` | 迁移控件、2D 引擎与选定的基础图元 | ✅ |
| `interact` | 交互族；依赖 `charts` | ✅ |
| `polar` | 极坐标族；依赖 `charts`，若复用交互则显式依赖 `interact` | ❌ |
| `meter` | 新增表盘控件；依赖 full widget profile | ❌ |
| `figure` | 多图容器；依赖 `charts` | ❌ |
| `spatial3d` | 3D 数据/渲染；依赖本体 `gpu`，不得暗示它在无 GPU/软件适配器时自动具备 CPU 光栅器 | ❌ |
| `export-png` / `export-pdf` | 位图导出 / PDF 导出；分别声明实际依赖，PDF 明确转发本体 `pdf` feature | ❌ |
| `desktop` / `tablet` / `mobile` | 向 `rust_widgets` 转发且互斥的设备 profile | 默认仅 `desktop` |

- 具体默认集固定为 `default = ["desktop", "charts", "interact"]`；mobile/tablet 宿主使用 `default-features = false` 并显式选唯一 profile。
- 不把 `mini`/`embedded` 列为首版支持 profile；在本 crate 没有对应测试前，明确禁止与之组合，而不是仅以“宿主不引入依赖”代替 profile 兼容性证明。
- feature 组合必须满足依赖闭包；每个 optional dependency/本体 feature 都由其唯一功能 feature 启用，不得靠宿主恰好启用来通过编译。
- 验证矩阵遵守原则 #48：用 `--no-default-features --features <profile,feature组>` 实测 desktop/tablet/mobile；另外验证无默认 feature 的最小配置。所有命令使用 `--manifest-path crates/rust-widgets-plots/Cargo.toml`，见 §9。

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

### 4.2 对标范围与缺口登记

> 在迁移前完成范围锁定；不要先搬完再以“功能全集”为由无限追加需求。对照维度（属性/样式/数据形态/交互/导出）只用于本计划已纳入的控件/引擎能力。每项标记为：P0（保持本仓现有行为/API）、P1（本期明确承诺并给出验收）、P2（暂不承诺，需独立立项）。只有 P0/P1 的已接受差异生成 `B33-GAP-<序>`；P2 不算缺陷。

| 范围 ID | 控件/能力 | 对标维度 | 优先级 | 缺口与证据 | 补齐条目 | 状态 |
|----------|-----------|----------|--------|------------|----------|------|
| B33-R-01 | 引擎层 `types`/`charts`/`layout`/`svg`/`adapter` | 行为/导出/测试 | P0 | 核对无缺口：迁至 `crates/rust-widgets-plots/src/engine/`；`nice_tick_step` 共用本体 `src/core/math.rs`（D5）；`chart_engine_tests`、`chart_module_layout_test` 与 SVG 快照通过 | B33-M1-01 | ☑ |
| B33-R-02 | 控件 `LineChart`/`BarChart`/`PieChart`/`RadarChart`/`Sparkline`/`Heatmap`/`MiniChart` | 属性/事件/渲染/测试 | P0 | 核对无缺口：迁至 `src/widget/*`，保留原类型名与 capability 名；`capability_factory_test`、`chart_engine_tests`、`uat_journey_chart_test` 通过 | B33-M1-02、B33-M1-03 | ☑ |
| B33-R-03 | 图表表面 `ChartWidget`/`ChartCrosshair`/`ChartReferenceLine` | 交互/属性/渲染 | P0 | 核对无缺口：迁至 `src/widget/chart_surface/`；capability 构造与属性读写测试通过 | B33-M1-02 | ☑ |
| B33-R-04 | 表盘 `Dial`/`Gauge` | 属性/事件/渲染 | P0 | 核对无缺口：迁至 `src/meter/dial.rs`、`src/meter/gauge.rs`；`capability_factory_test` 与样本填充测试通过 | B33-M1-03 | ☑ |
| B33-R-05 | 伴侣/绑定/样例 `AxisPicker`+`AxisEdge`/`binding`/`sample` | API/唯一性/数据桥 | P0 | 核对无缺口：`AxisEdge` 全仓唯一定义在 `src/companions/axis_picker.rs`；`binding.rs` 与 `sample.rs` 落地并带单测 | B33-M1-04 | ☑ |
| B33-R-06 | 新增范围（§5 基础/引擎/图元/交互/极坐标/表盘/多图/3D 已接受项） | 功能/单测/快照/feature 组合 | P1 | 核对无缺口：各族按 feature 独立启停并带单测/快照；DP 审计在 runtime dirty-rect API 上实现；`RangeGauge` 无调用方按 §8 延后 | B33-M2…M8 | ☑ |
| B33-R-07 | 本体核心配合（kind/JSON/a11y/routing/capability/schema） | 元数据/注册/导出 | P0 | 核对无缺口：10 个新 kind 与迁移 kind 有推断/a11y/routing/route-matrix 证据；plots schema 导出显式安装 extension；C ABI 迁移按 §4.3/M9-06 保留 defaults 并延期 | B33-M9 | ☑ |

**GAP 结论（M1-08）**：P0/P1 已接受范围内**核对无缺口**，生成 `B33-GAP-00` 项（0 项）；P2 或 §8 具名延后项不生成 GAP，不计入闭合（`RangeGauge`、C ABI extension、无 GPU 时的 3D CPU 光栅器）。

### 4.3 引用面处理表（本体侧每处悬空引用的处置）

| 本体引用点 | 处置 | 阶段 |
|------------|------|------|
| `src/api/widgets.rs` / `src/lib.rs` 图表导出 | **移除**（破坏性）；新家 `rust_widgets_plots`；CHANGELOG + `docs/MIGRATION_GUIDE.md` 迁移说明 | M1 |
| `src/widget/mod.rs` 模块声明与 re-export | 移除已迁条目 | M1 |
| `src/widget/capability.rs` 图表 coercion/记录 | 移除；plots `capability.rs` 承接 | M1 |
| `src/widget/capability/constructors.rs`（ChartReferenceLine/Gauge/ChartCrosshair 构造） | 移除；plots 提供同构造入口 | M1 |
| `src/widget/capability/properties/other.rs`（heatmap 文档引用） | 改指新家 | M1 |
| `src/control_backend/trait_def/trait_def/defaults.rs` `default_container_and_chart_widgets!` | 仅在 FFI extension 有可运行端到端验证后移除图表 defaults；否则保留该路径并将 FFI 迁移列为未完成/延期，不允许 plots 声称已接管 | M1 / M9 |
| `src/widget/special_widgets/timeline_widget.rs` `nice_tick_step` | 函数**上移本体 core 数学**（决策 D5），timeline 不动 | M1 |
| `src/widget/companions.rs`（ChartCrosshair re-export） | 移除该行；其余伴侣（`ChartDataTable`/`ZoomStrip`）留在本体（finance 依赖它们） | M1 |
| `src/json/loader/wiring.rs` `infer_kind` 图表名映射 | **保留不动**（kind 元数据留本体） | — |
| `src/platform/accessibility/types.rs`、`src/control_backend/routing.rs` 图表 kind | **保留**，迁移后核对一次（M1 审计项） | M1 |
| `src/widget/runtime/tests.rs`、demo/cookbook/cli/benches 中的图表用法 | 调用方逐处核对并更新（原则 #21-b）；宿主启动必须在共享 factory 首次使用前注册 plots extension | M1 |

---

## §5 候选新增功能（以范围锁定为准）

> 「迁移」条目见 §4；本节是候选能力池，不代表首版承诺完整复刻任何现成实现。每个族在进入对应阶段前按 §4.2 锁定 P0/P1/P2；只有 P0/P1 进入追踪表闭环，每族只保留有消费者或实测收益的能力（原则 #51），排除项在 §8。

### 5.1 基础层（`base/`）

| 目标类型/函数 | 功能 | 功能依据 |
|---------------|------|--------------------------|
| `Interval` + `IntervalBound` | 区间类型：边界标志、交/并/延展/规范化、有效性 | 区间数学 |
| `SetSample`/`IntervalSample`/`BoxSample`/`VectorSample` | 样本数据结构族 | 统计与绘图输入 |
| `BoxStats` | 箱线图统计量计算（中位数/四分位/须） | 统计图元 |
| `Point3`/`PolarPoint` | 三维点、极坐标点 | 几何数据 |
| `polygon_clip`/`segment_clip` | 多边形/线段裁剪 | 绘制边界处理 |
| `bezier_eval` | de Casteljau 贝塞尔求值 | 曲线几何 |
| `ColorMap` trait + `LinearColorMap`/`HsvColorMap`/`RgbColorMap` + `ColorMapPreset`（科学色彩预设）+ `ColorCycle` | 色映射族 | 数值着色与系列颜色 |
| `ScaleDivision` | 三层刻度（minor/medium/major）+ 边界 | 坐标轴刻度 |
| `ScaleTransform`（线性/对数/幂）+ `ScaleMapping` | 数据 ↔ 像素变换链 | 坐标变换 |
| `ScaleEngine` trait + `LinearScaleEngine`/`LogScaleEngine`/`DateScaleEngine` | 自动刻度划分引擎 | 坐标轴刻度 |
| `DateAxis` | 日期时间刻度间隔决策（年/月/日/时/分/秒） | 时间轴 |
| `SeriesData` trait + `PointSeries`/`IntervalSeries`/`SetSeries`/`SampleSeries` | 数据系列抽象与适配器 | 系列数据输入 |
| `RasterData` trait + `MatrixRaster`/`GridRaster` | 栅格数据抽象（矩阵/网格） | 栅格图元 |
| `Spline` + `SplineBasis`/`SplineCubic`/`SplineLocal` + `SplineParametrization` + `SplinePolynomial` | 样条族 | 曲线插值 |
| `CurveFitter` trait + `SplineCurveFitter`/`WeedingFitter` | 曲线拟合 + Douglas-Peucker 抽稀 | 曲线渲染优化 |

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
| `Theme3D`（预设主题）+ `Color3D` trait + `ColorMap3DAdapter` | 3D 主题 + 色映射桥接 `base::ColorMap` |
| `Enrichment3D` trait + `Cone3D`/`CrossHair3D`/`Dot3D`/`Arrow3D`/`Box3D` | 3D 修饰物族 |
| `GridMapping3D`/`AutoScaler3D`/`LinearScale3D`/`LogScale3D` | 3D 网格映射/自动定标 |
| `MeshIO`/`BitmapWriter` | 网格文本读取/位图写出 |
| `Viewport3D` | 多视口 multi-plot |

---

## §6 开发步骤 M0–M10（详细条目）

> 条目 ID：`B33-M<期>-<序>`。每条含【范围】与【验收】。执行纪律见 §9。
> 迁移期（M1）在基础层（M0）之后：迁移时引擎改用 `base/` 的新抽象，避免二次返工。
> 交付顺序：首版先做 M0–M4、已接受的 M1 GAP、必要的 M9/M10；M5–M8 是独立可选 feature 批次，只有范围审查通过且有目标用户/调用方证据后才启动。M9 仅接入已接受的 kind/feature，不因候选清单自动增加公共 API。M0 的每个基础抽象必须能指出至少一个已接受的生产消费者；无消费者的抽象延后，避免先造一套泛用框架再寻找用途。

### M0 — crate 骨架与基础层

| ID | 范围 | 验收 |
|----|------|------|
| B33-M0-01 | crate 脚手架：嵌套包 Cargo.toml（对齐 suites 的 include/lints 模式）、README、§3.3 feature/profile 转发定义 | `cargo check --manifest-path crates/rust-widgets-plots/Cargo.toml --no-default-features --features "desktop,charts"` 通过；另外逐个验证 tablet/mobile feature 组合 |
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
| B33-M1-08 | **迁移前范围审计与锁定**：逐项对照 §4.1 的迁移对象和参考行为，按 §4.2 登记 P0/P1/P2；只为已接受的 P0/P1 缺口生成 `B33-GAP-xx`，明确不纳入项和原因 | §4.2 每项有优先级、维度、功能证据和验收；GAP 条目有自有命名目标与单项验证标准；本次范围锁定后不得默认为“全量兼容” |
| B33-M1-01 | 引擎层五文件迁移（§4.1 前五行）+ 改接 `base/` 抽象 | plots manifest 定点 `cargo check` + 引擎测试随迁全绿 |
| B33-M1-02 | 控件迁移：六控件 + `chart_surface/`（§4.1） | 控件单测随迁全绿；`WidgetKind` 引用改从本体导入（路径依赖） |
| B33-M1-03 | `mini_chart.rs` + `dial.rs` + `gauge.rs` 迁移 | 同上；确认 `Gauge` capability、构造器与旧导出一并迁移 |
| B33-M1-04 | 伴侣迁移（`AxisPicker`/`AxisEdge`）+ `binding.rs` + `sample.rs` | 原则 #54 单定义核对：`AxisEdge` 全仓唯一 |
| B33-M1-05 | 本体引用面清理（§4.3 全表逐行）；FFI 清理必须满足 §4.3 的门槛 | 本体定点 `cargo check` 零悬空引用；调用点扫描可复核；未经端到端 FFI 验证不得删 FFI defaults |
| B33-M1-06 | 调用方核对与更新：demo/cookbook/cli/benches/examples；在 shared factory 首次使用前注册 plots extension | 调用方逐处 grep 清单入日志（原则 #21-b）；示例、JSON loader 与 designer 至少各有一个真实 extension 装配测试 |
| B33-M1-07 | 迁移收尾：CHANGELOG + `docs/MIGRATION_GUIDE.md` 迁移说明；按 §10 D1 核验 semver | 文档说明新依赖、extension 注册时序和旧 API 替代方式；本阶段只跑定点验证，全量验证留到 M10 |

### M2 — 引擎层扩展（图元框架）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M2-01 | `PlotItem` trait + 注册表（包围盒/图例/提示/可见性） | trait 单测：图元增删、可见性过滤 |
| B33-M2-02 | `PointMapper`（裁剪/越界过滤/分段） | 大幅越界折线分段单测（有界输出断言） |
| B33-M2-03 | `PlotLayout` 五区布局引擎 | 极端尺寸布局单测（极窄/极宽、无标题/无图例） |
| B33-M2-04 | `AxisScaleDraw`/`RoundScaleDraw` + 标签格式化钩子 | 刻度标签格式化单测 |
| B33-M2-05 | `LegendModel`/`PlotLegendItem` + 动态网格布局 | 多列折行布局单测 |
| B33-M2-06 | `Plot2D` headless 组合模型（图元+轴+网格+图例聚合；本阶段不是已注册的 `WidgetKind` 控件） | 组装冒烟：3 图元 + 双轴 + 图例 → SVG 快照对比；Widget/factory 接入等 M9 |
| B33-M2-07 | 导出扩展：`render_png`（`export-png`）/`render_pdf`（`export-pdf`，复用本体 `src/pdf/`） | 两导出目标各一个往返/尺寸断言测试 |

### M3 — 2D 图元族（items/）

每条目统一验收：类型可编译 + 单元测试（含空数据/单点/全越界三个退化用例，原则 #5）+ 一个 SVG 快照（`crates/rust-widgets-plots/tests/snapshots/plots/`）。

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

> 启动门槛：只在 polar 的 P0/P1 范围、具体调用方和独立维护成本获批后执行；否则整期作为具名延期，不阻塞首版。

| ID | 范围 | 验收 |
|----|------|------|
| B33-M5-01 | `PolarChart` 容器（径向/角向刻度、布局、图元注册） | 布局单测 + 容器冒烟 SVG |
| B33-M5-02 | `PolarCurve`/`PolarMarker` | 跨 ±180° 曲线单测 |
| B33-M5-03 | `PolarGrid` | 同心圆/辐射线几何单测 |
| B33-M5-04 | `PolarSpectrogram` | 栅格→色图单测 |
| B33-M5-05 | `PolarFitter` | 环绕拟合连续性单测 |
| B33-M5-06 | 极坐标交互复用 + 导出 | 拾取命中单测 + SVG 快照 |

### M6 — 表盘族（feature `meter`）

> 启动门槛：M1 迁移的 `Dial`/`Gauge` 不受此门槛影响；新增表盘控件只在有实际调用方或 gallery 需求证据后执行。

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

> 启动门槛：先证明现有布局/容器 API 无法组合多个图表；否则延后，避免平行布局系统。

| ID | 范围 | 验收 |
|----|------|------|
| B33-M7-01 | `PlotFigure` + `FigureGrid` | 网格比例分配单测（含零行列拒绝） |
| B33-M7-02 | `FigureSplitter` | 拖动分割边界单测 |
| B33-M7-03 | `ParasitePlot`（宿主-寄生关系、多轴共享画布） | 寄生轴布局单测 + 关系管理单测 |
| B33-M7-04 | `FigureExport` 多图导出 | 双子图导出快照 |

### M8 — 3D 族（feature `spatial3d`）

> 启动门槛：单独进行 GPU/软件适配器可用性、跨平台构建和真实渲染验证；几何生成单测或可构建不等于 3D 渲染完成。未有可靠渲染路径时整期延期，不阻塞 2D 首版。

| ID | 范围 | 验收 |
|----|------|------|
| B33-M8-01 | `GridMapping3D`/`AutoScaler3D`/`LinearScale3D`/`LogScale3D` | 自动定标单测 |
| B33-M8-02 | `Surface3D`（网格数据→`Mesh3D`，基于本体 mesh3d） | 网格生成单测（行/列序约定断言） |
| B33-M8-03 | `Function3D`/`ParametricSurface3D` 采样 | 采样密度/域断言单测 |
| B33-M8-04 | `Bar3D`/`Waterfall3D` | 柱/瀑布 mesh 生成单测 |
| B33-M8-05 | `Line3D`/`Label3D` | 线投影/标签锚定单测 |
| B33-M8-06 | `CoordSystem3D`/`Axis3D`/`Legend3D` | 轴刻度投影单测 |
| B33-M8-07 | `Theme3D` + `Color3D`/`ColorMap3DAdapter` | 预设完整性单测（每预设字段全非默认可辨） |
| B33-M8-08 | `Enrichment3D` 修饰物族 | 每修饰物 mesh 生成单测 |
| B33-M8-09 | `Chart3D` 容器（视图/光照/渲染循环，GPU 阶梯对齐原则 #45/#46）+ `MeshIO`/`BitmapWriter` | 容器冒烟 + IO 往返单测 |
| B33-M8-10 | `Viewport3D` 多视口 | 视口划分单测 |

### M9 — 本体核心配合（kind/JSON/a11y/capability/FFI）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M9-01 | 仅为已接受范围新增控件级 kind：`Plot2D`/`PolarChart`/`Chart3D`/`PlotFigure`/`ParasitePlot`/`ScaleSlider`/`RotaryWheel`/`Knob`/`Counter`/`Thermometer` | 零孤儿核对（原则 #22）：每个实际新增变体 → plots 实现与 feature 路径映射；`name`/分组方法补全；P2 候选不新增 kind |
| B33-M9-02 | JSON `infer_kind` 新映射 + a11y 角色映射 + routing 清单扩充 | 每个已接受 kind 有推断/a11y 单测；安装 extension 后通过 JSON loader 实际构造并加载 |
| B33-M9-03 | plots `capability.rs`：迁移图表记录 + 已接受新增控件记录（属性/事件类型对称，原则 #95/#96）+ factory 注册 | capability JSON 往返、factory 构造与属性读写测试通过；shared factory 注册时序和失败路径有测试 |
| B33-M9-04 | capability schema 导出覆盖新控件（`export_capability_schema` 示例路径） | 导出示例显式安装 plots extension；schema 包含已接受控件并可载入 |
| B33-M9-05 | demo/gallery/cookbook 接入新图表（`charts` 默认组 + 各 feature 组各一例） | 每组一个可运行 demo；`main` 保持入口桩模式 |
| B33-M9-06 | 若本次范围承诺 C ABI：提供/接入显式 FFI extension 注册路径；否则保留本体 FFI 图表 defaults 并把 C ABI 迁移标为延期 | C ABI 客户端端到端创建、属性读写、事件/销毁测试通过；不以 Rust factory 或 schema 测试替代 |

### M10 — 收尾

| ID | 范围 | 验收 |
|----|------|------|
| B33-M10-01 | 全量验证矩阵：本体 + plots，按 §9 分别跑默认配置及已支持 profile/feature 组合的 `check`/`test`/`clippy`（原则 #48/#10） | 每条命令的实际结果写入 `docs/log/`；只对已实现并声明支持的组合要求通过 |
| B33-M10-02 | 文档：README、`docs/WIDGET_GALLERY.md`、模块分层注释（原则 #49 两层职责声明） | 文档与代码一致性抽查 |
| B33-M10-03 | §11 追踪表完成率回写（原则 #7）+ 未闭合条目逐条原因（原则 #105 口径） | 追踪表零空白 |

---

## §7 本体核心配合改动清单（汇总）

1. **kind.rs 新变体**（仅对已接受范围执行 B33-M9-01）；迁移图表的既有变体**原地保留**。
2. **JSON/a11y/routing**：已接受新 kind 的名字映射与角色映射（B33-M9-02）。
3. **引用面收缩**（M1 执行 §4.3）：本体对已迁类型的导出、coercion、构造逐项核对；FFI 默认项只能在端到端替代路径通过后移除。
4. **`nice_tick_step` 上移本体 core 数学**（决策 D5）：本体 timeline 与 plots 引擎共用单一定义（原则 #54）。
5. **新增 kind 的 a11y/schema/FFI 面**与本体既有控件同规格接入；FFI 未承诺/未验证时明确延期（B33-M9-02/03/04/06）。
6. **本体不新增对 plots 的依赖**（决策 D1 结构约束）；本体侧只为新 kind 保留元数据。宿主负责安装 plots extension，确保 JSON/designer 实际使用同一个 shared factory。

---

## §8 具名排除与延后（原则 #105：不计入闭合）

| 排除项 | 理由/边界 | 性质 |
|--------|--------------------------|------|
| SIMD argmin/argmax 专用实现 | Rust 迭代器 + 本体既有性能面覆盖；仅当基准测试证明热点时再立项 | 延后（证据门控） |
| Python 绘图生态桥接 | 纯 Rust 语境无对应宿主，零调用方 | 排除 |
| 框架专属样式表录制 | 本仓无对应样式录制机制 | 排除 |
| 特定 OpenGL 画布 widget | 不为特定底层画布机制新增公共 API；本体 GPU 设施并不自动等价于 2D GPU 画布。若有明确性能需求，另以基准和目标平台验证后立项 | 排除（当前范围）；不宣称由 `Chart3D`/`spatial3d` 等价替代 |
| 基于 OpenGL 的矢量导出桥接 | 当前以 SVG/PDF 导出为目标，不将该专用桥接列入范围 | 排除 |
| 模拟时钟（表盘族） | 本体已有 `Clock`（`display_widgets/clock.rs`），不重复实现（原则 #51 判据：无实测重复） | 排除 |
| 本体 `Compass` 的迁移 | kind 登记为 special（地图承载场景），非图表家族；`CompassRose` 组件留在 plots 供图元使用 | 排除（本体保留） |
| `DirectPainter`（若 M4-08 审计不支持脏区重绘） | 审计证据为准；不支持时实现即「reported success for something that did not happen」 | 延后（审计门控） |
| `RangeGauge`（若无实测调用方） | 原则 #51：无调用方的抽象不建 | 延后（调用方门控） |
| 外部设计器/合成文件/示例工程/基准工程 | 非本计划交付的图表能力 | 排除 |
| 第二轮 qwt 全量对标新增排除（计时/富文本/绘制门面/画布机制/裸指针适配/角落装饰/平台内部件） | 逐项理由见 §13.4（2026-12-16 复核裁决） | 排除/延后（逐项标注） |

---

## §9 验证纪律（对齐原则 #55–#59、#102–#104）

1. **中间轮次不跑全量门控**；每条目只做定点验证。根 Cargo metadata 当前只包含 `rust_widgets`，嵌套 companion crate 不是 workspace member，因此 plots 命令一律使用 `--manifest-path crates/rust-widgets-plots/Cargo.toml`，不能从根目录用 `-p rust-widgets-plots`。
2. **最后一次性全量**：本体与 plots 分别执行 `check`/`test`/`clippy`，并验证 plots 所有已实现且受支持的 desktop/tablet/mobile feature 组合（M10-01）；根 crate 命令不能替代 companion crate 验证，且全量验证只在最后一次代码改动之后运行（原则 #102）。
3. **一切长命令显式超时**（原则 #58）：全量 ≥30 分钟、定点 ≥10 分钟；门禁脚本内部走 `tools/lib_timeout.sh`。
4. **退化输入三件套**为每个新类型的默认测试门槛：空数据、单点、全越界（原则 #5）。
5. **SVG 快照**为图元默认验收介质（分辨率无关、可 diff），路径 `crates/rust-widgets-plots/tests/snapshots/plots/`。
6. 文档/门控脚本改动不触发全量重跑（原则 #102 口径）。

---

## §10 风险与决策记录

| ID | 决策/风险 | 内容 |
|----|-----------|------|
| D1 | 迁移是破坏性变更 | 先核实本体版本是否已发布及下游是否未知。若已有公开/下游使用，必须按 semver 提升 major，或在 major 版本前继续由本体保留旧实现/API；不得用本体反向依赖 plots 的“兼容重导出”制造 crate 循环。只有确认尚未发布且无外部承诺时，才可按原则 #21 的例外直接移除。无论哪种，均需收益证据、调用方逐处核对（B33-M1-06）、迁移说明（B33-M1-07）和门控/测试同步更新（M1-05）。**结构约束：本体不反向依赖 plots**。 |
| D2 | kind 零孤儿口径 | 迁移后本体单独构建时图表 kind 无构造入口——与 suites 扩展模式相同；宿主安装 extension 后才具备构造能力。零孤儿审计对象是 **已接受 kind 在 plots 中的实现、注册和调用链完整性**（B33-M9-01/03）。 |
| D3 | 3D 的 GPU 依赖 | `spatial3d` 可复用本体 GPU 能力，但 `force_fallback_adapter` 不等同于已实现 CPU 3D 光栅器。明确目标后端、软件适配行为和错误语义；无可用渲染路径时诚实报错/延期，不把几何单测或 feature 编译通过称为 3D 可用。 |
| D4 | 3D 的 unsafe | 若 mesh 上传/GPU 接线需要 unsafe，前置安全前提必须注释声明（用户编码约束 4）；优先用本体既有安全封装（`Mesh3D::new` 已带校验）。 |
| D5 | `nice_tick_step` 归属 | 上移本体 core 数学（通用「nice 数」算法），本体 timeline 与 plots 引擎共用单一定义；**不**复制两份（原则 #54）。 |
| D6 | 单文件行数阈值 | 任何新文件 >5000 行即拆（原则 #9）；`items/` 按图元一族一文件天然规避。 |
| D7 | 引擎与图元两套并存 | 迁移引擎（`engine/charts.rs` 的 headless 渲染器，服务于控件）与新增图元框架（`items/`，服务于 `Plot2D` 组合）是**两个显式分层**，按原则 #49 在两处模块文档写明职责边界与互不替代的理由；若实施中实测出真实重复，按 #101 合并。 |
| D8 | 表盘族与本体既有控件 | 本体 `Slider`/`Clock`/`Compass` 不动；plots 新表盘控件命名避开（§1.4），capability 属性面各自独立。 |
| D9 | 迁移图表的范围控制 | 每轮先锁定 P0/P1/P2，再按 §4.2 审计已接受范围；已有功能或实现文件的存在不等于本期承诺，所有新实现均须有独立的验收证据。 |

---

## §11 追踪表（完成率随执行轮回写）

> 状态图例：`☐ 未开始` / `◐ 进行中` / `☑ 已闭合`。闭合口径 = 该条目【验收】全部实测通过并留证据（原则 #1/#105）。

| 期 | 条目范围 | 计数 | 状态 | 完成率 |
|----|----------|------|------|--------|
| M0 | B33-M0-01 … 11 | 11 | ☑ | 11/11 |
| M1 | B33-M1-01 … 08 | 8 | ☑ | 8/8 |
| GAP | B33-GAP-xx（M1-08 审计产出，动态计数） | 0 | ☑ | 0/0（核对无缺口） |
| M2 | B33-M2-01 … 07 | 7 | ☑ | 7/7 |
| M3 | B33-M3-01 … 14 | 14 | ☑ | 14/14 |
| M4 | B33-M4-01 … 08 | 8 | ☑ | 8/8 |
| M5 | B33-M5-01 … 06 | 6 | ☑ | 6/6 |
| M6 | B33-M6-01 … 08 | 8 | ☑ | 8/8 |
| M7 | B33-M7-01 … 04 | 4 | ☑ | 4/4 |
| M8 | B33-M8-01 … 10 | 10 | ☑ | 10/10 |
| M9 | B33-M9-01 … 06 | 6 | ☑ | 6/6 |
| M10 | B33-M10-01 … 03 | 3 | ☑ | 3/3 |
| **合计（M0–M10）** | | **85 + GAP 动态** | ☑ | **85/85** |
| M11 | B33-M11-01 … 06 | 6 | ☐ | 0/6 |
| M12 | B33-M12-01 … 05 | 5 | ☐ | 0/5 |
| M13 | B33-M13-01 … 03 | 3 | ☐ | 0/3 |
| M14 | B33-M14-01 | 1 | ☐ | 0/1 |
| M15 | B33-M15-01 … 03 | 3 | ☐ | 0/3 |
| M16 | B33-M16-01 … 02 | 2 | ☐ | 0/2 |
| **补充合计（M11–M16）** | | **20** | ☐ | **0/20** |

> 闭合证据：`docs/log/log-20261215-1.md`（M0–M10 逐项落点、命令输出、定点与全量验证矩阵）；M11–M16 闭合证据需新建独立日志（不得复用旧日志口径）。
> 具名延后/排除（不计入闭合，口径按 §8）：`RangeGauge`（无调用方）、C ABI extension（B33-M9-06
> 保留本体 defaults 并延期）、无 GPU 光栅器时的 3D CPU 渲染（`Chart3D` 如实返回
> `RasterizerUnavailable`，D3）、SIMD argmin/argmax 与 OpenGL 专属桥接（排除）、§13.4 全表。
> ⚠️ 待确认项（§13.3，共 6 项）不计入任何完成率，确认前不得动工；确认后纳入对应 M 波次或 §8。

### 11.1 发布门槛

| ID | 事项 | 状态 |
|----|------|------|
| R1 | M1 删除公开 API 前核实发布状态/下游兼容承诺；必要时 major bump，或在 major 前由本体继续保留旧实现/API | ☑（按用户指令升至 4.6.0；破坏性变更已写入 CHANGELOG 与 MIGRATION_GUIDE，本体不反向依赖 plots） |
| R2 | 删除本体 FFI defaults 前完成 FFI extension 的端到端替代验证；否则保留并延期 | ☑（保留 FFI defaults，C ABI 迁移记为延期，见 M9-06 与迁移指南） |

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

---

## §13 第二轮 qwt 全量对标复核（2026-12-16）

> 背景：M0–M10 闭合范围以“本体已有图表迁移 + §5 候选池”为基线，未对 qwt 全量公共类逐一对标。本轮以 qwt 参照库 `src/core/`（头文件 28）、`src/plot/`（头文件 159）、`src/plot3d/`（头文件 38）、`tests/`（23 用例）、`examples/`（2D 38 例 / 3D 5 例）为证据源逐类登记处置，裁决出补充缺口并新增 M11–M16。**本节只登记与裁决，不推翻 M0–M10 闭合结论**（其证据仍在 `docs/log/log-20261215-1.md`）。

### 13.1 处置总表（逐类可追溯）

> 状态含义：✅ 已覆盖（引用既有 B33 条目，无需新增）；➕ 新缺口（本轮纳入，新增条目 ID）；🚫 排除/延后（§8 或本节具名理由）；⚠️ 待确认（§13.3，不得默认动工）。

| qwt 来源（证据路径） | 抽象功能语义 | 状态 | 去向 |
|----------|----------------|------|------|
| `core/qwt_interval.h` | 区间类型 | ✅ | B33-M0-02 |
| `core/qwt_bezier.*` | 贝塞尔求值 | ✅ | B33-M0-06 |
| `core/qwt_box_statistics.*` | 箱线统计 | ✅ | B33-M0-03 |
| `core/qwt_clipper.*` | 裁剪 | ✅ | B33-M0-05 |
| `core/qwt_color_cycle.*` | 系列色循环 | ✅ | B33-M0-07 |
| `core/qwt_colormap*.h` | 色映射族 | ✅ | B33-M0-07 |
| `core/qwt_date.*` | 日期刻度间隔决策 | ✅ | B33-M0-09 |
| `core/qwt_grid_data.hpp` / `qwt_grid_raster_data.*` / `qwt_matrix_raster_data.*` / `qwt_raster_data.*` | 栅格数据抽象 | ✅ | B33-M0-10 |
| `core/qwt_math.*` | 数值工具 | ✅ | B33-M0-04 |
| `core/qwt_point_3d.*` / `qwt_point_polar.*` | 三维点/极坐标点 | ✅ | B33-M0-04 |
| `core/qwt_samples.h` | 样本数据结构族 | ✅ | B33-M0-03 |
| `core/qwt_scale_div.*` | 三层刻度 | ✅ | B33-M0-08 |
| `core/qwt_scale_engine.*` | 刻度引擎（线性/对数） | ✅ | B33-M0-09 |
| `core/qwt_scale_map.*` / `qwt_transform.*` | 数据↔像素映射链 | ✅ | B33-M0-08 |
| `core/qwt_series_data.*` / `qwt_series_store.h` | 数据系列抽象 | ✅ | B33-M0-10 |
| `core/qwt_point_data.h` 中数组/单值适配 | 点序列适配器 | ✅ | B33-M0-10 |
| `core/qwt_point_data.h` 中循环缓冲适配 | 定容循环缓冲序列（实时滚动） | ➕ | B33-M14-01 |
| `core/qwt_point_data.h` 中裸指针内存块适配 | 直接借用内存块的适配器 | 🚫 | §13.4（所有权模型下无语义） |
| `core/qwt_simd_argminmax*` | SIMD 极值加速 | ✅（已具名） | §8 排除 |
| `core/qwt_system_clock.*` | 高精度计时 | 🚫 | §13.4（通用计时设施，非图表能力） |
| `core/qwt_null_paintdevice.*`（与 `plot/qwt_painter_command.*`） | 空绘制设备/绘制命令枚举（记录基础设施） | ➕ | B33-M11-01（并入记录回放） |
| `plot/qwt_plot.*` | 2D 绘图容器 | ✅ | B33-M2-06 |
| `plot/qwt_plot_dict.*` / `qwt_plot_item.*` / `qwt_plot_seriesitem.*` | 图元字典/协议 | ✅ | B33-M2-01 |
| `plot/qwt_point_mapper.*` | 点映射/分段 | ✅ | B33-M2-02 |
| `plot/qwt_plot_layout.*` / `qwt_plot_layout_engine.*` | 五区布局 | ✅ | B33-M2-03 |
| `plot/qwt_abstract_scale_draw.*` / `qwt_scale_draw.*` / `qwt_round_scale_draw.*` | 刻度绘制 | ✅ | B33-M2-04 |
| `plot/qwt_date_scale_draw.*` | 日期标签格式化 | ✅（formatter 钩子 + `DateAxis` 组合） | B33-M11-06（补集成测试证据） |
| `plot/qwt_dyngrid_layout.*` / `qwt_abstract_legend.*` / `qwt_legend.*` / `qwt_legend_data.*` / `qwt_legend_label.*` | 图例模型/标签/布局 | ✅ | B33-M2-05 |
| `plot/qwt_plot_renderer.*` | 整图导出 | ✅ | B33-M2-07 |
| `plot/qwt_widget_overlay.*` / `qwt_figure_widget_overlay.*` | overlay 渲染 | ✅ | B33-M2-01/§5.2 |
| `plot/qwt_axis_id.h` / `qwt_axis.h` / `qwt_plot_axis.*` | 轴标识/轴配置 | ✅ | B33-M2-01/03 |
| `plot/qwt_plot_curve.*` | 曲线图元 | ✅ | B33-M3-01 |
| `plot/qwt_plot_barchart.*` / `qwt_plot_abstract_barchart.*` / `qwt_plot_multi_barchart.*` / `qwt_column_symbol.*` | 柱状族 | ✅ | B33-M3-02 |
| `plot/qwt_plot_histogram.*` / `qwt_interval_symbol.*` | 直方/区间条 | ✅ | B33-M3-03 |
| `plot/qwt_plot_intervalcurve.*` | 区间曲线 | ✅ | B33-M3-04 |
| `plot/qwt_plot_spectrocurve.*` | 值着色点曲线 | ✅ | B33-M3-05 |
| `plot/qwt_plot_spectrogram.*` / `qwt_plot_rasteritem.*` | 光谱图/栅格基座 | ✅ | B33-M3-06 |
| `plot/qwt_plot_boxchart.*` | 箱线图 | ✅ | B33-M3-07 |
| `plot/qwt_plot_tradingcurve.*` | 交易曲线 | ✅ | B33-M3-08 |
| `plot/qwt_plot_vectorfield.*` / `qwt_vectorfield_symbol.*` | 矢量场 | ✅ | B33-M3-09 |
| `plot/qwt_plot_shapeitem.*` | 形状图元 | ✅ | B33-M3-10 |
| `plot/qwt_plot_zoneitem.*` | 区间带 | ✅ | B33-M3-11 |
| `plot/qwt_plot_marker.*` / `qwt_plot_arrowmarker.*` / `qwt_symbol.*` | 标记/符号族 | ✅ | B33-M3-12/14 |
| `plot/qwt_plot_grid.*` / `qwt_plot_scaleitem.*` | 网格/镜像刻度轴 | ✅ | B33-M3-13 |
| `plot/qwt_plot_textlabel.*` | 画布内文本标签图元 | ➕ | B33-M11-04 |
| `plot/qwt_plot_svgitem.*` | 显示 SVG 文档的图元 | ➕ | B33-M11-03 |
| `plot/qwt_graphic.*` / `qwt_painter_command.*` / `qwt_null_paintdevice.*` | 绘制命令记录/回放 | ➕ | B33-M11-01/02 |
| `plot/qwt_curve_smoothing.*` | 渲染期曲线平滑（容差驱动，形状平滑型） | ➕ | B33-M12-01 |
| `plot/qwt_curve_fitter.*` / `qwt_weeding_curve_fitter.*` | 曲线拟合/抽稀 | ✅ | B33-M0-11 |
| `plot/qwt_spline*.h`（basis/cubic/local/parametrization/polynomial） | 样条族 | ✅ | B33-M0-11 |
| `plot/qwt_spline_pleasing.*` | 启发式美观样条 | ➕ | B33-M12-02 |
| `plot/qwt_plot_data_access.*` / `qwt_plot_item_info.*` | 图元内省与统一数据提取 | ➕ | B33-M12-03 |
| `plot/qwt_plot_styling.*` | 图元样式统一读写/调色板 | ➕ | B33-M12-04 |
| `plot/qwt_plot_factory.*` | 图元预设快捷构造 | ➕ | B33-M12-05 |
| `plot/qwt_pyplot.*`（含格式字符串解析） | pyplot 风格高层状态 API | ⚠️ | §13.3-1 |
| `plot/qwt_event_pattern.*` / `qwt_picker.*` / `qwt_picker_machine.*` / `qwt_plot_picker.*` | 选择器族 | ✅ | B33-M4-01…03 |
| `plot/qwt_magnifier.*` / `qwt_plot_magnifier.*` | 滚轮缩放基座 | ✅ | B33-M4-04（WheelZoomer 设计归并） |
| `plot/qwt_plot_axis_zoomer.*` / `qwt_plot_canvas_zoomer.*` | 缩放器 | ✅ | B33-M4-04 |
| `plot/qwt_plot_panner.*` / `qwt_cache_panner.*` / `qwt_plot_cache_panner.*` | 平移器 | ✅ | B33-M4-05 |
| `plot/qwt_plot_rescaler.*` | 重定标 | ✅ | B33-M4-06 |
| `plot/qwt_plot_series_data_picker.*` / `qwt_plot_series_data_picker_group.*` | 数据点拾取 | ✅ | B33-M4-07 |
| `plot/qwt_plot_directpainter.*` | 局部快速重绘 | ✅（审计门控） | B33-M4-08 |
| `plot/qwt_canvas_picker.*` | 画布事件原语（外部图元编辑） | ➕ | B33-M13-03（含审计合并门控） |
| `plot/qwt_plot_axis_wheel_interaction.*` | 单轴区域滚轮交互 | ➕ | B33-M13-01 |
| `plot/qwt_plot_scale_event_dispatcher.*` | 多轴/寄生图轴事件路由 | ➕ | B33-M13-02 |
| `plot/qwt_abstract_slider.*` / `qwt_slider.*` / `qwt_wheel.*` / `qwt_knob.*` | 滑杆/滚轮/旋钮 | ✅ | B33-M6-01…04 |
| `plot/qwt_dial.*` / `qwt_dial_needle.*` | 表盘/指针 | ✅ | B33-M1-03/M6-05 |
| `plot/qwt_compass_rose.*` | 玫瑰组件 | ✅ | B33-M6-06 |
| `plot/qwt_counter.*` / `qwt_thermo.*` | 计数器/温度计 | ✅ | B33-M6-07/08 |
| `plot/qwt_compass.*` | 罗盘控件 | ✅（已具名） | §8（本体 `Compass` 保留） |
| `plot/qwt_analog_clock.*` | 模拟时钟 | ✅（已具名） | §8（本体 `Clock` 保留） |
| `plot/qwt_abstract_scale.*` | 只读刻度部件基类 | ✅（meter 族各控件自带刻度绘制，设计归并） | §5.6；独立部件需求归 ⚠️ §13.3-4 |
| `plot/qwt_arrow_button.*` / `qwt_pixel_matrix.*` / `qwt_abstract_scale` 内部件 | 平台内部件 | 🚫 | §13.4（Rust 侧由对应控件内部承担） |
| `plot/qwt_figure.*` / `qwt_figure_grid.*` / `qwt_figure_grid_splitter.*` / `qwt_parasite_plot_layout.*` | 多图容器族 | ✅ | B33-M7-01…04 |
| `plot/qwt_figure_layout.*` | 归一化坐标 + 网格双模式布局 | ➕ | B33-M15-01 |
| `plot/qwt_scale_widget.*` | 独立坐标轴部件 | ⚠️➕ | B33-M15-02（启动前按 §13.3-4 确认） |
| `plot/qwt_scale_corner.*` | 轴骨干角落装饰 | 🚫 | §13.4（布局装饰，无调用方，延后） |
| `plot/qwt_painter.*` | 底层绘制门面 | 🚫 | §13.4（本体渲染管线承担） |
| `plot/qwt_text*.h` / `qwt_text_engine.*` / `qwt_text_label.*` | 富文本引擎 | 🚫 | §13.4（本体文本系统承担） |
| `plot/qwt_stylesheet_recorder.*` | 样式表录制 | ✅（已具名） | §8 排除 |
| `plot/qwt_plot_abstract_canvas.*` / `qwt_plot_canvas.*` / `qwt_plot_transparent_canvas.*` | 画布 widget 机制 | ✅（本体 widget 层承担） | §4.3/§8 |
| `plot/qwt_plot_glcanvas.*` / `qwt_plot_opengl_canvas.*` | GPU 画布 | ✅（已具名） | §8 排除 |
| `plot/qwt_sampling_thread.*` | 实时采样线程基类 | ⚠️ | §13.3-2 |
| `plot3d/`（surface/function/parametricsurface/bar/waterfall/line3d/label/coordsys/axis/scale/color/colorlegend/colormap_color/theme/enrichment_std/gridmapping/autoscaler/io(_reader)/types/render_context/plot(_item)/drawable/helper） | 3D 族 | ✅ | B33-M8-01…10 |
| `plot3d/qwt3d_mousekeyboard.*` / `qwt3d_movements.*`（`tests/plot3d_rotation_test`） | 3D 鼠标/键盘导航交互 | ➕ | B33-M16-01 |
| `plot3d/qwt3d_serialize.*` | 3D 值类型/主题序列化（版本+魔数校验） | ➕ | B33-M16-02（优先级按 §13.3-5） |
| `plot3d/qwt3d_io_gl2ps.*` | OpenGL 矢量导出 | ✅（已具名） | §8 排除 |

### 13.2 示例图表类型覆盖对照（用户可见图表维度）

| qwt 示例（图表类型） | 对应能力 | 状态/条目 |
|----------|-------------|-----------|
| simpleplot / sinusplot / curvedemo / scatterplot | 曲线/散点 | ✅ M3-01 |
| barchart / distrowatch | 柱状/分组柱 | ✅ M3-02 |
| spectrogram / colormap / rasterview | 光谱图/色映射 | ✅ M3-06 |
| boxchart | 箱线 | ✅ M3-07 |
| stockchart | 烛台/OHLC | ✅ M3-08 |
| polardemo / polarspectrogram | 极坐标 | ✅ M5 |
| figure / figureGrid / parasitePlot | 多图/寄生图 | ✅ M7（归一化坐标 ➕ M15-01） |
| dials / controls / radio | 表盘族 | ✅ M6 |
| friedberg / curvesmoothing | 曲线平滑 | ➕ M12-01/02（原计划缺） |
| oscilloscope / realtime / refreshtest / downsample_demo | 实时滚动/抽稀 | 抽稀 ✅ M0-11；循环缓冲 ➕ M14-01（原计划缺） |
| pyplot | pyplot 风格 API | ⚠️ §13.3-1（原计划缺） |
| itemeditor / splineeditor | 画布图元编辑 | ➕ M13-03（原计划缺） |
| nanperf（含 qwt `tests/nan_curve_test`） | NaN 断线渲染 | ✅ 行为已有（`split_polyline` + 非有限过滤），B33-M11-05 补对照单测证据 |
| 3D：bar3D / line3D / waterfall3D / figureSurface3D / qwtplot3d | 3D 图元 | ✅ M8；导航交互 ➕ M16-01（原计划缺） |
| cpuplot / animation / sysinfo / outsideTitle / ticks_inside / tvplot | 示例级组合 | 容器/布局能力 ✅ M2-03；示例工程本身按 §8 排除 |

### 13.3 【⚠️Plan信息不足，需要人工确认】

> 以下项证据充分但存在范围/优先级歧义，**不得默认动工**，逐项等待人工裁决后再补入 M 波次或 §8：

1. **pyplot 风格高层 API**（qwt `src/plot/qwt_pyplot.h`：状态化 current-axes、`plot/bar/scatter/setTitle/grid/legend/savefig`、格式字符串解析）。与 §8“Python 绘图生态桥接排除”语义不同——后者指语言绑定，前者是库自身的便捷 API 族。需确认：是否纳入（若纳入建议新增 M17，含自有命名与 JSON 无关的纯 Rust API 面）？优先级 P1 还是 P2？
2. **实时采样线程基建**（qwt `src/plot/qwt_sampling_thread.h`，QThread 子类，服务 oscilloscope/realtime 场景）。线程基建是否属于本 crate 交付（原则 #51：本体无对应基建）；排除则补 §8，纳入则随 M14。
3. **循环缓冲序列的消费者**（B33-M14-01）：qwt 侧有 oscilloscope/realtime/refreshtest 三个消费者；本仓 plots 当前无实时示例。是否随 M14 同时交付一个实时滚动示例作为调用方证据？
4. **独立坐标轴部件**（qwt `src/plot/qwt_scale_widget.h`：带标题/标签、可独立组合的轴 widget；寄生图/figure 轴复用场景）：B33-M15-02 是否按 P1 承诺（当前本仓无直接调用方，原则 #51 需消费者证据）。`qwt_abstract_scale` 的“只读刻度显示部件”语义是否同样需要。
5. **3D 序列化优先级**（B33-M16-02）：P1 还是 P2；若 P2 需登记 §8 并给出触发条件（如 3D 场景保存需求出现）。
6. **画布事件原语**（B33-M13-03）：独立实现还是并入 `EventPattern`/`Plot2D` 事件管线（审计门控已有，需确认裁决权在实施时是否充分）。

### 13.4 本轮新增具名排除（补登记，原则 #105）

| 排除项 | 理由/边界 | 性质 |
|--------|--------------------------|------|
| 通用高精度计时设施 | 非图表能力；本体/宿主已有对应设施 | 排除 |
| 富文本引擎族（多格式文本解析/绘制引擎） | 本体文本系统承担；plots 只接收已格式化文本 | 排除（平台语义归并） |
| 底层绘制门面（第三方绘制器封装） | 本体渲染管线承担 | 排除（平台语义归并） |
| 画布 widget 机制类（透明画布/抽象画布） | 本体 widget 层承担 | 排除（平台语义归并） |
| 裸指针内存块数据适配 | Rust 所有权模型下无对应语义；切片/迭代器即等价物 | 排除（语义不适用） |
| 轴骨干角落装饰 | 纯布局装饰，当前无调用方 | 延后（调用方门控） |
| 平台内部件（箭头按钮/字形像素矩阵/平台内部抽象） | 由对应控件内部实现吸收，不单独公开 | 排除（设计归并） |

---

## §14 补充能力定义（M11–M16 承接）

> 体例对齐 §5；全部为自有命名（§0.2 红线），功能语义以通用术语表达；feature 归属见 §15 每期说明。

### 14.1 记录与富媒体图元族（`engine/`、`items/`）

| 目标类型 | 功能 |
|----------|------|
| `PaintRecord` | 绘制命令记录与回放：线段/矩形/圆/多边形/文本命令列表、包围盒、按目标画布缩放回放 |
| `PaintRecordItem` | 显示 `PaintRecord` 的图元：锚定矩形、保持比例开关、图例集成 |
| `SvgImageItem` | 在绘图区内显示 SVG 文档的图元：解析为 `PaintRecord` 后走统一回放路径；空/损坏文档诚实报错（不 panic） |
| `TextLabelItem` | 画布内文本标签图元：区域对齐、背景/边距；不参与数据坐标映射（区别于 `MarkerItem` 锚点标记） |

### 14.2 图元配套 API 族（`items/`、`base/`）

| 目标类型 | 功能 |
|----------|------|
| `CurveSmoothingFitter` | 平滑型拟合器（实现既有 `CurveFitter` trait）：容差驱动的形状平滑，区别于 `WeedingFitter` 的形状保留抽稀 |
| `SplineHeuristic` | 启发式美观样条（`Spline` 族补充变体：无需单调/局部参数即产生视觉平滑过点曲线） |
| `ItemDataAccess` | 图元内省与统一数据提取：类型判定、数据规模、统一样本枚举（点/区间/OHLC/集合） |
| `StylePalette` | 调色板驱动的批量样式读写：按角色取色、对一组图元统一 restyle |
| `ItemPresetFactory` | 图元预设快捷构造：曲线/柱状/散点常用配置一次成型 |

### 14.3 交互补充族（`interact/`）

| 目标类型 | 功能 |
|----------|------|
| `AxisWheelScroller` | 单轴区域滚轮交互：滚轮事件映射为该轴缩放/滚动，含钳制与禁用轴处理 |
| `AxisEventRouter` | 多轴/寄生图轴区域事件路由：命中归属判定、重叠区域裁决（顶层优先） |
| `CanvasEventTap` | 画布原始事件转发原语：供外部图元编辑消费（审计门控：若 `EventPattern`/`Plot2D` 事件管线已覆盖则合并不新增） |

### 14.4 实时数据族（`base/`）

| 目标类型 | 功能 |
|----------|------|
| `CyclicPointSeries` | 定容循环缓冲点序列：写满回绕、按写入序枚举、容量变更语义（丢弃最旧） |

### 14.5 figure/轴布局补充族（`figure/`）

| 目标类型 | 功能 |
|----------|------|
| `FractionalLayout` | 归一化坐标布局：fraction 矩形 + 网格双模式共存于 `PlotFigure` |
| `ScaleWidget` | 独立坐标轴部件：标题/方位/可脱离容器单独组合（启动前按 §13.3-4 确认） |
| 轴对齐约束 | 多子图轴范围/刻度对齐（figure 级约束） |

### 14.6 3D 交互与序列化族（`spatial3d/`）

| 目标类型 | 功能 |
|----------|------|
| `Navigation3D` | 3D 鼠标/键盘导航状态机：旋转/缩放/位移三组变换、键位映射、速度、角度环绕规范化 |
| `Data3DCodec` | 3D 值类型与主题序列化：版本号+魔数校验、二进制往返（优先级按 §13.3-5） |

---

## §15 补充开发步骤 M11–M16（详细条目）

> 条目 ID：`B33-M<期>-<序>`，体例对齐 §6。统一纪律：每条目先按 §4.2 锁定 P0/P1/P2 再动工（原则 #51 消费者判据对 M15-02/M14-01 同样适用）；验证遵循 §9（定点验证、退化三件套、SVG 快照介质）。⚠️ 项（§13.3）未确认前不得开工。M11–M16 与 M0–M10 相互独立，均为 `charts`/`interact`/`figure`/`spatial3d` feature 的增量。

### M11 — 记录与富媒体图元（feature `charts`）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M11-01 | `PaintRecord`（命令记录/回放/缩放） | 回放几何一致性单测（记录→回放坐标断言）；空记录/未知命令退化用例 |
| B33-M11-02 | `PaintRecordItem` | SVG 快照 + 退化三件套（空记录/单命令/全越界） |
| B33-M11-03 | `SvgImageItem` | 解析→回放往返测试；空/损坏文档错误路径单测（诚实报错） |
| B33-M11-04 | `TextLabelItem` | 对齐/边距布局单测 + 快照；空文本不绘制断言 |
| B33-M11-05 | NaN 断线渲染行为证据 | 含 NaN 序列分段渲染单测（对照 qwt `tests/nan_curve_test` 行为语义：NaN 处断线不连线）；落在 `items/curve.rs` 既有 `split_polyline` 路径 |
| B33-M11-06 | 日期刻度格式化集成证据 | `DateAxis` + `AxisScaleDraw` formatter 组合测试（跨月/跨年标签正确） |

### M12 — 图元配套 API（feature `charts`）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M12-01 | `CurveSmoothingFitter`（实现 `CurveFitter`）+ `CurveItem` 显式开关接入 | 端点保持单测；容差单调性单测（容差↑点数不增）；退化三件套 |
| B33-M12-02 | `SplineHeuristic` | 过点性质/一阶连续性单测；退化三件套 |
| B33-M12-03 | `ItemDataAccess`（内省 + 数据提取） | 每类已实现图元的类型判定/规模/样本枚举单测（含空数据） |
| B33-M12-04 | `StylePalette`（调色板批量 restyle） | 调色板→图元样式应用单测；未注册角色诚实处理 |
| B33-M12-05 | `ItemPresetFactory`（预设构造） | 每预设构造冒烟 + 产出图元可加入 `Plot2D` 渲染的断言 |

### M13 — 交互补充（feature `interact`）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M13-01 | `AxisWheelScroller` | 钳制/禁用轴/灵敏度单测；滚轮方向语义单测 |
| B33-M13-02 | `AxisEventRouter` | 重叠区域归属单测（寄生图顶层优先）；无命中回落单测 |
| B33-M13-03 | `CanvasEventTap`（审计门控） | 先审计 `EventPattern`/`Plot2D` 事件管线：已覆盖则记录合并证据并关闭条目；未覆盖则实现 + 事件转发表单测 |

### M14 — 实时数据（feature `charts`）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M14-01 | `CyclicPointSeries` | 回绕/容量变更/空缓冲单测；接入 `CurveItem` 的滚动渲染测试（启动前按 §13.3-3 确认示例消费者）；采样线程基建按 §13.3-2 裁决后处置 |

### M15 — figure/轴布局补充（feature `figure`）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M15-01 | `FractionalLayout`（归一化坐标 + 网格双模式） | 归一化矩形换算单测；零尺寸/越界 fraction 拒绝单测；与 `FigureGrid` 共存冒烟 |
| B33-M15-02 | `ScaleWidget`（独立轴部件；启动前按 §13.3-4 确认） | 标题/方位布局单测 + 快照 |
| B33-M15-03 | figure 级轴对齐约束 | 双子图轴对齐单测（对齐前/后范围断言） |

### M16 — 3D 交互与序列化（feature `spatial3d`；渲染路径受 D3 门槛约束，交互/序列化条目为纯状态/数据语义，不依赖 GPU 可用）

| ID | 范围 | 验收 |
|----|------|------|
| B33-M16-01 | `Navigation3D`（旋转/缩放/位移状态机） | 键位映射表单测；角度环绕规范化单测；速度累积单测 |
| B33-M16-02 | `Data3DCodec`（值类型/主题序列化；优先级按 §13.3-5） | 二进制往返单测；版本/魔数校验失败路径单测 |
