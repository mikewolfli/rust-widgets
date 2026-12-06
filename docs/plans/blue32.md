# BLUE32 — 全仓螺旋式测试 · 集成 · 验收总计划

> **来源**：用户 2026-12-03 指令——以 `docs/plans/principle.md` 为原则，多轮并行深度+广度扫描，
> 制定覆盖单控件 / 多控件组合 / 界面设计模拟 / 操作点击模拟（事件模拟）/ 用户体验·设计体验·
> AI agents 体验的**螺旋式层层递进、环环相扣**的测试·集成·验收计划。
>
> **本次范围声明**：本轮扫描与编写**只新增本文件**，未修改任何生产代码、门禁、脚本或其它文档。
> 后续每轮按本计划执行时才实施修复（见 §7 修复纪律）。
>
> **判定口径（原则 #105）**：每条目完成必须同时给出 ①可执行测试/门禁名 + 预期输出，
> ②具名排除项及原因。「打算做」不计入闭合；「具名排除/宿主受限」不混入完成数。
>
> **测试对象限定（用户指令）**：只测试 `src/` 与 `crates/` 的生产代码（实测 866,211 + 781,228 行 Rust）。
> `tests/`、`benches/`、`snapshots/` 是测试载体；`tools/`、`docs/`、`demo/` 不是被测对象，
> 但可作为验证工具与旅程脚本素材。

---

## 目录

- §1 扫描方法与收敛记录（多轮并行扫描，直到没有新发现）
- §2 测试基础设施底账（能用什么、闲置什么、缺什么）
- §3 Plan 文档核对清单（当前剩余未完成条目，直到整个 Plan 全部做完）
- §4 测试总则（执行纪律，固化用户四条测试规则）
- §5 螺旋测试计划 S0–S8（本计划主体）
- §6 外部验证工具清单（测试执行时安装）
- §7 发现问题的修复流程（用户测试规则的实施细则）
- §8 追踪表（B32 主追踪 + 既有计划条目落点映射）
- §9 收敛声明与后续轮次规则

---

## §1 扫描方法与收敛记录

### 1.1 扫描轮次

| 轮次 | 方式 | 覆盖面 | 结果 |
|---|---|---|---|
| 第 1 轮 | 5 路并行只读扫描代理 | ① `src/widget/` 全部 19 家族；② `src/platform/` + 核心 20 个基础设施模块；③ `crates/` 全部 5 子仓；④ `tests/` 78 文件 + `src/test/` + `tools/` 147 sh + 47 py 门禁 + CI 4 workflow；⑤ 全部活跃 Plan 文档逐条核对 | 50 条带证据发现（§2.3、§3）；无未证实声称 |
| 第 2 轮 | 定点核扫（主代理亲自 grep 取证） | 本计划将依赖的 8 个关键接缝：runtime `dispatch_*` 六 API、`with_platform` / `with_recorded_invalidations`、`paint_tree_into` / `render_frame_tree` / `take_frame_rgba`、`pump_once` 的 cfg 门、`render_snapshot_at_scale`、`GestureEngine::process/set_tuning`、`check_error_messages.py` 口径、`export_capability_schema`、`smoke_demos.sh`、`check_plan_tables.py` 对新计划文件的影响 | 全部证实存在且签名与计划假设一致；无推翻性发现 |
| 收敛判定 | 「连续一轮全量扫描无新的可执行发现」 | 第 2 轮仅证实、未新增发现 | **扫描收敛**。后续轮次重启条件见 §9 |

### 1.2 第 2 轮证实的关键接缝（计划的地基，全部亲自取证）

| 接缝 | 证据 | 计划用途 |
|---|---|---|
| 窗口级全链事件注入 | `src/widget/runtime/pointer.rs:347`（`dispatch_pointer_event`）、`:67`（`dispatch_wheel_event`）、`:472`（`dispatch_context_menu_event`）；`src/widget/runtime/dispatch.rs:167`（`dispatch_event`）、`:288`（`dispatch_text_char`）、`:449`（`dispatch_resize`） | §5 S5 点击/键盘/滚轮模拟主通道 |
| 平台替换 seam | `src/platform/runtime.rs:488`（`with_platform`）、`:453`（`with_recorded_invalidations`）；内存后端 `src/platform/stub.rs` | §5 S6 headless 全链验收 |
| 离屏渲染读像素 | `src/widget/runtime/render.rs:796/958/1012`（`render_frame_tree` / `paint_widget_into` / `paint_tree_into`）；`src/render/backend/paint.rs:437`（`take_frame_rgba`） | §5 S2/S4/S7 像素级断言 |
| 手势合成 | `src/gesture/engine.rs:535`（`process(&Event, now_ms)`）、`:645`（`process_update`）、`:235`（`set_tuning`）——纯时间驱动，可合成 | §5 S5 手势序列模拟 |
| 控件级像素快照原语 | `src/widget/snapshot.rs:45`（`render_snapshot_at_scale`，任意 DPI RGBA）——**已实现、零调用方** | §5 S2 接入金样测试 |
| 同步事件泵 | `src/event/loop.rs`（`pump_once`，S5-08 已去 gate：Full 档无 loop 线程时由调用方 pump；线程在跑时让位） | §5 S5/S6 时序档位裁定 |
| 像素快照管理器（闲置） | `src/test/snapshot.rs`（`Snapshot`/`SnapshotManager`/`PerformanceSnapshot`，RWSNAP01 格式）——tests/ 目录零使用 | §5 S4/S7 接入裁定 |
| 迷你测试运行器（闲置） | `src/test/test_types.rs`（`TestRunner` 多步骤汇总） | §5 S7 旅程脚本候选 |
| AI 体验素材 | `tools/check_error_messages.py`（错误消息可操作性报告）、`examples/export_capability_schema.rs:76`（全量 manifest JSON 导出 + `--check`） | §5 S8 |
| UAT 冒烟素材 | `tools/smoke_demos.sh`（R6 冒烟：8 个演示 × 双 profile）、`demo/` 5 个应用、`cookbook/`（en/zh-CN/zh-TW） | §5 S7 |
| 新计划文件安全 | `tools/check_plan_tables.py` 扫全部 `docs/plans/**/*.md` 只验表格格式；无门禁硬编码计划文件数量 | 本文件合规新增 |

### 1.3 本轮实测基线数字（2026-12-03 口径）

| 指标 | 数值 | 口径 |
|---|---|---|
| 控件家族 | 17 个（另有 runtime/sample_fill/sample_photos 三个辅助目录） | `src/widget/` 目录普查 |
| 控件 struct | ≈426 个 | 家族目录 `pub struct` 计数 |
| `WidgetKind` 变体 | 231 个 | `src/widget/kind.rs` 枚举计数；13 个 kind 由 2–5 控件共享（`src/widget/census.rs`），按 kind 遍历会漏 19 个控件 |
| Platform trait 方法 | 219 个 | `src/platform/types/traits.rs` `fn` 计数 |
| capability 属性 schema | 2,456 条 | `properties_*.in.rs` 构造器计数 |
| capability 事件 schema | 832 行集中表 | `src/widget/capability/event_payloads.rs` |
| 内联 `#[test]` | src 11,196 + suites 1,367 + mobile-services 11 + cli 7；icons/font 为 0 | `#[test]` 计数 |
| 集成测试文件 | 78 个（62 断言 + 13 探针 + 5 分配预算 + 旧名若干） | `tests/` 目录普查 |
| 门禁 | 147 sh + 47 py | `ls tools/check_*` 计数 |
| CI workflow | 4 个（ci.yml 22 job + test-profiles + benchmark + android） | `.github/workflows/` 普查 |
| criterion 基准 | 9 个 | `benches/` 普查 |

---

## §2 测试基础设施底账

### 2.1 直接可用的测试资产（不需新建）

| 资产 | 位置 | 能支撑 |
|---|---|---|
| 窗口级全链事件注入 | `src/widget/runtime/`（§1.2 六 API） | S5 点击/滚轮/键盘/文本/context menu |
| 内存平台 + 替换 seam | `src/platform/stub.rs`、`with_platform`、`fresh_native_platform`（test-gate） | S6 headless 全链 |
| 记录式后端 | `with_recorded_invalidations`（区分可否窄化重绘） | S3 局部重绘断言 |
| 命令流/像素双通道 | `paint_tree_into`（命令）+ `SoftwarePaintBackend::take_frame_rgba`（像素）+ `SvgPaintBackend`（SVG 字符串） | S2/S4/S7 |
| SVG 快照基线 | `snapshots/svg/`（每控件双外观）+ `check_svg_snapshots.sh`（逐字节） | S4 视觉回归 |
| 像素快照原语 | `src/widget/snapshot.rs` + `src/test/snapshot.rs` | S2/S4 金样（待接线） |
| 控件级测试 DSL | `src/test/harness.rs`（`TestHarness`/`WidgetTester`/`LayoutTester`）、`matchers.rs`、`tree_assert.rs` | S2/S3（待接线，见 F-01） |
| 分配预算基线 | `tools/*_baseline.txt` + 5 个 `*_allocations.rs` | S7 流畅性 |
| 门禁体系 | 147+47 个 `check_*` + `run_all_gates.sh`（SKIP/PARTIAL-SKIP/NOT-RUN 分账） | 各层出口 |

### 2.2 本轮扫描发现的问题登记簿（F-xx，去重合并后 40 条）

> 状态列取值：`待修复`（螺旋计划内执行）/ `待接线`（资产存在、缺使用）/ `待裁定`（需 Plan 层决策）/ `宿主受限` / `按需`。

#### A. 控件层（来自 `src/widget/` 深度扫描）

| ID | 发现 | 证据 | 落点 |
|---|---|---|---|
| F-01 | `src/test/` 1,848 行测试 DSL 零外部使用方（XC-07 遗留决策未落） | grep `rust_widgets::test` 于 tests/ = 0 | 待裁定 → S5-01 |
| F-02 | 像素测试锚点 `render_snapshot_at_scale` 已实现零接入；现有像素证据只有 census | `src/widget/snapshot.rs:45` | 待接线 → S2-05 |
| F-03 | a11y `accessible_name` 兜底最终输出 Rust 变体拼写（`format!("{:?}")`），全 widget 仅 2 个生产文件覆盖 | `src/widget/widget_trait.rs:605` 附近 | 待修复 → S7 |
| F-04 | a11y `accessible_description` 只认 `"checked"/"selected"/"expanded"` 三个拼写键，别名状态静默丢失 | `widget_trait.rs` 对应段 | 待修复 → S7 |
| F-05 | 焦点可达两套事实并存：`is_focusable`（仅 21 文件覆盖）与 `FocusPolicy` 各自独立；无「每控件 Tab 可达矩阵」 | `window.rs:831-843`、`runtime/focus.rs` | 待修复 → S3-01 |
| F-06 | 跨家族命名重复：`navigation_stack`×2、`segmented_control`×3、`SearchBox/SearchBar` 并存、`ListBox/ListView` 易混 | 各家族 mod.rs | 待裁定 → S8 命名 gate |
| F-07 | 公开 API 仍有机制词（`set_native/is_native`、`WidgetKind::WebEngineView`），违反原则 #52 | `menu_bar.rs:773-778`、`kind.rs:302` | 待修复 → S8-06 |
| F-08 | profile 门控行为漂移面大：`widgets_unstripped` 737 处、`full_widgets` 827 处；单 profile 绿≠全部成立 | `src/widget/` cfg 计数 | S3-10 矩阵 |
| F-09 | `closed` 生命周期语义只靠文档约束，类型层无区分；用 `set_visible` 验证 `on_close` 会得出错误结论 | `src/widget/base.rs:178-192` | 待修复 → S3-08 |
| F-10 | save_state 同 key 冲突的框架侧行为无显式 API（推断，需先读 `collect_save_state` 确认） | `src/widget/save_state.rs:14-29` | 已裁定（S3-11）：取证后为「先声明者胜 + `log::warn!`」，restore 在同一遍历顺序消费同一 key，故重复 key 往返到同一实例；新增 `duplicate_save_state_keys` 让冲突可在落盘前作为值查询（不做 debug panic：替换弹窗时双实例可合法） |
| F-11 | 图表语义至少 3 个入口并存（ChartWidget / types / svg context），回归面×3 | `chart_widgets/mod.rs` | 待裁定 → S2 深度抽测 |
| F-12 | 顶层弹层 Esc 关闭语义分散三处（Dialog/ModalHost/Popover 族），无跨弹层集成测试 | `dialog_widget.rs`、`modal_host.rs`、`types.rs:1180` | 待修复 → S3-02 |
| F-13 | 超大文件（base.rs 3,002 行、tabwidget.rs 3,500+ 行）令测试锚点难索引 | 文件行数 | S2 索引映射 |

#### B. 平台与基础设施层

| ID | 发现 | 证据 | 落点 |
|---|---|---|---|
| F-14 | `TestHarness::dispatch_to` 跳过命中测试/capture/bubble/焦点/手势，非全链；全链注入只有 runtime `dispatch_*` | `src/test/harness.rs:85-98` | S5-01 裁定 |
| F-15 | `pump_once` 原先仅 alloc_frugal 档可编译；Full 档测试无法确定性驱动真实 EventLoop | `src/event/loop.rs` | 已裁定并实现 → S5-08（去 gate + 队列归属守卫：Full 未 start/已 stop 可 pump，loop 线程在跑时让位） |
| F-16 | 事件注入 per-backend opt-in：上轮扫描称 `inject_drop_event` **仅 macOS** 有——已证伪。实际 11 个后端覆写，仅 `LinuxPlatform` 用 trait 默认（恒 `false`）；普查见 §8B | `traits.rs:2633`；`state_impl.rs:696`；`linux/platform_impl.rs` | 已复验 → S5-07 |
| F-17 | GPU 像素读回依赖真窗口+真适配器（`FramePresenter::new` 需要 RawWindowHandle） | `render/present/presenter.rs:142` | 宿主受限 → S6-02 |
| F-18 | IME 只有 Mock 全链（`MockImeBridge`）；四个真实桥无 headless 验证 | `src/platform/ime.rs:164-215` | 宿主受限 → S6 |
| F-19 | 快照体系四机制并存口径不一：SVG 基线 / 控件 snapshot.rs / test snapshot.rs / check_snapshot_rasters | 各处 | 已裁定（S4-05）：**SVG 为主基线**（243 控件 × 双外观，字节精确）；**像素 `widget::snapshot` 为不变量层**（首圈 6 控件 × 1x/2x：缓冲区尺寸、墨迹存在、墨迹随密度增长），**不提交位图金样**（F-22：无 face 构建的 8×8 fallback 与 rustybuzz shaping 是两条测量路径，位图不可互换）；`check_snapshot_rasters` 保留为像素普查。**三层暂不合并**，合并判据 = 「像素层失败而 SVG 层全绿」的信息增量；观察窗口为 S2-05 接线后的下一轮。S2-05 的「金样入库」按本裁定取消，改为上述 1x/2x 不变量矩阵（已落地） |
| F-20 | `FramePresentation` 注册表 thread_local：跨线程建窗/取 intent 会静默拿 Default（潜在生产 bug 面） | `render/present/intent.rs:70-94` | 待修复 → S6-02 |
| F-21 | stub `quit()` 恒 true，「quit 请求未被环观察到」类场景在 stub 上测不出差异 | `stub.rs:252-258` | S6-01 已知边界 |
| F-22 | 无 face 构建与有 face 构建是两条测量路径（8×8 fallback vs rustybuzz shaping），快照不可互换 | `render/text/mod.rs:169-181`；`tests/snapshot_tests.rs` gate | S4 前置约束 |
| F-23 | 窗口 resize→布局→重绘只有 `Resized` trigger 单点入口；OS 拖拽只能真机 | `app/handle/types.rs:1955-1965` | S5-06 |
| F-24 | a11y 三平台桥（NSAccessibility/UIAutomation/AT-SPI）不可 headless 验证；只有静态门禁 + 类型单测 | `src/platform/accessibility/` | 宿主受限 → S7 |
| F-25 | `src/api` 转发层零内测，靠 8 个对称性集成文件托底 | `src/api/` grep | S8-07 固定项 |

#### C. crates 五子仓

| ID | 发现 | 证据 | 落点 |
|---|---|---|---|
| F-26 | webview 核心控件 `web_view.rs` 零内联测试（15,152 行模块中唯一 0 测的主控件） | crates/rust-widgets-suites | 待修复 → S2-04 |
| F-27 | kanban/gantt「集中测试」结构脆弱：11 个实现文件内联全 0，96 个测试堆在 tests.rs | crates/rust-widgets-suites/src/project | 待修复 → S1 |
| F-28 | maps companions 零测试：`tile_loader.rs`（唯一外部 I/O 部件）、zoom_control、scale_bar、common | crates/rust-widgets-suites/src/maps | 待修复 → S1 |
| F-29 | `dependency_editor.rs` 零测试；devtools `diff_viewer` 的 viewer.rs/model.rs 零内测 | crates/rust-widgets-suites | 待修复 → S1 |
| F-30 | CLI rust2json 反向转换未实现（blue31 §2 P4–P6 范围）；CSS 静态级联未实现（P1） | `crates/rust-widgets-cli/src/cli.rs`、`forward.rs` | **已实现（blue32 本轮）**：`rwui rust2json`（Default/Stripped 反向，边界见模块头）+ CSS 静态级联（支持的 selector/declaration 子集；未支持仍 `RWCLI-006`） |
| F-31 | CLI 模块级单测真空（cli/bundle/forward/diagnostics/app 内联 0），全靠 19 个端到端测试 | crates/rust-widgets-cli | 待修复 → S1 |
| F-32 | suites feature 矩阵只验证 3 个点（all/默认/form-only）；`web-http`（ureq）零测试 | ci.yml:323-342 | 待修复 → S6-04 |
| F-33 | icons/font 子仓自身零测试（完整性门全在主 crate 且需 feature 组合）；单独构建无保护 | crates/rust-widgets-icons、-font | 待修复 → S1 |
| F-34 | mobile-services `android.rs` 651 行 0 测试；CLI/MS 完全不在 CI | crates/mobile-services、ci.yml | 待修复 → S1/S6 |
| F-35 | suites 与主 crate 共享 WidgetKind 已知串味（VideoPlayer/ChapterListPanel 同 kind 曾致接线表折叠出错） | `media_playback/tests.rs:13-35` | 待修复 → S3-09 |

#### D. 测试与验证体系

| ID | 发现 | 证据 | 落点 |
|---|---|---|---|
| F-36 | 无跨控件焦点遍历测试（`widget_keyboard_focus_test.rs` 只断言标志位，未模拟 Tab 链） | tests/widget_keyboard_focus_test.rs | 待修复 → S3-01 |
| F-37 | 无键盘/文本输入的窗口级端到端注入使用（runtime API 存在但 tests/ 零使用） | tests/ grep `dispatch_text_char` = 0 | 待修复 → S5-03 |
| F-38 | 无 UAT 旅程层（多步骤「打开→填表→提交→断言」框架缺失；`TestRunner` 闲置） | tests/ 普查 | 待修复 → S7 |
| F-39 | CI 不测 mini/embedded 的测试套（test-profiles.yml matrix 只有 tablet/mobile）；wasm 只有 check 无运行时测试；覆盖率仅 `--lib` | `.github/workflows/` | 待修复 → S6-04/S6-05 |
| F-40 | 性能回归无自动阈值（criterion 只出数；`PerformanceSnapshot` 闲置；帧率/首帧无基线） | benches/ 普查 | 待修复 → S7-05 |

> 上述 40 条全部转化为 §5 各层的具名条目与 §8A 追踪行。**没有一条悬空。**

---

## §3 Plan 文档核对清单（当前剩余未完成 Plan 条目）

> 口径：2026-12-03 逐文档实测（`[x]`/`[~]`/`[ ]` 计数 + 逐条精读 + 与 `docs/plans/README.md`、
> `CHANGELOG.md` 4.5.0、`docs/issues/issue-20261115.md` 交叉对账）。
> 本节只登记与映射，**不吞并条目**（README §5.4：同一件事不两处各写一半）；各条目的权威原文仍在来源文档。

### 3.1 汇总表（全部来源，一条不漏）

| 来源 | 实测状态 | 剩余条目 | 性质 |
|---|---|---|---|
| blue24.md | `[ ]`=0；§12 U-1…U-15 全 ✅ | 0 条真未做。U-2 音频重采样对齐、U-4 手柄/放大镜 = 宿主/按需；U-12/U-13 = 裁定不做 | 闭环 |
| blue25 / blue26 / blue27 | `[ ]`=0 | 0 条（blue27 RTL 镜像是具名排除，出口=独立计划） | 闭环 |
| blue28.md | `[x]`35 / `[~]`7 / `[ ]`3（其中 1 个是过时提案头文本） | B28.25 桌面外壳集成、B28.28 电源/热提示（均 P3 具名暂缓）；行内子项 B28.13（Android/iOS/Wayland a11y 桥）、B28.18（Android/Harmony 真机）、B28.26（全屏/指针锁可选）、B28.33–36（条件后端边界文档） | 具名暂缓 + 宿主受限 |
| blue29.md | `[x]`47 / `[ ]`7（2 个为叙述文本，真条目 5） | B29.10 Smooth 上线前置、B29.12 三平台画布接线（Android/OH/Windows）、B29.12 vsync 勾选框回填（实质近闭合）、B29.13 Android 实跑、B29.15 present_bench；外加 §7.12 未裁定（DrawImageScaled 档位）、ForcesCpu 具名按需（圆角/路径裁剪、matte、BackdropBlur、3D 五类） | 代码面 + 宿主受限 + 待裁定 |
| blue30.md | `[x]`35 / `[ ]`=0 | 0 条（RW-44 B/C/D 777 名已入账；RW-58 全接入；RW-63 六步闭合） | 闭环 |
| blue31.md | 计划阶段文档；§3 实施状态为权威 | **§2 P1 CSS 静态级联已实现（blue32 4.5.0）；§2 P4 rust2json 已实现**；§1 P1（Editor 内核抽取）+ §1 P2（MarkdownEditor 门面化）未开始；§1 P0 的 `editor::plugin` 暂缓；§1 P5 全量验证收尾未完；§2 P2/P3/P5/P6 与 5 项人工确认未回填 | 部分已实现，其余计划中 |
| FUTURE.md | `[x]`7 / `[ ]`5（README 写 6/6，过时） | ITEM 0 编译期路由闭包（架构决策）、ITEM 1 Linux 非 GTK 对等（策略）、ITEM 2 Harmony SDK（宿主）、ITEM 5 objc2 run() 毕业（宿主存疑+代码面）、ITEM 7 宿主不可见测试（≈58 个测试需重构或 Apple/Android 宿主） | 策略/宿主受限 |
| TODO.md | `[x]`127 / `[ ]`=0 / `[~]`=0 | 0 条 | 闭环 |
| steps.md | 文件自declare参考文档，但 Phase 7 三节仍 Pending + 12 个 `[ ]`，Last Updated 2026-03-07 | a11y/i18n/高级控件特性 12 条——其中 7.1 已被 blue24 §6 与 blue28 B28.13 大幅覆盖 | 陈旧参考，待回填 |
| CHANGELOG.md | 4.5.0（2026-11-16），无 Unreleased 开放承诺 | 0 条 | 闭环 |

### 3.2 文档间口径矛盾（原则 #105 检查，7 条）

1. `README.md:64` 称 FUTURE「6 项已关闭」，实测 7/5——README 计数过时。
2. `blue28.md:7` 过时提案头「所有条目均为 [ ]」与其自身状态表（35 个 `[x]`）矛盾；README「3 项未完成」把文本误算作条目且漏掉 7 个 `[~]`。
3. `issue-20261115.md` §9.5 口径过宽（「无未完成条目」未写明「除具名暂缓外」）。
4. `README.md:22` 称 blue31「计划阶段，不表示已实现」，但 blue31 §3 已实施 §1 P0/P3/P4、§2 P0 且 rwui 已在树内——README 低估进度。
5. `FUTURE.md` ITEM 5 的「this workspace is Linux」与 blue29/30 的 macOS 真机证据矛盾——真实剩余是 `run()` 毕业改造 + cocoa 迁移签收（代码面）。
6. blue29 的「Android 画布接线」在 B29.12（`[ ]`）与 B29.13 行内（`[x]`）两处各写一半且状态相反。
7. `steps.md` 文件头称「Phase 1–N 已全部完成」而 Phase 7 仍 Pending——内部矛盾。

> **处置结果（2026-12-07，blue32 执行轮 29）**：
> - #1/#4：README 已重写，不再包含「6 项已关闭」/「blue31 计划阶段」表述 → **已不适用**（无原文可改）。
> - #2：`blue28.md` 头注改为「初稿提案；当前状态以文末状态表为准（35 `[x]` / 7 `[~]` / 3 `[ ]`）」。
> - #3：`issue-20261115.md` §9.5 补「除具名暂缓/宿主受限项外」。
> - #5：`FUTURE.md` ITEM 5 阻塞原因改为代码面（`run()` 毕业 + cocoa 迁移签收），删除「this workspace is Linux」。
> - #6：`blue29.md` B29.12 明写「B29.13 表中 Android 的 ✅ 指句柄/JNI 已编译，不是画布接线」。
> - #7：`steps.md` 头注改为「Phase 1–6 已完成；Phase 7 仍有 12 条 `[ ]`」。
> blue32 自身不复制这些内容的第二份事实。

---

## §4 测试总则（执行纪律）

### 4.1 用户四条测试规则（固化为本计划强制条款）

| # | 规则 | 实施细则 |
|---|---|---|
| R1 | 发现问题立即修复，修复原则**完整完美最优**（不需要最小改进） | 每条 F-xx 修复必须：修根因；按冰山法则扫同类模式（grep 同类调用点全修）；补齐测试；不留 TODO/占位（原则 #5/#12–#14）。禁止「先最小修补占住坑」 |
| R2 | 每个测试发现的所有问题**全部修复完整后**才重跑，不改一个跑一次 | 轮内只做定点证据（原则 #57）；全量验证每轮最多一次，且必须在最后一次代码改动之后（原则 #102）；批量重跑以「本层全部条目修完」为界 |
| R3 | 测试发现需要前置条件或新增功能时，不犹豫：制定具体方案、增加功能、改进算法，完整解决 | 前置功能按「基础设施先于控件」（原则 #24）立条目 → 实现 → 再回到测试；不得为绕过测试而削弱断言 |
| R4 | 悬而未决或需人工确认的，仔细分析、全局考量、**按推荐方案实施** | 每个待裁定项必须在本计划内给出「推荐方案 + 理由 + 反向意见」；执行轮按推荐方案实施并回写结果；用户否决时才改道 |

### 4.2 与 principle.md 节奏条款的融合

| 条款 | 在本计划中的执行口径 |
|---|---|
| #55–#57（扫描节奏） | 螺旋每层内部不逐条跑门禁；每层出口跑一次该层定点门禁集合 |
| #58–#60（超时纪律） | 一切测试/门禁命令必须设超时（全量 ≥30min、定点 ≥10min、探测 ≥10min）；先单后批；不在循环外套第二层 timeout |
| #102（全量判据） | 改 `src/`/`crates/`/`tests/`/`Cargo.toml` → 层出口全量一次；只改文档/门禁 → 求读者集合逐个定点 |
| #103–#104（SKIP 与预算） | 宿主不具备的能力前置探测、`SKIP(host-limited)` 单独记账；预算声明 `# rw-gate-budget:`，禁止双层超时 |
| #105（标签口径） | 本文件所有「完成/闭环」表述必须带判定口径与未覆盖范围 |
| #106（门控锚定形状） | 新增验收门一律锚定代码语法形状；每个新门禁做一次反向注入并登记 `tools/gates_reverse_injection.md` |
| 美观/流畅量化口径 | 「界面美观正常」= 双外观快照逐字节 + census 主色/非背景像素 + 禁用态对比度实测 + element bounds 无溢出；「操作流畅」= 交互稳态零分配（对齐既有 6 处基线）+ 动画 tick 收敛 + reduced-motion 塌缩正确 + 帧预算（S7-05 接入 PerformanceSnapshot） |

---

## §5 螺旋测试计划 S0–S8

> 螺旋结构：每层有三段——**入口条件**（上层出口 + 本层前置）、**测试内容**（具名条目）、
> **出口条件**（该层验收门全绿）。层与层环环相扣：下层发现的问题回修后**从 S0 重入**（冒烟 → 该层定点 → 全量一次）。

```mermaid
flowchart TD
    S0[S0 冒烟与编译矩阵] --> S1[S1 单元测试层]
    S1 --> S2[S2 单控件层]
    S2 --> S3[S3 多控件组合层]
    S3 --> S4[S4 界面设计模拟层]
    S4 --> S5[S5 操作与事件模拟层]
    S5 --> S6[S6 平台与端到端集成层]
    S6 --> S7[S7 用户验收层 UAT]
    S7 --> S8[S8 AI agents 体验验收层]
    S8 --> DONE{全部绿?}
    DONE -- 否: 批量修复 R1/R2 --> S0
    DONE -- 是 --> NEXT[下一螺旋圈: 加深抽样/扩矩阵]
    NEXT --> S2
```

### S0 冒烟与编译矩阵（每轮入口，全部螺旋圈共用）

- **入口条件**：无（本层是起点）。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B32-S0-01 | 默认档编译：`cargo check --all-targets` + examples | `Finished`，0 error 0 warning |
| B32-S0-02 | 设备 profile 矩阵：`--no-default-features --features` × {desktop, tablet, mobile, embedded, mini}（原则 #48 命令判据） | 5 档全绿 |
| B32-S0-03 | 编辑器 feature 矩阵 7 格（blue31 §1.5 编译矩阵原表复跑） | 7 格全绿 |
| B32-S0-04 | suites 单组矩阵：7 个组 feature 各自 `cargo check` + {webview+js-engine}、{webview+web-http} 组合 | 9 格全绿（补 F-32 的洞） |
| B32-S0-05 | wasm32 检查：`--target wasm32-unknown-unknown` × {wasm+desktop, wasm+tablet, wasm+mobile, wasm+embedded, wasm+mini} | 5 格全绿 |
| B32-S0-06 | 交叉编译抽查（历史坏格优先，原则 #60）：android aarch64 / windows gnu / bsd | 全绿或 `SKIP(host-limited)` |
| B32-S0-07 | 冒烟：`bash tools/smoke_demos.sh`（8 演示 × 默认/embedded 双档） | exit 0 |

- **出口条件**：上表 7 条全绿（或具名 SKIP 入账）。

### S1 单元测试层（模块级，`cargo test --lib` + crates 内联）

- **入口条件**：S0 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B32-S1-01 | 基线全绿：`cargo test --lib --features desktop`；suites `--all-features`；cli/ms/font/icons 各自 `cargo test` | 全绿；失败条目按 §7 修复 |
| B32-S1-02 | 补齐零测生产模块（F-25/26/27/28/29/31/33/34）：`src/api`（或明示由集成托底并注释）、`web_view.rs`、kanban/gantt 拆分、maps companions、`dependency_editor.rs`、diff_viewer viewer/model、CLI 五模块、icons 单包完整性（字节/枚举-表对齐/NOTICE SHA-256）、font 字节与 feature→模块映射、mobile-services android 桩路径 | 每个具名模块 ≥1 条行为测试；`check_control_has_tests.sh` 保持 PASS |
| B32-S1-03 | 薄弱模块加固：designer（3）、quality/performance（4）、clipboard（3）、undo/shortcut（2）、render_engine/object/error（1）各补至 ≥5 条核心行为测试 | `cargo test --lib` 计数上升且全绿 |
| B32-S1-04 | 属性测试扩展（proptest）：布局算法不变量（rects ⊆ container、无重叠、flex/网格 round-trip）、主题解析 round-trip、overscroll 数学收敛 | `tests/property_based_tests.rs` 新增 ≥3 个属性且 1000 case 稳定 |
| B32-S1-05 | `src/test` 去留裁定（F-01，XC-07）：**推荐方案 = 保留并接线**（S5-01 详述理由），不做迁移大手术 | 裁定回写本文件 §8A |

- **出口条件**：B32-S1-01…04 全绿；S1-05 已裁定。

### S2 单控件测试层（五要素矩阵）

- **入口条件**：S1 出口。
- **五要素矩阵**（每个控件的行为契约，全部可 headless 断言）：
  ① 属性 setter → 重绘/几何变化（`properties_dyn` 写 → 读回 → 绘制证据）；
  ② 事件 → 状态变化（runtime `dispatch_*` 全链注入）；
  ③ 边界值（空/零/越界/min>max/多字节截断，对齐 `handle_crossed_range_tests.rs` 模式）；
  ④ 禁用态（禁用清除进行中手势 + 禁用绘制可见 + hover 不再触发）；
  ⑤ 主题双外观（light/dark 快照）。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B32-S2-01 | 全量普查升级：426 控件 × 每控件五要素中**至少 3 要素**有测试（现状 `check_control_has_tests.sh` 只保证 ≥1） | 新门禁（锚定形状）输出计数表；缺口逐控件列出并清零 |
| B32-S2-02 | 深度抽测每圈 6 控件（首圈定：Button / LineEdit / BarChart / CodeEditor / VirtualList / MessageBox；后续圈轮换，覆盖共享 kind 的 19 个控件优先） | 每控件五要素全矩阵 + 边界表 |
| B32-S2-03 | 零测重点控件补齐：`web_view.rs`、`tile_loader.rs`、`dependency_editor.rs`、diff_viewer 三文件（与 S1-02 分工：S1 管模块级，S2 管控件级行为） | 五要素矩阵达标 |
| B32-S2-04 | 共享 kind 控件不漏测：13 个共享 kind × 全部 19 个共享控件逐一断言（`census.rs` 清单为准） | 19/19 有测试 |
| B32-S2-05 | 像素锚点接线（F-02）：`render_snapshot_at_scale` 接入首圈 6 深测控件的 2x DPI 金样 + 非法 scale 回退 + 透明背景保留 | 金样入库（`snapshots/` 像素目录）+ 对比测试全绿 |
| B32-S2-06 | 编辑器专项（blue31 重构前基线锁定）：CodeEditor/MarkdownEditor 的配置错误路径、只读 span、undo 限、多缓冲、palette 即时生效、IME 组合——先锁行为基线，重构（§8B blue31 P1/P2）后逐字节对拍 | 基线测试全绿并作为 blue31 验收输入 |

- **出口条件**：S2-01 计数表缺口清零；S2-02…06 全绿。

> **2026-12-03 执行轮 2（S2）**：S2-01 的门禁为 `tools/check_control_five_element_coverage.sh`
> （形状锚定、非空检查、反向注入已登记 `tools/gates_reverse_injection.md`）。
> 执行前实测 238 个可枚举控件中 9 个低于 3 要素；本轮为这 9 个补齐后：
> **5 要素 158 / 4 要素 62 / 3 要素 18 / 低于 3 要素 0**。
> S2-02 的六控件（Button / LineEdit / BarChart / CodeEditor / VirtualList / MessageBox）已逐一核对五要素；
> 其中 BarChart、CodeEditor 补了 disabled（④），MessageBox 补了主题双外观（⑤），其余三类补齐见 `docs/log/log-20261203-1.md`。
> S2-03 的零测控件已在 S1-02 落点；S2-04 的 19 个共享 kind 控件全部在 238 集合内并通过本门禁，另有
> `properties_tests.rs` 的共享 kind 可区分性测试托底；S2-06 的六项基线均有既有测试（配置错误、只读 span、undo、
> 多缓冲、palette、IME），本轮只补 disabled 两例。【~】= S2-05 像素金样与 6 控件未入库。

### S3 多控件组合层

- **入口条件**：S2 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B32-S3-01 | 焦点链遍历（F-05/F-36）：Tab / Shift+Tab 在真实窗口树的遍历顺序、`is_focusable`×`FocusPolicy` 联合矩阵（每控件一个单元格）、焦点环绘制理由（对齐 `check_focus_ring_respects_reason.sh`） | 遍历测试全绿；矩阵表产出且无「可聚焦但非 Tab 停靠点」的未解释单元格 |
| B32-S3-02 | 弹层栈 Esc 契约（F-12）：Dialog/ModalHost/Popover/BottomSheet/Menu/Tooltip 任意叠层时，按 Esc 恰好关栈顶一层；escape_button 被移除后回退 reject | 组合遍历测试全绿 |
| B32-S3-03 | 滚动链：wheel_claim（未移动让位祖先）+ overscroll（钳制/橡皮筋/回弹）跨 ScrollArea>VirtualList>DataGrid 嵌套 | 嵌套滚动测试全绿 |
| B32-S3-04 | 容器子约束：`child_kinds_for` 全表（含 wildcard）× 违规子件被拒 | 拒绝路径测试全绿 |
| B32-S3-05 | 复合控件 handle 内容模型：tab/grid/splitter/dialog 的 handle setter 真达本体（扩展既有 16 测） | 全绿 |
| B32-S3-06 | 数据绑定端到端：`Binding::set` → View diff → apply → 活控件 → 用户输入回写 `user_input` 标记 | 全绿 |
| B32-S3-07 | 菜单+工具栏+快捷键联动：ActionManager 禁用 → 按钮禁用；菜单触发 → poll 队列 → 回调 | 全绿 |
| B32-S3-08 | 生命周期语义（F-09）：Dialog/ModalHost/NavigationDrawer/snackbar/bottom-sheet 的 `closed` 发射路径专项锚定（可见性切换不算关闭） | 每个弹层一条「visible≠closed」测试 |
| B32-S3-09 | 共享 kind 串味回归（F-35）：VideoPlayer/ChapterListPanel 等同 kind 控件的接线表按 canonical_name 而非 kind 折叠 | 回归测试全绿 |
| B32-S3-10 | profile×行为矩阵（F-08）：widgets_unstripped 专属控件（ToggleButton 等）在 stripped 档的行为差异逐条登记并断言诚实（不半实现） | 矩阵表 + 断言全绿 |
| B32-S3-11 | save_state 组合（F-10）：宿主改名 → 状态迁移；双实例同 key 行为确认并按推荐方案处理（推荐：同 key 后写覆盖前写并在 debug 断言下告警——先读 `collect_save_state` 取证后定案） | 全绿 + 裁定回写 |

- **出口条件**：上表 11 条全绿。

### S4 界面设计模拟层（designer / JSON / rwui / 快照）

- **入口条件**：S3 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B32-S4-01 | 设计器双模式一致性扩展：`mode_consistency_test.rs` 覆盖面从现有样本扩至全部 231 kind | 覆盖表无缺口 |
| B32-S4-02 | manifest 契约全套：JSON 往返逐字节（每控件）、2,456 属性 schema 与真实 get/set 一致、832 事件载荷类型与真实信号类型一致、枚举 token 回环、约束三路一致（write_property/JSON/生成器） | 四个既有门禁 + 对应测试全绿 |
| B32-S4-03 | JSON 加载端到端：JSON 文档 → 控件树 → 布局 → `render_frame_tree` 像素/SVG 双通道证据；坏 JSON/未知控件/约束违规的错误路径 | 全绿 + 错误消息可操作（S8-04 口径） |
| B32-S4-04 | rwui 端到端：`check`（样例 bundle 零诊断）/ `json2rust --check`（零漂移）/ `fmt`（语义保持）/ `create`（5 profile 产物可编译，对齐 `generator_output_compiles_test.rs` 思路） | 全部 exit 0；drift 注入 → exit 1 |
| B32-S4-05 | 快照体系整合裁定（F-19）。**推荐方案**：SVG 体系（`check_svg_snapshots.sh`，registry 派生全量）为主基线；像素 `Snapshot`（RWSNAP01）作为首圈深测控件 + chart/text/编辑器核心集的金样层；`check_snapshot_rasters` 保留为像素普查；**删除裁定**：待 S2-05 接线后观察一轮，若像素层与 SVG 层零信息增量再议合并。字体前置约束（F-22）写入两个测试的文档头 | 裁定回写；三层各自全绿 |
| B32-S4-06 | 主题体验：`themes/` 4 预设 × 双外观 fixture 同步；`set_theme_faded` 跨淡 tick 收敛；系统 accent 注入 | 全绿 |
| B32-S4-07 | rwui CSS 静态级联验收准备（blue31 §2 P1，§8B）：定义「有样式表时应用成功」的可测行为契约（当前只有 RWCLI-006 gap） | **已交付契约草案**：见 § 附录 A（现状证据 + A.2 五条可测契约 + A.3 五条测试草案 + A.4 先契约后实现的理由）；CSS 阶段实现后逐条转绿 |

- **出口条件**：S4-01…06 全绿；S4-05/S4-07 裁定回写。

### S5 操作与事件模拟层（点击模拟的主战场）

- **入口条件**：S4 出口。
- **事件注入矩阵**（全部经 runtime `dispatch_*` 全链，先 headless 断言）：

| 输入 | 注入方式 | 断言焦点 |
|---|---|---|
| 单击/双击/长按 | `dispatch_pointer_event` press→release 成对 + `DoubleClickTracker` 时间注入 | 点击到达、双击判定、长按阈值 |
| 拖拽序列 | press → n×move → release（新封装，见 S5-04） | 选区、拖动、签名平滑 |
| 右键/context menu | `dispatch_context_menu_event` | 菜单弹出与命中 |
| 滚轮 | `dispatch_wheel_event` | 滚动链让位（S3-03 联动） |
| 键盘 | `dispatch_event(KeyPress)` + `dispatch_text_char` | 输入、快捷键、Tab/Shift+Tab（S3-01 联动）、Esc（S3-02 联动） |
| IME | `MockImeBridge` composition/commit/cancel | 组合串、提交失败不残留 |
| 手势 | `GestureEngine::process(&Event, now_ms)` 合成时间序列 | Tap/DoubleTap/LongPress/Swipe/Pinch/Rotate |
| resize | `dispatch_resize` / stub `queue_resize_trigger` | 布局重排（S5-06） |
| DnD | `inject_drop_event`（11 个后端覆写；仅 `LinuxPlatform` 用 trait 默认，见 §8B 普查） | 桩测试 + 矩阵缺口登记 |

- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B32-S5-01 | 事件模拟门面裁定（F-01/F-14）。**推荐方案 = 双轨并存、职责写死**：tests/ 与新集成测试统一用 runtime `dispatch_*`（窗口级全链，含命中测试/capture/bubble/焦点/手势）；`src/test/` 的 `WidgetTester/LayoutTester` 仅用于控件级快速单元场景，并在 `src/test/mod.rs` 写明分工注释，退役决策（XC-07）以「接线完成、分工注释落盘」结案——不做 testkit 迁移大手术（原则 #51：无实测重复不引入间接层） | **已裁定并落盘**：按推荐方案双轨并存；`src/test/mod.rs` 新增「Division of labour with `widget::runtime::dispatch_*`」小节（窗口/树 → `dispatch_*`；单控件 → `src/test/`；XC-07 以本注释结案，不迁移） |
| B32-S5-02 | 全链点击回归扩面：`dispatch_pointer_event` 注入覆盖 50 个代表控件（每家族 ≥3）press→move→release→回调 | **已交付**：`tests/control_click_matrix_test.rs`（50 控件表，覆盖 base/input/display/view/container/nav/menu/chart/special/advanced 十家族），每格互不重叠的真实窗口根；统一谓词 = 按下被投递 **且**（基类报 `Pressed` **或** 发布 `clicked` 在松开时触发）；50/50 绿 |
| B32-S5-03 | 键盘/文本端到端（F-37）：`dispatch_text_char` + KeyPress 驱动 LineEdit/SpinBox/ComboBox/CodeEditor/DatePicker（含 max_length 多字节截断、EchoMode、快捷键序列） | **已交付**：`tests/keyboard_text_end_to_end_test.rs` 7 测（LineEdit 打字/Backspace、max_length 按**字符**截断（3 字符 9 字节）、密码 echo 保留真值并发布模式、SpinBox 输入+Enter 提交、ComboBox 键盘步进、CodeEditor 缓冲写入、DateEdit 键盘分区步进）；值一律经 capability 属性路由读回 |
| B32-S5-04 | 手势序列封装：新增 `tests/gesture_sim.rs` 提供 `drag()/double_click()/long_press()/pinch()` 合成器（复用 `GestureEngine` 合成时间），signature_pad/code_editor 拖拽改用统一封装 | **已交付**：`tests/gesture_sim/mod.rs`（Cargo 目标规则下模块路径；`drag`/`drag_mounted`/`drag_widget`/`drag_events`/`double_click`（`DoubleClickTracker` 注入时间）/`long_press`/`pinch`，阈值取自 `gesture::tuning()`）+ `tests/gesture_sim_test.rs` 6 测（含长按阈值的**负半**断言）；`signature_pad_smoothness_probe` 与 `code_editor_drag_allocations` 改用手势合成器后全绿 |
| B32-S5-05 | IME 全链矩阵：LineEdit/CodeEditor/MarkdownEditor × composition/commit/cancel/提交失败 | **已交付**：`tests/ime_end_to_end_test.rs` 8 测（LineEdit 4：组合/提交/空 preedit 取消/**禁用与只读下的提交**；CodeEditor 2；MarkdownEditor 2）。**修复 F27**：三个控件在 disabled/read-only 早退前不再丢弃 IME 事件，组合串不会在无法应用的提交后残留（反向注入：撤掉 LineEdit 守卫 → 2 测红） |
| B32-S5-06 | resize→布局→重绘矩阵：5 个嵌套容器 × 3 次 resize 序列，断言重排与局部重绘区域（`with_recorded_invalidations`） | **已交付**：`tests/resize_layout_repaint_test.rs`（5 层嵌套 GroupBox × 3 次 resize，三步序列）。**修复新发现缺陷**：桌面首选后端 `CustomPaintControlBackend` 未实现 `pop_widget_trigger_event_for`，导致 `drain_widget_triggers_for` 在该后端上是静默 no-op；补实现于 `src/control_backend/custom/create_widgets_helpers.in.rs`，测试改为只走目标 drain。实测：每步 13 次整面失效，**未观测到窄化重绘**（记录为事实，不臆称已优化） |
| B32-S5-07 | DnD 注入缺口登记（F-16）：以 stub 桩测 DnD 契约；wayland/windows/linux 的 `inject_drop_event` 缺失登记为宿主受限条目（映射 §8B） | **已交付**：`tests/dnd_contract_test.rs` 3 测（未知目标拒绝且不入队 / 被拒注入不得由 `poll_drop_event` 伪造 / 接受后逐字段往返且恰一次）。**更正 Plan 前提**：`inject_drop_event` 并非仅 macOS——11 个后端覆写（§8B 普查）；仅 `LinuxPlatform` 用 trait 默认（恒 `false`），Windows 实现仅在 `target_os = "windows"` 下生效 |
| B32-S5-08 | 时序档位裁定（F-15）。**推荐方案**：mini 档用 `pump_once` 驱动真实 EventLoop 时序测试；Full 档以手动 dispatch 为准，并为 Full 档立一条 test-gate 的同步泵（`pump_once` 去 gate 或 test-gate 复制品，实现时按 #48 命令判据验证），作为 R3「前置功能新增」项 | **已裁定并交付**：mini 档以 `pump_once` 驱动真实 EventLoop；Full 档以手动 dispatch 为主，`pump_once` **去 gate** 作为同步泵（一个实现；timer tick 仍 `alloc_frugal`，因为 Full 的 timer worker 投递到同一队列）。守卫改为「队列归属」而非 running 标志：Full 档当 loop 线程在跑时 pump 返回 `false` 让位，未 start / 已 stop 时由调用方 pump；frugal 档仍按 running。`tests/event_loop_pump_test.rs` 3 测（单事件+空队列 / 优先级先于到达序 / 线程拥有队列时让位）。#48 判据：`desktop`/`tablet`/`mobile`/`mini`/`embedded`/`android` 六档 `--all-targets` 全编译 |

- **出口条件**：S5-02…07 全绿；S5-01/S5-08 裁定与实现回写。

### S6 平台与端到端集成层

- **入口条件**：S5 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B32-S6-01 | headless 全链验收通道固化：`with_platform(StubPlatform)` → `create_window` → 挂载树 → 事件注入 → `paint_tree_into` → `take_frame_rgba` → `Snapshot::compare`，封装为 `tests/uat_headless.rs` 公共基建（S7 旅程的底座） | **已交付**：`tests/uat_headless/mod.rs`（Cargo 目标规则下模块路径）—— `HeadlessScene`：`with_platform(StubPlatform)` → `create_window` → `register_with_id` 把平台窗口与运行时 `Window` 合为同一 id → `mount` 挂子树 → `click`/`type_text` 注入 → `paint_tree_into`（`SoftwarePaintBackend`）→ `take_frame_rgba` → `Snapshot::compare`。`tests/uat_headless_test.rs` 首个表单旅程（空帧两次相等、输入后帧变化、提交 `clicked` 恰一次）绿 |
| B32-S6-02 | present 三路回归：Default/Exact/Smooth + ForcesCpu census（具名 7 变体不回归）+ thread_local intent 同线程约束的回归测试（F-20） | **已交付**：`intent.rs` 新增 F-20 同线程约束回归测（主线程 `Exact`，子线程读回 `Default`，主线程保留）；`smooth.rs` 新增具名 `ForcesCpu` census 回归测（逐角半径圆角描边 + recorded text，及 `3d` 下 5 个 quad/mesh 变体，按 `variant_name` 逐名核对）。`check_present_matrix.sh`：macOS `RUN PASS`，objc2/Android/OHOS/Windows/Linux/wasm/iOS 均 `SKIP(host-limited)` 且具名原因。⚠️ Plan 的「7 变体」与当前分类器不符（`ForcesCpu` 面更广），以「具名家族逐名核对」为判据 |
| B32-S6-03 | 平台矩阵：`check_profiles.sh`、`check_platform_impl_matrix.sh`、交叉编译门禁组（25 个）按层出口定点跑 | **已交付**：`check_profiles.sh` 全绿（修正两个既存编译断裂：① `desktop,no-declarative-view` 下 `designer::generator::WIRE_PROP_PREFIX` 无条件引用 `crate::view`；② `android-jni` 档 `jni` 0.22 API 未迁移——回退 pin 到代码所用的 0.21）。`check_platform_impl_matrix.sh` 绿。`check_profile_target_matrix.sh`：**15 cells RUN / 0 SKIP / PASS**（host 5 profiles + 10 cross cells，含 windows/linux-gnu/ios/android/ohos/wasm）；修复 `wayland/portal.rs` 的 zbus 5.19 API 漂移。⚠️ Plan 所称「交叉编译门禁组（25 个）」在仓内无对应清单（具名 `check_*_cross.sh` 为 6 个，另 `check_profile_target_matrix` 覆盖跨目标矩阵）；按可执行判据「全绿或 SKIP 入账」执行并记账 |
| B32-S6-04 | wasm 运行时测试（F-39）：`wasm-bindgen-test` 首批 10 个纯逻辑套件（json/style/layout/signal/data_binding）跑通浏览器或 node 档 | **已交付**：`tests/wasm_logic_suites_test.rs` 10 个 `#[wasm_bindgen_test]`（style×3、layout×2、signal×2、data_binding×3），`wasm-pack test --node --no-default-features --features wasm` 本地实跑 **10 passed / 0 failed**（整轮 wasm 测试 43 passed / 0 failed / 16 ignored）。`json` 套件由 data_binding 第 3 例补足：`crate::json` 为 `full_widgets` 门控，wasm 档无 device profile，故该模块不存在（能力事实，非跳过）。顺带修复 wasm 下单测编译断裂：`gpu::performance` 的 `publish` 测未跟随方法 gate。**CI 步骤草案**：`wasm-pack test --node --no-default-features --features wasm` + node 缓存 |
| B32-S6-05 | CI 矩阵补洞（F-39）：mini/embedded 测试套 job、覆盖率扩到 `--all-targets`（`cargo-llvm-cov`）、suites 组合矩阵接 CI | **已落地**：`test-profiles.yml` 新增 `test-mini-embedded`（矩阵 mini/embedded，`cargo test --lib --no-fail-fast`）、`suites-feature-matrix`（`--all-features` / 默认 / `form` / `web-http`，按实际 feature 名纠正）、`wasm-runtime-tests`（`wasm-pack test --node --no-default-features --features wasm`）；`ci.yml` 覆盖率改 `cargo llvm-cov --all-targets`；YAML 经 PyYAML 校验 |
| B32-S6-06 | 真机/模拟器档（按宿主 SKIP 分账）：Android emulator e2e（已有）、iOS Simulator（已有）、Wayland 合成器（已有）、GTK 主线程、AppKit modal、Win32 键盘、Harmony、Redox——逐项归类「可 CI / 需模拟器 / 需实机」 | **已交付**：三档清单落 §8B-1（Tier A CI 可跑 / Tier B 需模拟器或合成器 / Tier C 需实机），逐项具名当前证据与阻塞 |
| B32-S6-07 | FFI/binding：`check_binding_symbol_coverage`、`check_jni_signatures`、`check_abi` 定点全绿 | **已交付**：`check_binding_symbol_coverage.sh`、`check_jni_signatures.sh`（57 + 19 声明对齐；Android `.so` 导出符号校验在无产物时具名跳过）、`check_abi.sh`（152 个 `rw_*` 符号、ABI v8）全绿 |

- **出口条件**：S6-01…02、07 全绿；S6-03…06 按档位记账无隐藏失败。

### S7 用户验收层（UAT）

- **入口条件**：S6 出口（headless 通道可用）。
- **旅程脚本**（全部经 B32-S6-01 通道，被测代码限于 src/crates；`demo/` 仅作脚本素材）：

| 条目 | 旅程 | 验收判据 |
|---|---|---|
| B32-S7-01 | 表单旅程：打开表单 → 逐字段填写（含错误输入）→ 校验反馈 → 提交 → 状态落库（data_binding） | **已交付**：`tests/uat_journey_form_test.rs`——LineEdit 输入 → SpinBox 限定 0..=10 后输入 999 回车修复为 10（真实校验反馈，读回 published `value`）→ 提交 `clicked` 恰一次 → 值经 `Binding` 落库；空帧稳定、填充后帧变化 |
| B32-S7-02 | 数据表格旅程：加载 → 排序 → 筛选 → 滚动（虚拟列表）→ 多选 → 行动按钮 | **已交付**：`tests/uat_journey_data_table_test.rs`——DataGrid + VecTableModel：加载 30×3 → 排序 `0:asc`（首格 Item 00）→ 过滤 `1=keep`（10 窗口行）→ 滚轮虚拟滚动 `scroll_row==5`（窗口从投影行 3 起）→ Extended + Shift+Down 多选 `[6,7,8]` → 行动按钮 `clicked` 一次。边界：表头命中坐标为 `pub(crate)`，排序经公开 `set_sort_specs`；harness 指针不带修饰键，多选经真实 Shift+Down |
| B32-S7-03 | 编辑器旅程：打开 → 编辑（undo/redo）→ 查找（FindBar）→ 折叠 → 主题切换 → 保存状态恢复（save_state） | **已交付**：`tests/uat_journey_editor_test.rs`——CodeEditor：加载 46 行 → 打字 → undo/redo（`undo_depth` 0/1）→ 编辑器内 find + `FindBar`（2 命中、选中 "Ada"、`search_changed`）→ 折叠块（1 区域 44 隐藏行）→ 浅/深主题切换（`SyntaxPalette`）→ `viewport_snapshot`/`apply_viewport` 往返。边界：编辑器未实现 `SaveState`，以视口快照为最接近的公开恢复契约 |
| B32-S7-04 | 图表交互旅程：缩放 → crosshair → 参考线 → 图例切换 → 动画进度 0/1 等价性 | **已交付**：`tests/uat_journey_chart_test.rs`——BarChart 360×240：滚轮缩放（span < 3）→ crosshair → 参考线（`line_count==1`）→ 图例点击隐藏系列（`series_toggled` 一次）→ `set_bar_growth_progress` 0/1 帧不同、回到 0 字节相等。边界：参考线是伴生 overlay，按其 `plot_area` 规则以 1×1 命中矩形挂载，避免遮挡图例点击 |
| B32-S7-05 | 对话框栈旅程：MessageBox → FileDialog → Popover 叠层 → Esc 逐层退栈（S3-02 联动） | **已交付**：`tests/uat_journey_dialog_test.rs`——三层入模态栈；Esc 只关顶层（popover `shown=false`/`dismissed`），下层保持打开；host `exit_modal` 后下一 Esc 关 FileDialog（`rejected`），再下一 Esc 到 MessageBox。边界：MessageBox 自身不隐藏（其文档如此），由 host 关 `visible`；FileDialog/Popover 关闭不自动出栈，host 调 `exit_modal`——均已断言 |
| B32-S7-06 | 体验检查单（美观）：双外观快照抽查 30 控件、禁用态对比度实测、element bounds 无溢出、图标 ink 普查 | **已交付**：`check_svg_snapshots.sh` 243 控件 × 双外观（506 SVG，重生成逐字节一致，远超 30）；`check_snapshot_rasters.sh` 20 raster / 546 snapshot 无 1×1 占位；`disabled_text_contrast` 1 测；`icon_census_test` 6 测；`check_control_rendering.sh` P1–P5 全过、overflow 豁免 0（243 控件无豁免） |
| B32-S7-07 | 体验检查单（反馈）：hover 探针扩面（input_hover/spinbox 模式 → 全家族）、按下态、焦点环、忙碌/进度指示 | **已交付**：`tests/hover_family_matrix_test.rs` 10 家族各 ≥1 控件（7 家族 `MouseEnter` 即重绘；view/chart 用 Enter+Move 真实手势），rest↔hovered SVG 不等；`state_visual_probe`（disabled 34 / hover 16）+ `check_focus_ring_respects_reason` |
| B32-S7-08 | 体验检查单（流畅）：6 处分配预算基线保持零增量；动画 tick 收敛；reduced-motion 塌缩；`PerformanceSnapshot` 接线建立帧预算基线（F-40） | **已交付**：分配预算测试保持（signal/path/chart）；`tests/frame_budget_baseline_test.rs` 用 `PerformanceSnapshot` 建帧预算基线（保存/重载/容差比较，无绝对毫秒阈值，连续 8 次稳定）；reduced-motion 由既有动画测试覆盖 |
| B32-S7-10 | i18n 验收：locale_number、目录诊断门禁、双外观 + 双语言快照抽样 | **已交付**：`check_i18n_catalogue` 绿；`tests/i18n_dual_language_snapshot_test.rs`：同一 CheckBox 在 en/zh-cn 下 announced name 与 SVG/frame 均不同（`CheckBox` vs `复选框`），退出恢复原 locale |
| B32-S7-11 | 容错验收：交叉范围、坏 blob 拒绝且不部分应用、错误消息可操作整改（`check_error_messages.py` 报告逐条清零） | **已交付**：`tests/image_bad_blob_rejection_test.rs` 2 测（坏签名拒绝且后续合法解码仍成功；截断流拒绝）；错误消息严格扫描 **0 / 751**（修复扫描器「同行窗口」漏检与 `re.VERBOSE` 多词失效后重扫），`check_error_messages_ratchet.sh` 基线归零 |

- **出口条件**：S7-01…11 全绿（真机项按档位记账）。

### S8 AI agents 体验验收层（面向下游 AI/设计器的机器可读契约）

- **定位**：把「AI agents 体验」固化为可测验收——AI 生成/修改 UI 代码时依赖的全部机器可读面必须诚实、完整、可往返。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B32-S8-01 | manifest 机器可读面：`export_capability_schema --check` 零漂移；231 kind 全部有 manifest；commands 全部可描述（对齐 suites wiring 四断言范式） | 全绿 |
| B32-S8-02 | 生成闭环：designer mode2 生成 → 编译 → lint clean（两个既有测试）+ rwui `json2rust` → 编译 → `--check` 零漂移；`rust2json` 反向 → 与源文档语义相等 | **已交付**：既有生成/编译/`--check` 全绿；新增 `rwui rust2json` 反向 5 测（Default/Stripped、`-o`、非生成输入、损坏树） |
| B32-S8-03 | 名称解析卫生：canonical/aliases 两向解析、别名遮蔽检测（既有 hygiene 测试）扩到 suites 40 控件 | 全绿 |
| B32-S8-04 | 错误与诊断可操作性：`check_error_messages.py` 报告整改（B32-S7-11 联动）；RWCLI-NNN NDJSON 稳定码契约回归 | **已交付**：修复扫描器两处漏检（wrapped literal、`re.VERBOSE` 多词）后，全仓 **0 / 751**；`check_error_messages_ratchet.sh` 基线 0（只允许减少）；反向注入红→绿 |
| B32-S8-05 | API 对称性固定项：`blue9_r1_api_symmetry_test.rs` + `widget_accessor_routing_test.rs` 每轮验收固定跑 | **已交付**：7 + 3 passed |
| B32-S8-06 | 命名规范 gate（F-06/F-07）：公开 API 机制词扫描 gate（原则 #52 形状锚定）；`set_native/is_native`、`WebEngineView` 等具名项按 R4 推荐方案处置（推荐：`is_native` → `uses_platform_chrome` 类意图命名，`WebEngineView` 保留 kind 名但在文档写明语义——破坏性改名走 #21 放行条件） | **已交付**：`check_public_api_mechanism_words.sh` 落地（16138 shape / 47 finding 全 allowlisted；12 条 `TODO(debt)` 每次可见）；`is_native`/`set_native` 为 `is_platform_bridged`/`set_platform_bridged` 的兼容别名，`WebEngineView` 为具名领域例外；双向反向注入红→绿 |
| B32-S8-07 | 文档-代码一致：cookbook 路径真实（既有）、README 示例检查、`check_codemap_counts`、`check_changelog_sync` 定点 | 全绿 |

- **出口条件**：S8-01…07 全绿（S8-06 为 gate + 处置，不是一次性扫描）。

---

## §6 外部验证工具清单（测试执行时安装）

> 已在 dev-deps 内的不重复列（criterion 0.8.2 / proptest 1.12 / tempfile 3.27）。
> 「档位」= 该工具服务的螺旋层；宿主不具备对应档位时按 #103 SKIP。

| 工具 | 用途 | 安装 | 档位 |
|---|---|---|---|
| cargo-nextest | 并行/过滤测试，缩短全量重跑时间（R2 效率） | `cargo install cargo-nextest --locked` | 全部 |
| cargo-llvm-cov | 覆盖率（含集成测试，修复 F-39 的 `--lib` 盲区） | `cargo install cargo-llvm-cov` | S1–S3、S6-05 |
| wasm-bindgen-cli + wasm-pack | wasm 运行时测试（F-39） | `cargo install wasm-bindgen-cli wasm-pack` | S6-04 |
| cargo-machete | 未用依赖清扫（随 S0 卫生检查） | `cargo install cargo-machete` | S0 |
| miri（nightly） | unsafe 审计抽测（历史 miri_audit 的复验档） | `rustup +nightly component add miri` | S1 抽测 |
| cargo-flamegraph | 流畅性归因（帧超预算时） | `cargo install flamegraph` | S7-08 |
| ImageMagick | 像素金样失败的差异可视化辅助 | `brew install imagemagick` | S2-05、S4-05 |
| Playwright | wasm_gallery 浏览器档 UAT（S6-04 之后） | `npm i -D playwright && npx playwright install` | S6/S7 wasm 档 |
| macOS：Accessibility Inspector（Xcode 自带） | a11y 桥真机档读屏验证 | 随 Xcode | S7-09 真机档 |
| Windows：Accessibility Insights | UIAutomation 档验证 | 官网安装 | S7-09 Windows 档 |
| Linux：Accerciser（AT-SPI） | Linux a11y 档验证 | `apt install accerciser` | S7-09 Linux 档 |
| Android SDK emulator / Xcode Simulator / weston | 已在 CI 使用，本地档按需 | 现有 CI 配置 | S6-05、S6-06 |

---

## §7 发现问题的修复流程（R1–R4 实施细则）

1. **登记**：测试失败 → 记入 `docs/log/log-<date>.md`，格式 = 条目 ID + 失败证据（命令+输出摘录）+ 根因假设。
2. **分类**：阻断（编译/崩溃/数据错误）→ 体验（美观/流畅/反馈）→ 规范（命名/文档/口径）。阻断优先（原则 #3）。
3. **冰山扫描**（R1）：每个缺陷 grep 同类模式，一次修一类；修复必须可观测（原则 #12）。
4. **前置功能**（R3）：缺基建 → 按「基础设施先于控件」立条目 → 实现（带测试）→ 回到测试。禁止为绿灯削弱断言（原则 #15/#11）。
5. **悬而未决**（R4）：按本计划内「推荐方案」实施；实施结果回写；用户否决才改道。当前具名待裁定项：S1-05（src/test 去留）、S4-05（快照整合）、S5-01（事件门面）、S5-08（同步泵）、S8-06（机制词处置）、§3 blue29 DrawImageScaled 档位（归 blue29 权威）、blue31 五项确认（归 blue31 权威）。
6. **重跑纪律**（R2）：层内全部条目修完 → S0 重入 → 该层出口 → 全量一次（原则 #102 判据）；禁止改一个跑一次。
7. **回写**：完成率回写本文件 §8A；证据写 `docs/log/`；标签按 #105 带口径。

---

## §8 追踪表

### 8A. BLUE32 主追踪（螺旋条目完成度，随执行轮回写）

| 层 | 条目 | 状态 | 完成判据落点 |
|---|---|---|---|
| S0 | B32-S0-01…07 | `[x]` | §5 S0 出口；`freebsd + desktop` 为 `SKIP(host-limited)`（无 GTK 交叉 sysroot） |
| S1 | B32-S1-01…05 | `[x]` | S1-01 基线全绿；S1-02：webview/maps/CLI/icons/font/mobile/diff_viewer/dependency_editor 已补，**kanban 10 个实现文件各加内联行为测试（+13，suites 1413 passed / 0 failed）**，`src/api` 以模块文档明示 14 个集成目标托底（`check_control_has_tests` PASS）；S1-03 薄弱模块加固；S1-04 proptest 扩展；S1-05 保留并接线 |
| S2 | B32-S2-01…06 | `[x]` | S2-01 五要素门禁（0 控件低于 3 要素）；S2-02 六控件五要素；S2-03/S2-04/S2-06 覆盖；S2-05 按 S4-05 裁定由「位图金样入库」改为 `widget::snapshot` 1x/2x 不变量矩阵（首圈 6 控件，已落地） |
| S3 | B32-S3-01…11 | `[x]` | S3-01（Tab/Shift+Tab + 禁用跳过 + ClickFocus + 多窗口 + 238 控件矩阵）；S3-02（Esc 栈，修复 modal id 空间）；S3-03（嵌套滚动，五类列表 claim + ScrollArea 方向）；S3-04（子约束谓词 + 全表校验，修复两条错误约束）；S3-05（tab 逐页 setter 真达模型）；S3-06（Binding→View diff→apply→活控件 + 回写 + `user_input`）；S3-07（菜单/工具栏/菜单栏/快捷键 → registry → 回调 8 测；修复 live cell 缺 `visible_changed` 与四处 refresh 读陈旧 label）；S3-08（五弹层 visible≠closed）；S3-09 托底测试；S3-10（profile×行为矩阵 231 行 + 门禁；修复 registry-less 档名字表残缺、`color_history` 跨档引用、5 处测试 cfg）；S3-11（save_state 定案：先声明者胜 + `duplicate_save_state_keys` 显式 API + 改名迁移测试） |
| S4 | B32-S4-01…07 | `[x]` | S4-01：全 231 控件双模式扫描 + 反向注入；S4-02：四门禁复验，修复 `Calendar.selected_date` 墙钟默认值导致的 schema 夜间轮转；S4-03：JSON 端到端 6 测（活树几何 × 像素 × SVG + 四条可操作错误路径），三入口共用 `parse_json_value`；S4-04：rwui 全套复验 + 5 profile 产物实编译测试/门禁/反向注入；S4-05：快照三层裁定回写（SVG 主基线 / 像素不变量层不存金样 / 栅格普查），F-22 写入两测试文档头；S4-06：4 预设×双外观 fixture 门禁 + 预设完整性测 + 跨淡小步收敛测 + accent 注入复验；S4-07：CSS 级联可测契约草案入 § 附录 A |
| S5 | B32-S5-01…08 | `[x]` | S5-01 双轨裁决落盘；S5-02 50 控件全链点击矩阵；S5-03 键盘/文本端到端 7 测（编辑器用例补 `code-editor` 逐测 gate，使 device 档 `--all-targets` 可编译）；S5-04 手势合成器 + 两个手搓探针改写；S5-05 IME 矩阵 8 测（修复 F27 组合串残留；两编辑器用例补逐测 gate）；S5-06 resize→布局→重绘 1 测（修复新发现：custom 后端缺 `pop_widget_trigger_event_for`，trigger drain 静默失效）；S5-07 DnD 契约 3 测（更正 F-16 前提，11 后端普查入 §8B）；S5-08 同步泵去 gate + 队列归属守卫 + 3 测，六档 `--all-targets` 编译 |
| S6 | B32-S6-01…07 | `[x]` | S6-01 headless UAT 通道 + 首个表单旅程；S6-02 F-20 线程约束 + 具名 ForcesCpu census 回归 + present 矩阵（macOS RUN PASS，余 SKIP 具名）；S6-03 profiles/platform_impl/target 三矩阵绿（15/15；修复 `no-declarative-view` 引用、jni 0.22 未迁移、zbus 5.19 漂移）；S6-04 10 个 wasm-bindgen-test 本地 node 实跑 10/0；S6-05 CI 已落地（mini/embedded、coverage `--all-targets`、suites 矩阵、wasm node job）；S6-06 §8B-1 三档清单；S6-07 FFI/binding 三门禁绿 |
| S7 | B32-S7-01…11 | `[x]` | S7-01…10 全部有绿证据（五旅程、243×双外观、10 家族 hover、帧预算基线、a11y 树、双语言）；S7-11 坏 blob 2 测 + 错误消息严格扫描 **0 / 751**（修复扫描器漏检后），ratchet 基线归零 |
| S8 | B32-S8-01…07 | `[x]` | S8-01 schema `--check` 零漂移；S8-02 designer 61 + CLI 51 测；S8-03 26 测；S8-04 错误消息 **0 / 751** + ratchet 基线 0；S8-05 10 测；S8-06 `check_public_api_mechanism_words.sh` 47/47 allowlisted（12 条 `TODO(debt)` 具名，双向注入红→绿）；S8-07 changelog/cookbook/codemap 绿 |
| 发现修复 | F-01…F-40 | `[x]` | 全部映射：F-01→S5-01；F-02/F-19/F-22→S2-05/S4-05；F-03/04→S7-09；F-05/12/36→S3-01/02；F-06→别名/名称解析 26 测；F-07→S8-06；F-08→S3-10；F-09→S3-08；F-10→S3-11；F-11/13→S4-01 全量扫描 + codemap；F-14→S5-01；F-15→S5-08；F-16→S5-07；F-17/18/24→SKIP(host-limited) 具名；F-20→S6-02；F-21→S6-01 边界；F-23→S5-06；F-25→S1-02 `src/api` 注释；F-26→S2-04；F-27→S1 kanban 内联；F-28/29/31/33/34→S1；F-30→已实现（rust2json + CSS 级联）；F-32/39→S6-05 CI 已落地；F-35→S3-09；F-37→S5-03；F-38→S7；F-40→S7-08 |
| 文档口径 | §3.2 矛盾 1–7 修订 | `[x]` | #1/#4 已因 README 重写而不适用；#2 `blue28.md` 头注、#3 `issue-20261115.md` §9.5、#5 `FUTURE.md` ITEM 5、#6 `blue29.md` B29.12、#7 `steps.md` 头注均已修订；`check_plan_archive_has_index` 等复跑通过 |

> **2026-12-03 执行轮 1**：证据与未完成清单见 `docs/log/log-20261203-1.md`。全量验证在最后一次代码改动后只跑一次：
> desktop `10,880 passed / 0 failed`；mini `2,964`、embedded `3,176`；wasm × 5 profile 全绿；suites 逐组与 CLI/mobile/icons/font 全绿。
> S0 修复了 wasm+mini 编译断裂、清单冗余依赖告警与 bench 在 stripped profile 下的编译断裂。
> **未完成项**（S2–S8 的矩阵/旅程、S1-02 的结构拆分、S8-06 的 gate、§3.2 文档修订）不计入闭合数。

> **2026-12-07 闭合**：§8A 全部 `[x]`。最终验证见 `docs/log/log-20261203-1.md` §37：main `11,143 / 0 / 26`（`desktop` 经 `wgpu → gpu` 含 GPU 测）、suites `1,413 / 0`、CLI `81 / 0`、wasm `10/0`（整轮 `43/0/16`）、六档编译、Windows all-targets、Harmony 6/6、全部门禁绿；host-limited 运行期项按 §8B / §8B-1 具名入账，F-30 已由本轮实现。

> **整个 Plan 全部做完的判定**：§8A 全部 `[x]` 且 §8B 各来源条目在其权威文档内按其自身口径闭环；
> 真机/策略受限项以 `SKIP(host-limited)` / 具名暂缓入账，不计入闭合数。

### 8B. 既有计划剩余条目 → BLUE32 落点映射（权威原文仍在来源文档）

| 来源条目 | 内容 | 归类 | BLUE32 落点 |
|---|---|---|---|
| blue28 B28.25 | 桌面应用外壳集成 | P3 具名暂缓 | 不落点（维持暂缓）；若解冻 → S6-06 |
| blue28 B28.28 | 电源/热提示 | P3 具名暂缓 | 不落点（维持暂缓） |
| blue28 B28.13 行内 | Android/iOS/Wayland a11y 桥 | 宿主受限 | S7-09 真机档（SKIP 分账） |
| blue28 B28.18 行内 | Android/Harmony 真机证据 | 宿主受限 | S6-06 三档清单 |
| blue29 B29.10 | Smooth 上线前置（ForcesCpu 收口） | 代码面+按需 | S6-02 census 门禁保持；桥接按需 |
| blue29 B29.12 | 三平台画布接线 | 宿主受限为主 | S6-02/S6-06 |
| blue29 B29.12 vsync | 勾选框回填（实质近闭合） | 文档修订 | §8A 文档口径行 |
| blue29 B29.13 | Android 实跑 | 宿主受限 | S6-06 |
| blue29 B29.15 | present_bench 三路计时 | 依赖链 | S6-02 之后按需 |
| blue29 §7.12 | DrawImageScaled 档位裁定 | 待裁定（blue29 权威） | S6-02 回归保护其结论 |
| blue31 §1 P1/P2 | Editor 内核抽取 + 门面化 | 计划中 | S2-06 行为基线 = 其验收输入 |
| blue31 §1 plugin 暂缓 | EditorPlugin/Decoration/BlockRenderer | 暂缓（待消费者） | 不落点 |
| blue31 §1 P5 余项 | 全量验证收尾 | 计划中 | S0 全量一次即覆盖其口径 |
| blue31 §2 P1 CSS | rwui CSS 静态级联 | **已实现（blue32 4.5.0）** | 支持的 selector/declaration 子集 + `RWCLI-006` 缺口报告；见 `crates/rust-widgets-cli/src/css.rs` |
| blue31 §2 P2–P6 | 选择器纯函数/主题/rust2json/roundtrip/CI | rust2json **已实现**；其余仍计划 | `rwui rust2json` + 5 测；roundtrip 由 `rust2json_test` 覆盖 |
| blue31 五项确认 | regenerate_into 互斥等 | 待裁定（blue31 权威） | 不代裁定 |
| FUTURE ITEM 0 | 编译期路由闭包 | 策略/按需 | S6-03 现有路由门禁保护 |
| FUTURE ITEM 1 | Linux 非 GTK 对等 | 策略待定 | S6-06 三档清单登记 |
| FUTURE ITEM 2 | Harmony 原生集成 | 宿主受限 | S6-06 |
| FUTURE ITEM 5 | objc2 run() 毕业 | 宿主存疑+代码面 | 复验后改写阻塞原因（§8A 文档口径行） |
| FUTURE ITEM 7 | 宿主不可见测试（≈58 个） | 宿主受限+重构 | S1-02 的逐模块判定范式可复用 |
| steps Phase 7 ×12 | a11y/i18n/高级特性（陈旧） | 陈旧参考 | §8A 文档口径行（回填或标注已被覆盖） |
| F-16 / S5-07 后端普查 | `Platform::inject_drop_event` 覆写矩阵 | 已复验（推翻上轮“仅 macOS”） | **覆写（11）**：macOS（手写，先校验目标存在）、Windows（手写，仅 `target_os="windows"` 生效，其余 `false`）、macos_objc2 / harmony / android `AndroidPlatform` / android `AndroidMobilePlatform` / ios / wasm / redox `OrbitalPlatform` / stub / wayland（均经 `impl_platform_state_properties!` → `BackendState::inject_drop_event`）。**未覆写（1）**：`LinuxPlatform`，用 trait 默认恒 `false`。契约两半由 `tests/dnd_contract_test.rs`（StubPlatform）钉住 |

---

### 8B-1 真机/模拟器三档清单（B32-S6-06）

| 档 | 平台 / 能力 | 当前证据 | 阻塞（具名） |
|---|---|---|---|
| Tier A（CI 可跑） | host 5 profiles 编译 + 具名测试 | `check_profiles.sh` 全绿；`check_profile_target_matrix.sh` host cells | — |
| Tier A | 跨目标编译（windows / linux-gnu / ios / android / ohos / wasm） | 10 cross cells RUN / 0 SKIP | 需 rustup target 已安装 |
| Tier A | wasm 运行时 | `wasm-pack test --node --no-default-features --features wasm`：43 passed / 0 failed / 16 ignored | — |
| Tier A | headless UAT（stub 平台） | `tests/uat_headless_test.rs` | — |
| Tier A | macOS present（Default/Exact/Smooth） | `check_present_matrix.sh`：macOS RUN PASS；objc2 SKIP(host-limited)（窗口被合成器遮挡/无合成桌面） | 需合成桌面会话 |
| Tier B（需模拟器 / 合成器） | Android emulator e2e | `adb devices` 探测；无设备 → SKIP | 需 emulator + SDK 镜像 |
| Tier B | iOS Simulator | 需 `xcrun simctl` | 需 Xcode + Simulator runtime |
| Tier B | Harmony emulator | `hdc list targets` 空 → SKIP | 需 DevEco / 设备 |
| Tier B | Wayland 合成器 / GTK 主线程 | 交叉编译已过（linux-gnu cell） | 运行需 weston / Xvfb |
| Tier C（需实机） | Win32 键盘、AppKit modal、Redox/Orbital | 仅编译或静态门禁 | 需对应真机 |
| Tier C | GPU present（Windows/Linux 真适配器） | `check_present_matrix.sh` 具名排除 | 需真 GPU + 窗口系统 |
| Tier C | a11y 平台桥（NSAccessibility / UIAutomation / AT-SPI） | `src/platform/accessibility/` 静态门禁 + 类型单测 | 需真机无障碍总线 |

---

## §9 收敛声明与后续轮次规则

1. **扫描收敛**：第 1 轮 5 路并行 + 第 2 轮定点核扫后，无新的未证实发现；§2.2 的 40 条登记簿即本轮全部产出，无一悬空（每条已映射 §5 条目或 §8B）。
2. **重启扫描的触发条件**：① 新增/重构 `src/` 或 `crates/` 超过 500 行；② 新增活跃计划文档；③ 任何门禁变红且根因不在既有登记簿；④ 用户指令。
3. **不提前结束**：§8A 全部勾选前，任务不视为完成；任何条目不得未经用户明示跳过（用户规则 6）。
4. **本轮零改动声明**：本文件是本轮唯一新增物；`src/`、`crates/`、`tests/`、`tools/`、其它 `docs/` 均未修改。

---

## 附录 A — rwui CSS 静态级联：可测行为契约草案（B32-S4-07）

**状态**：草案（不转绿）。当前实现只满足 §A.1 的「未应用即报告」一半；§A.2 的断言是 CSS 阶段
（blue31 §2.4 P1）的验收面，实现后逐条转绿。本附录是唯一契约来源：测试必须照此编写，代码必须照此实现。

### A.1 现状（已实现、已测）

| 事实 | 落点 | 证据 |
|---|---|---|
| bundle 里有样式表（`theme.css` / `rwui.json.stylesheets` / `--css`）时，`check` 与 `json2rust` 各输出**每表一条** `RWCLI-006`，默认 `Warning`，`--strict` 升为 `Error`（exit 1） | `crates/rust-widgets-cli/src/forward.rs::stylesheet_gap` | `crates/rust-widgets-cli/tests/cli_check_test.rs::an_unapplied_stylesheet_is_a_gap_and_strict_promotes_it` |
| 无样式表时产物不变（回归基线） | 同上（未进入 gap 分支） | `cli_check_test.rs` 既有全套 |

### A.2 契约（「有样式表时应用成功」的可测定义）

对一份 `(ui.json, theme.css)` bundle，记 **C** 为 CSS 声明 `(selector, field, value)` 的集合：

1. **载体存在即应用**：若 C 中某项的 `field` 是该 selector 命中的控件**已发布的可写属性**（capability schema
   里 `writable: true` 且 `write_property` 接受该值），则生成的产物必须携带该值——默认模板对属性赋值，
   stripped 模板对其构造器参数或赋值，二者均可被 A.2 的测试观察到；此时该表**不得**产生 RWCLI-006。
2. **级联顺序**：同一 `(selector, field)` 在文档 JSON 与 CSS 同时声明时，**文档显式键胜出**（文档是用户
   的设计意图，CSS 是主题层）。反序即为级联缺陷。
3. **无载体即报告，且可定位**：`field` 没有任何控件属性载体时，RWCLI-006 必须点名 **选择器**与**字段**，
   `--strict` 下 exit 1；不得静默丢弃、也不得把整张表当作"未应用"（当前实现会把整表报为 gap，这是
   契约允许的过渡行为，但一旦有载体存在就必须逐项判定）。
4. **无样式表 = 字节不变**：同一文档在有/无样式表两种输入下，若 C 为空，生成产物必须字节相同。
5. **报告是稳定的**：同一输入两次运行的诊断序列（码/文件/行列/节点路径）完全一致（NDJSON 契约）。

### A.3 契约测试草案（实现后转绿，放入 `crates/rust-widgets-cli/tests/`）

```rust
// css_cascade_contract_test.rs（草案）
#[test]
fn a_css_value_with_a_carrier_reaches_the_generated_output() {
    // ui.json: window + button id="ok"（不声明 background）
    // theme.css: `button { background-color: #ff0000; }`
    // 期望：json2rust 产物含该颜色；check 的 stderr 不含 RWCLI-006；--strict exit 0
}

#[test]
fn the_document_wins_over_the_stylesheet_for_the_same_field() {
    // ui.json: button.background = "#00ff00"
    // theme.css: `button { background-color: #ff0000; }`
    // 期望：产物携带 #00ff00；不含 #ff0000
}

#[test]
fn a_field_without_a_carrier_is_reported_with_its_selector_and_name() {
    // theme.css: `button { font-kerning-weird: 1; }`（无载体）
    // 期望：RWCLI-006 文案同时包含 "button" 与 "font-kerning-weird"；--strict exit 1
}

#[test]
fn an_empty_cascade_keeps_the_generated_bytes() {
    // 无 theme.css 与 theme.css 只含注释：两次 json2rust 产物逐字节相同
}

#[test]
fn the_diagnostic_sequence_is_stable_across_runs() {
    // 同一 bundle 连续两次 check --json：stdout 的 NDJSON 逐字节相同
}
```

### A.4 为什么契约先于实现

`RWCLI-006` 现在的语义是「有表即 gap」，而契约要求它变成「逐项判定」：两者对同一输入可以给出不同的
退出码。先把测试写成契约的形状，CSS 阶段实现时才有唯一判据可对齐——这与 §4 的「先证据后改动」同一口径。
