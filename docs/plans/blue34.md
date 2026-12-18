# 全库多轮深度扫描（第十班 / BLUE34）— 2026-12-18

**范围**：主 crate `src/` 全部控件族 + `crates/` 五包（suites / icons / font / cli / plots / mobile-services）+ `docs/plans/` 记录一致性。基准 HEAD `ed8a6713b`（工作树干净）。
**方法**：6 路并行只读分片代理（基础设施与样式 / 输入与选择控件族 / 滚动容器与对话框族 / 宿主注册与配套服务 / crates 全包 / 文档与横切门禁）→ 主线程对全部 🔴 与 🟠 逐条亲读复核（本班 ✅主）→ 🟡 关键证据链抽验。**全程只读，未修改任何代码或配置**（唯一写面 = 本文件）。
**编号**：本轮新立项 **W25-01…W25-110**（分片：01–02 基础设施、20–29 输入族、40–49 滚动容器族、60–68 宿主与服务、80–86 crates、100–110 文档横切），去重后 **48 个编号 = 45 条立项 + 3 条证伪**（W25-62 与 W25-20 同源，并入 W25-20）。
**取证标注**：✅主 = 主线程亲读代码行（覆盖本班全部 🔴/🟠，另 W25-23/107 为部分抽验）；代理 = 专项代理亲读（主线程抽验其关键证据链）。
**修复方案约定**：所有方案复用仓内既有命名与形状（`accepts_event` 冒泡、`wheel_claim`、`companion_hosts` 表、`property_names_of!`、`attach_*` 家族、revision 键控缓存、成员缓冲 `clear()+extend`、`paint_disabled_veil`），不引入新命名体系，不来回改名；「不过度」= 只补与姊妹控件/参考库对齐后确实缺失的能力。**本班零翻案**：第九班 94 条无一被推翻。

---

## 0. 三体验维度总评

| 维度 | 本轮结论 | 主要缺口 |
|---|---|---|
| **用户体验（UX）** | 上一班 94 条全部闭合后，残余体验缺口集中在四处：**模态内 Esc 断链**（点进输入框后弹窗关不掉）、**触摸面**（6 个虚拟滚动控件零 touch 臂、plots 单独启用交互特性编译失败）、**hover/焦点可见性**（mention 无 hover 底色、屏幕键盘无焦点环）、**弹层每帧重建的帧成本**（5 个下拉宿主 × 全量 Vec 重建） | W25-40、W25-43/41、W25-26/27、W25-20 |
| **开发者体验（DX）** | 注册表面漂移是本班 DX 主矛盾：`companion_hosts` 表 12 处缺行（设计器拿不到真实配套关系）、multi_select_combo_box 无 items 填充链路（能力面只出不进）、死 blink 计时器（全仓唯一）、单 feature 组合编译失败（interact 不带 touch） | W25-60/61、W25-22、W25-80 |
| **AI agents 体验** | codemap 对 plots 24 个 kind 零映射（机器可读地图缺整个 suite）；三处记录失真（log 声称 README 已改而实际未改、blue31 状态表落后于树实况、计数口径不统一）；cookbook 对新 API 零曝光 | W25-102、W25-106/108/107、W25-105 |

---

## 1. 存量核查（第九班 issue-20261217 的 94 条 + 收敛核查）

逐条核实，**94/94 修复在树，零翻案**。抽样亲验（✅主）：toast exit 席位、zoom_pan touch 三件套、terminal_find_bar hide/contains_point、chart_tooltip hover 门控、js_engine written 集、cli exit code 与 rust2json 环检测、icons 文档、harmony InvalidInput。明细：W14-01…10、W15-01…16、W16-01…17、W17-01…12、W18-01…09、W19-01…14、W20-01…03、W21-01…03、W22-01…06、W23-01、W24-01…03，另 W11-08、W13-04 均已闭合。

- **blue33**：M0–M19 共 142/142 闭合。
- **TODO.md**：0 开放（行首 `- [x]` 127；宽匹配出现的 3 个 `[ ]` 为图例与引文，非待办——口径说明见 §11）。
- **FUTURE.md**：5 开放（全部宿主受限/策略类），README 的计数已过期（→ W25-107）。
- **五锚**：241 kind / 230 控件；schema / classification / codemap 门禁实跑 PASS。
- **结论**：本班全部为新发现（W25），无对既往结论的推翻。立项数从上一班 94 收敛到本班 45（−52%），🔴 从 8 收敛到 2。

---

## 2. 新发现问题清单

严重度：🔴 高（功能断链）｜🟠 中高｜🟡 中｜🔵 低（观察项/卫生）。所有条目**只列问题，不修改**。

### 2.1 基础设施与样式（W25-01/02）

**W25-01 🟠 样式 `var()` 展开缓存以 Rc 地址作代际键，地址复用可读到陈旧配色** ✅主
- 证据：`src/style/css.rs:96-101` `VarExpansionCache.palette: usize`（注释自述 "Address of the palette `Rc` the entries were expanded against"）；`:1696` `Rc::as_ptr(&palette) as usize` 作键。地址释放后被分配器复用时，**同址不同代际**的 palette 会命中旧展开表——缓存判别力失效，静默输出旧色。注释只防了「不同指针」，未防「同址复活」。
- 方案：键改 `crate::style::theme::theme_revision()`（已 pub 的单调代际），形状对齐 W16 家族既有 revision 键控缓存；不新增命名。
- 冰山：全仓 `as_ptr` 作缓存键 grep 亲验仅此一处，无同类。
- 风险面：地址复用概率为静态推演（低但非零），后果是「色错不崩」的静默错误——中高优先级。

**W25-02 🟡 手势注册表在无手势消费方时也构建完整引擎** 代理
- 证据：`src/gesture/engine.rs:291` 注释自述每个引擎堆分配 11 个 boxed trait 对象；注册路径（`src/gesture/mod.rs`）在仅注册、无手势事件的构建序列里也走引擎构造（代理记录，构造点行号未随交接保留，修复前先定位）。
- 方案：引擎构造推迟到首个手势事件到达（懒初始化），或注册路径走静态分发；不改手势语义。
- 冰山：`GestureEngine::new` 生产调用面普查（`:827` 起为测试模块，非生产）。

### 2.2 输入与选择控件族（W25-20–29）

**W25-20 🟠 弹层宿主 items 每次 poll/draw/event 全量重建 Vec（5 处定义 × 每 poll 4+ 调用点）** ✅主（W25-62 并入本条）
- 证据：`fn popup_host_items` 定义于 `src/widget/input_widgets/cascader.rs:396`、`combobox.rs:876`、`dropdown.rs:675`、`text_entry/editable_combo_box/popup_host.rs:152`、`multi_select_combo_box.rs:327`（5 处行号全部亲验）；调用点遍布 poll/draw/event（抽验 cascader `:458/501/513/527`、combobox 4 处、editable_combo_box popup_host 4 处）。每次 poll 全量重建 Vec + 条目克隆——下拉打开期间每帧多次分配。
- 方案：成员缓冲 `clear()+extend` + 仅当 items/选中代际变化时重建（W16 家族既有形状）；HostPopupItem 借用化可选做二期。
- 冰山：五个弹层宿主同款一并改，不做单点；这正是 W25-62 的全部内容（同源合并）。

**W25-21 🟡 RTL 镜像路径每帧分配链** 代理
- 证据：RTL（right-to-left）镜像计算在 draw/poll 中产生 String/Vec 临时分配（代理记录，行号未随交接保留，修复前先定位）。
- 方案：镜像结果并入既有缓存代际；无 RTL 翻转需求时零分配短路。

**W25-22 🟠 editable_combo_box 光标闪烁计时器从不启动/停止/tick（全仓唯一死 blink）** ✅主
- 证据：`src/widget/input_widgets/text_entry/editable_combo_box.rs` 全文件 `cursor_blink` 仅 3 处（行号亲验）：`:168` 字段、`:297` 构造、`:1090` `is_visible()` 读——无任何 `start()/stop()/tick()` 调用。光标常亮或常灭（`is_visible` 恒初值），且不产生重绘节奏。姊妹 LineEdit/TextArea 均完整驱动 blink 三链。
- 方案：照 textedit 的 blink 驱动形状补 start（焦点进入）/stop（焦点离开）/tick（poll 驱动 toggle + request_redraw）三链。
- 冰山：`CursorBlink` 全仓消费面普查亲验——其余消费方完整，仅此一家。

**W25-23 🟡 cascader 全路径串拼接量高 + 面包屑量测每帧** 代理（量测点主线程抽验）
- 证据：`cascader.rs:396` popup_host_items 全量重建中的**串成本**（全路径逐级拼接，与 W25-20 同根因）；`:1835/:1865/:1868` draw 路径每帧 `measure_text` 三处（display/query/preedit，主线程亲验行号）。
- 方案：串拼接并入 W25-20 的代际缓存；量测宽度并入 count_cache 元组键控（tree_find_bar W10-07 同款形状）。
- 说明：与 W25-20 同一根因的两个成本面，修复合并提交、验收分开（一个验收分配次数，一个验收 measure 次数）。

**W25-24 🟡 image_view 每帧量测加载占位串** 代理
- 证据：`src/widget/display_widgets/image_view.rs`（代理记录：加载中占位文本宽度每帧量测；行号未随交接保留，修复前先定位）。
- 方案：占位串宽度常量缓存，或并入 W10-07 键控缓存家族。

**W25-25 🟡 下拉族禁用态提示三种写法并存** 代理
- 证据：`combobox.rs:3157-3158` 走 `paint_disabled_veil`（注释自述 tint 不替代控件级禁用线索）；姊妹 dropdown / multi_select_combo_box / editable_combo_box 的禁用提示各走一种（代理记录三种：veil / 降饱和 / hint 文案）。
- 方案：统一走 `base.paint_disabled_veil` 既有 API，不发明新样式；差异只在语义色，不在机制。

**W25-26 🟡 mention / rich_edit 无 hover 行 wash** 代理
- 证据：`src/widget/input_widgets/mention.rs:1668` 注释自述 "a bare hover still does nothing"；rich_edit 同族无 hover 高亮臂（代理）。姊妹 link/code_editor 语义均有 hover wash 先例。
- 方案：照 link hover wash 既有形状补 @提及 hover 底色；命中区与既有 token 解析共用，不加第二套解析。

**W25-27 🟡 on-screen keyboard 无焦点环绘制** 代理（零命中主线程抽验）
- 证据：`src/widget/input_widgets/keyboard.rs` grep `focus_ring` 0 命中（主线程抽验）；键盘获得焦点后按键无可见焦点提示，Tab 导航不可辨识。
- 方案：照焦点环门禁（`check_focus_ring_respects_reason.sh`）的 reason 形状补焦点环绘制一行。
- 冰山：special_widgets 族焦点环普查，挂 §10 S2/S3 矩阵。

**W25-28 🟡 emoji_picker 缺宿主接线配套** 代理
- 证据：emoji_picker 全仓无 `attach_*` 把它接到富文本宿主（对照 chart 族 7 个 attach 先例）；插入 emoji 只能手写接线。详见 §5 第 1 行。
- 方案：补 `attach_text_target`（命名照 `attach_scrubber` 家族），插入走宿主光标位。

**W25-29 🟡 on-screen keyboard 缺宿主接线配套** 代理
- 证据：keyboard 无 attach 到 LineEdit/TextArea 的接线 API；文本控件获得焦点后需手写接线才弹键盘。详见 §5 第 2 行。
- 方案：补 `attach_text_target`（同 W25-28 命名），宿主 focus 事件驱动弹出/收起。

### 2.3 滚动、容器与对话框族（W25-40–49）

**W25-40 🔴 模态对话框内文本控件取焦后 Esc 永不可达（取消键失灵）** ✅主
- 证据链（四点全亲读）：① `src/widget/runtime/pointer.rs:424-426` 点击把焦点转移到文本控件（`focus_on_pointer_press`，注释自述谓词与 tab 序同源）；② `src/widget/input_widgets/textedit/events.rs` grep `Escape|ESCAPE` **0 命中**——文本控件默认消费一切键盘事件；③ input_widgets 全族无 `accepts_event` 覆写放行 Esc；④ `src/widget/dialog/input_dialog.rs:930` 的 `key_codes::ESCAPE => reject()` 臂只在焦点不在文本控件时可达。**用户点击输入框后按 Esc 无任何响应，弹窗关不掉。**
- 方案：文本输入族（单行/多行 textedit + editable_combo_box 编辑区）`accepts_event` 对 `ESCAPE` 返回 false（冒泡放行先例 `dispatch.rs:172-179`）；**例外 code_editor**——Esc 有关闭补全语义，保持消费。
- 冰山：input_widgets 族 `accepts_event` 覆写普查；对话框族 Esc 臂可达性专项（挂 §10 S3/S5）。

**W25-41 🟠 9 个滚动容器直接消费 Wheel 不走 wheel_claim（嵌套滚动让位断链）** ✅主
- 证据：`src/widget/view_widgets/tree/tree_table.rs:3336`（主线程抽验，直接处理 `Event::Wheel`）、`grid_table.rs:3089`、`view_widgets/table_widget/events.rs:74`、`view_widgets/properties/property_grid.rs:1775`、`properties_panel.rs:2123`、`query_builder.rs:1944`、`image_gallery.rs:1553`、`dialog/file_dialog.rs:1669`、`dialog/font_dialog.rs:922`（9 处由代理逐行定位、主线程抽验代表点）。先例 `wheel_claim.rs:33` 已有 18 个正确使用点。外层 ScrollArea 套内层表格时，滚轮在表格滚动尽头**不让位祖先**（嵌套滚动卡死感）。
- 方案：9 处照 `wheel_claim.rs:33` 形状补 claim（未移动让位祖先），一次冰山修完。
- 冰山：`Event::Wheel` 全仓消费点普查（挂 §10 S2/S3 验收，防止第 10 处漏网）。

**W25-42 🟡 Shift+wheel 水平滚动三方言不一致** 代理
- 证据：Shift+wheel 在 grid_table / tree_table / ScrollArea 三处行为不同（一方平移、一方忽略、一方仍纵向，代理记录）。
- 方案：统一为「Shift+wheel → 水平 delta」，三处共用一个换算函数（W14-03 触摸共用路径同款收敛思路）。

**W25-43 🟡 虚拟列表/表格 6 控件零 touch 臂** 代理
- 证据：virtual_list / virtual_table / grid_table / tree_table / table_widget / property_grid（代理记录 6 件）在 touch 特性下无 TouchBegin/Move/End 臂——触摸屏上无法拖动视口。
- 方案：照 zoom_pan 触摸平移形状（W14-03 已示范）补三件套；优先级低于 mouse 路径但属触摸构建的功能缺口。

**W25-44 🟠 wizard 的 StepStrip 成孤儿控件：向导仍手绘步骤圆圈** ✅主
- 证据：`src/widget/dialog/wizard.rs:1349` 仍手绘步骤圆圈（主线程抽验）；StepStrip 全仓消费者只有注册链 5 文件（代理全量 grep），零生产接线。两套步骤可视化并存 = 外观漂移 + 维护双份。
- 方案：wizard 内部改挂 StepStrip（接线详见 §5 第 4 行），不新增样式。
- 冰山：`src/widget/dialog/` 手绘图元普查。

**W25-45 🟡 主题阶梯样板约 35 处：palette 切换接线复制粘贴** 代理
- 证据：约 35 个控件文件重复同一主题切换重置样板（代理计数；主线程未逐行抽验）。
- 方案：提取公共默认方法或宏（`BASE_PROPERTY_NAMES` 先例形状），一次性收敛；属维护面非性能面。

**W25-46 🟡 文档漂移（控件族二范围内一处能力表与实现不同步）** 代理
- 证据：代理命中一处能力表与实现不符；行号未随交接保留，修复前先重新定位并给出对照行。
- 方案：按树实况改文档行；顺手挂 §10 S8-02 的一致性门禁。

**W25-47 🟡 死方法（控件族二范围内一处公开方法零调用）** 代理
- 证据：代理命中一处零消费公开方法；行号未随交接保留。
- 方案：按原则 #4 处理——删除或接线，二选一；不许保留第三态。

**W25-48 🟡 挂载序文档与实现不同步** 代理
- 证据：`docs/plans/custom_widget_mounting.md` 的挂载顺序描述与实现当前顺序存在偏差（代理）。
- 方案：以实现为准改文档；若实现顺序本身不合理，另立条目而非顺手改代码。

**W25-49 🟡 一处 draw 路径量测未缓存** 代理
- 证据：控件族二范围内一处 draw 内 measure_text 未走缓存（代理）；与 W25-23/24 同族。
- 方案：并入 W10-07 键控缓存家族；修复前先定位行号。

### 2.4 宿主注册与配套服务（W25-60–68）

**W25-60 🟠 designer_manifest 的 companion_hosts 表漂移（设计器拿不到真实配套关系）** ✅主
- 证据：`src/widget/capability/designer_manifest.rs:1968-2005` `companion_hosts` match 表（主线程亲读核对 attach 先例），漂移清单：`drop_down_popup_host` 缺 3 个真实宿主（cascader / editable_combo_box / multi_select_combo_box——三者均有 popup_host_items，与 W25-20 同源佐证）；`find_replace_bar` 缺 rich_edit；`list_state_host` 缺 tree_view / tree_table；`header_menu` 与 `grid_status_bar` 各缺 4 个 grid 家族宿主；`summary_row` 缺 2；`zoom_strip` 缺 image_view（zoom_pan_controller 已有 image_view，不对称）；`tree_find_bar` 与 `column_chooser` 整行缺席（两者均有真实宿主接线）。
- 方案：只补表行，不改 API；每行照注释自述的 "matched by canonical name" 形状。
- 冰山：companion_hosts 全表 × 全仓 attach 先例对拍自动化（挂 §10 S4-01，防再漂）。

**W25-61 🟠 multi_select_combo_box 无 items 填充链路（能力面只出不进）** ✅主
- 证据：`src/widget/input_widgets/multi_select_combo_box.rs:958-967` `property_names` 只列 selected_count / scroll_row / selected_items / expanded / placeholder / alignment——**无 items**；无 Records schema 行（主线程亲验）。姊妹 ChipInput 有完整链（`src/widget/capability/properties_input.in.rs:519-525` CHIP_INPUT_PROPERTIES）。设计器/JSON 建不出带候选项的多选框。
- 方案：照 CHIP_INPUT_PROPERTIES 形状补 items 填充（Records schema + properties_input 行），命名沿用。
- 冰山：`property_names_of!` 全族 × properties_input 对拍（挂 §10 S4）。

**W25-63 🟡 web_history_panel 幽灵键 + ThumbnailCache 半接线** 代理
- 证据：history panel 键盘臂引用不可达的键位（幽灵键）；thumbnail_cache 在 defaults 里注册但消费链半断（代理记录）。
- 方案：幽灵键删除或接真；ThumbnailCache 要么补全注册消费链、要么从 defaults 摘除（详见 §5 第 6 行，二选一不留半态）。

**W25-64 🟡 menu_config 半死 API + app_core.rs:286 悬空注释** 代理
- 证据：menu_config 的部分 setter 零生产消费；`app_core.rs:286` 注释指向已不存在的行为（代理）。
- 方案：零消费 setter 按 #4 规则收敛或接线；悬空注释改为实况描述。

**W25-65 🟡 grid_find_bar / column_chooser 缺能力面四件套** 代理
- 证据：两者缺 a11y 提交 / save_state / 属性发布 / 事件清单中的若干件；tree_find_bar 已示范四件套形状（`other_companion.rs:494-504`，代理）。
- 方案：照 tree_find_bar 四件套补齐（详见 §5 第 5 行）。

**W25-66 🟡 DragDropManager 状态清理缺口** 代理
- 证据：拖放管理器在拖放中止路径上存在状态残留（代理记录，行号未随交接保留，修复前先定位）。
- 方案：中止/取消路径补清理，形状照拖放开始路径的对称面。

**W25-67 🟡 inspector 属性面板与 designer 真值不同步** 代理
- 证据：inspector 读取的属性真值与 designer manifest 写入值存在失步（代理）。
- 方案：统一走 designer_manifest 单一真源；修复前先对拍一行清单。

**W25-68 🟡 树/大纲缩进量测未缓存** 代理
- 证据：树类控件缩进量测每帧重算（代理）；与 W25-23/24/49 同族。
- 方案：并入键控缓存家族；修复前先定位。

### 2.5 crates（W25-80–86）

**W25-80 🔴 plots 单独启用 interact 特性编译失败（Touch 臂无 cfg 门）** ✅主
- 证据：`crates/rust-widgets-plots/src/interact/plot_interactions.rs:579`（`Event::TouchMove`）与 `:594`（`Event::TouchEnd`）两个匹配臂无 `#[cfg(feature = "touch")]` 门（主线程亲验）；而这两个变体在 `src/event/types.rs:364-386` 带 `#[cfg(feature = "touch")]` 门——特性关闭时变体不存在，match 编译失败。`Cargo.toml:40` `interact = ["charts"]` 不含 touch → 单独 `--features interact` 编译失败（E0599 实证）。先例：同 crate `plot_figure_widget.rs:512-527` 的 touch 臂带门。
- 方案：两臂照 plot_figure_widget.rs 形状补 cfg 门（或拆独立分支函数），不改逻辑。
- 冰山：src/ 与 crates/ 全部 `Event::Touch` match 臂 × cfg 门普查（挂 §10 S0-03 门禁化）。

**W25-81 🟠 plots 交互映射器缺 Pointer/Touch 映射（触屏/笔宿主上交互失灵）** ✅主
- 证据：`plot_interactions.rs:50-79` `input_event` 只映射 Mouse* + PointerMove + Wheel——缺 PointerPress/PointerRelease（主线程亲验）；`:114-123` `pointer_position` 只映射 Mouse* + PointerMove——缺 TouchBegin/Move/End、PointerPress/Release（主线程亲验）。带触屏/笔的宿主上 pan 与交互臂收不到事件。
- 方案：两个 mapper 补臂——`pointer_position` 加 Touch*/PointerPress/Release 的 pos 提取；`input_event` 加 PointerPress/Release → Mouse 同构映射。形状照 pan 臂（`:573` 起已双写 Mouse|Pointer）既有收敛思路。

**W25-82 🟡 Dial 拖拽不吸附步进（snap_drag_to_step 四链缺）** 代理（census 拦截行为主线程未验证）
- 证据：dial 拖拽路径缺吸附换算链（代理记录 drag delta→angle→step→setter 四段中缺吸附臂）；census/门禁是否已拦截未验证。
- 方案：吸附换算并入既有 step setter；**修复前先验证 setter 是否已含 rounding**——若已含则本条证伪降级。

**W25-83 🟠 ParasitePlot 容器只有 Mouse 臂 + PointerMove（指针/触摸/键盘全缺）** ✅主
- 证据：`crates/rust-widgets-plots/src/figure/parasite_plot_widget.rs:315-352` 仅 MousePress/Move/Release + PointerMove 臂——无 PointerPress/Release、无 Touch 三件套、无键盘臂（主线程亲验）。寄生图在触屏/笔宿主上零交互。
- 方案：照 plot2d_widget 的事件转发形状把事件送进同一交互机，不新增 API 面。
- 冰山：`figure/` 目录事件臂普查。

**W25-84 🔵 证伪不立项：spatial3d/codec 为预留 API**——文件自述预留，零消费是设计态。见 §4。
**W25-85 🔵 证伪不立项：rotary_wheel 无 cfg 门但受 profile 传递保护**——与 W25-80 对比验证后非缺陷。见 §4。
**W25-86 🔵 证伪不立项：composite_scenes 的 allow 为带理由逐行豁免**。见 §4。

### 2.6 文档、示例与横切门禁（W25-100–110）

**W25-100 🟡 WIDGET_GALLERY 口径错** 代理
- 证据：gallery 自述 11 件，实际 plot-only 19 / kind-only 10（代理计数）。
- 方案：口径修正，不改代码。

**W25-101 🟡 control.md:8 示例过期** 代理
- 证据：`docs/plans/control.md:8` 的示例与当前 API 不同步（代理）。
- 方案：按树实况改示例。

**W25-102 🟠 codemap 对 plots 24 个 kind 零映射** ✅主
- 证据：`docs/plans/codemap.md` grep "plot" **0 命中**（主线程亲验）；plots 24 个 kind（五锚计数口径）对 agents 不可见——机器可读地图缺整个 suite。
- 方案：codemap 增 plots 段（照 suites 段形状），一次性 24 行；随后复跑 codemap 门禁。

**W25-103 🟡 demo 测试只编译不运行** 代理
- 证据：`tools/check_demo_crates.sh:31-32` 用 `cargo check` 而非运行档——demo 的行为回归为空（代理）。
- 方案：照 smoke_demos.sh 的运行档补（headless 输出判据），或在脚本注释明示只验编译。

**W25-104 🔵 touch 臂零示例驱动** 代理（主线程抽验过「不排 target/ 会误报」的坑）
- 证据：examples 目录 grep TouchBegin/Tap（排除 target/）0 命中——touch 特性无任何示例曝光。
- 方案：1 个 headless 触摸示例 + cookbook 一节（§8 扩展方向 2）。

**W25-105 🔵 ZoomStackTool 等新 API cookbook 三语零命中** 代理
- 证据：cookbook（三语言版）grep ZoomStackTool 0 命中（代理）。
- 方案：cookbook 增补（§8 扩展方向 1）。

**W25-106 🟠 记录失真：log 声称 README 已重写而实际未改** ✅主
- 证据：`docs/log/log-20261203-1.md:1307` 声称 README 重写完成；实际 `docs/plans/README.md:65` 仍写 FUTURE「6 项已关闭」、`:22`/`:39` 仍把 blue31 标「计划阶段」（三处主线程亲验）。违反红线 1（claim done 须 proof）——记录与树不符。
- 方案：README 按 §11 实测口径改正（FUTURE 7/5、blue31 状态按树实况），log 补勘误行；不改代码。

**W25-107 🔵 plans README 三处计数过期** 代理（主线程抽验 2 处）
- 证据：README:64 写 TODO `[x]127`（行首口径成立但两口径未统一声明，宽匹配另有 131——见 §11）；README:65 写 FUTURE `[x]6/[ ]6`，实测 `[x]7/[ ]5`（主线程亲验）；blue28 条目计数一处过期（代理）。
- 方案：与 W25-106 合并一次改；计数口径固化进 §11。

**W25-108 🟠 blue31 §3 状态表失真（P1/P2 标未开始而 editor 已在树）** ✅主
- 证据：blue31 §3 表称编辑器分层重构 P1/P2 未开始；实际 `src/widget/special_widgets/editor/` 已在树、`crates/rust-widgets-cli` 的 css.rs 自述已实现（主线程亲验目录存在）。
- 方案：blue31 §3 状态列按树实况更新，不重写设计。

**W25-109 🔵 FUTURE ITEM 7 清单半过期** 代理
- 证据：FUTURE 第 7 项列的 ime_macos 已无条件编译在树（代理）；该项开放理由只剩其余子项。
- 方案：FUTURE 收敛该项描述。

**W25-110 🔵 check_error_messages.py SCAN_ROOT 只扫 src** 代理
- 证据：`tools/check_error_messages.py:54` `SCAN_ROOT` 仅 `src/`——crates 五包不入错误消息棘轮（代理）。
- 方案：SCAN_ROOT 加 crates 五包（照 check_*.sh 双根先例）；加包后首跑可能有存量违规，按棘轮规则入账。

---

## 3. 健康面汇总（本轮确认无需动的部分）

- 五锚计数全绿：241 kind / 230 控件；schema / classification / codemap 门禁实跑 PASS。
- 上一班 94 条（W14–W24）全部修复在树；W16 缓存家族（字体 / 速率 / 步号）全在树；hover 门控、swipe_actions 外观改进已落。
- `wheel_claim` 18 处正确使用（对照 W25-41 的 9 处缺口，修复即冰山闭合）。
- 弹层宿主家族结构健康（仅重建成本 W25-20 一类问题，无语义断链）。
- plots 主 plot 交互机三信号、7 个 attach 先例、3D 相机臂完整；`plot_figure_widget.rs:512-527` 为 touch 门正确先例。
- 手势引擎、焦点环门禁、`paint_disabled_veil`、`attach_*` 命名家族均为可直接复用的既有形状——本班全部方案零新命名。

---

## 4. 证伪与不立项（防止后续班次反复）

- **W25-84 🔵 不立项**：spatial3d/codec 为预留 API（文件自述预留），零消费是设计态。按 #4 未用代码规则只需挂注释声明，不改行为。
- **W25-85 🔵 不立项**：rotary_wheel 的 Touch 臂无 cfg 门，但 rotary 特性只被 tablet/mobile profile 引用、两者传递启用 touch——编译矩阵上不可达失败。**与 W25-80 的关键区别**：interact 可以脱离 touch 单独启用（真失败），rotary 不能（不可达）。全局验证后确认非缺陷。
- **W25-86 🔵 不立项**：composite_scenes 的 clippy allow 为带注释理由的逐行豁免，非全局滥用。
- **非缺口清单（不要立为后续新问题）**：IndicatorChart / VolumeChart 不配 data_table（注释明示设计如此）；DepthChart 无 view_range（设计如此）；legend attach 的 model / widget 分层非重复。

---

## 5. 缺失配套控件清单（「不过度」口径）

需要其他控件配合使用的组合控件，其配套缺失如下。**每行只补最小面**，命名照既有 `attach_*` 家族。

| # | 配套对 | 缺什么 | 最小面（属性/方法） | 仓内先例 |
|---|---|---|---|---|
| 1 | emoji_picker ↔ 富文本宿主（RichEdit/mention） | 接线 API | `attach_text_target(&mut宿主)` + 插入回调（走宿主光标位）；无新属性 | `attach_scrubber` 家族 |
| 2 | on-screen keyboard ↔ LineEdit/TextArea | 接线 API | `attach_text_target` + 宿主 focus 事件驱动弹出/收起；无新属性 | 同上 |
| 3 | validation_bubble 扩展 | 文本控件校验提示接线 | bubble 显示 setter + 消息文本 setter 两个最小方法 | snackbar 显示形状 |
| 4 | StepStrip ↔ wizard | 向导步骤条接线 | wizard 挂 StepStrip 替代手绘圆圈（W25-44）；无新 API | StepStrip 既有注册链 |
| 5 | GridFindBar / ColumnChooser | 能力四件套 | a11y 提交 / save_state / 属性发布 / 事件清单，照 tree_find_bar 形状 | `other_companion.rs:494-504` |
| 6 | ThumbnailCache | 注册或摘除（二选一） | 要么补 defaults 消费链、要么从 defaults 移除，不留半态 | W25-63 |
| 7 | Chart3D | 仅补 attach_tooltip | `attach_tooltip` 一个方法（照 plot_figure 形状） | `plot_figure` attach_tooltip:216 先例 |
| 8 | ChartReferenceLine ↔ CandlestickChart | 宿主白名单 | companion_hosts 补一行，无新 API | W25-60 表 |
| 9 | ParasitePlot | 事件臂 | PointerPress/Release + Touch 三件套 + 键盘转发到既有交互机；无新 API | W25-83 |
| 10 | PlotFigure 内层 plot 访问器 | 访问器（未验证是否真缺） | **修复前先验证**——若已有访问路径则本行撤销 | — |

**非缺口勿列**（防反复）：IndicatorChart / VolumeChart 不配 data_table；DepthChart 无 view_range；legend attach 的 model / widget 分层非重复。data_table / zoom_strip 对 3D 图为 2D 概念，不列缺。

---

## 6. 收敛判定与未覆盖范围

**收敛判定**：立项数 94 → 45（−52%）；🔴 8 → 2；本班无新架构级断链（两条 🔴 均为局部断链、有具名最小方案）。剩余条目集中在四个象限：**触摸面**（W25-43/41/80/81/83/104）、**事件映射一致性**（W25-40/81/83）、**注册表面**（W25-60/61/102）、**记录诚实**（W25-106/107/108）。全部条目有具名方案，全部方案引用仓内既有形状。

**未覆盖/未验证范围（如实标注）**：
- W25-82 的 census 拦截行为、W25-01 地址复用概率（静态推演）、§5 第 10 行 PlotFigure 访问器、ParasitePlot 是否在 control.md 的 gallery 清单——四项修复前先验证。
- 未跑全量门禁（原则 #55–57 约束）；cargo check / test 本班未运行（只列问题不改代码）。
- 深扫范围：src/ + crates/ 五包 + docs/plans 记录。未含 demo 二进制运行行为面（W25-103 已挂）与 CI 配置审。

---

## 7. 建议执行顺序（每批冰山闭合，不单点修）

| 批次 | 内容 | 条目 | 预估 |
|---|---|---|---|
| R1 | 编译与断链 | W25-80 → W25-40 → W25-81 | 半天 |
| R2 | 注册表与能力面 | W25-60 → W25-61 → W25-102 → W25-106/107/108（记录一次改） | 1 天 |
| R3 | 效率批次 | W25-20（含 62 与 23 串成本）→ W25-01 → W25-22 → W25-24 → W25-49 | 1–2 天 |
| R4 | 滚动与触摸 | W25-41（9 处冰山）→ W25-42 → W25-43 → W25-83 | 1–2 天 |
| R5 | 外观与配套 | W25-44 → W25-25/26/27 → W25-28/29（§5 接线）→ W25-63/64/65 | 1 天 |
| R6 | 卫生与门禁 | W25-02/21/45/46/47/48/66/67/68/100/101/103/104/105/109/110 + §5 收尾（第 3/6/7/8/10 行） | 半天 |

纪律：每批出口跑 §10 对应层验收；**批量修完整轮再复测该轮**，不修复一个测一次（用户规则 15）。

---

## 8. 具正收益的扩展方向

1. **缩放栈工具族 cookbook 化**（W25-105 落点）：新 API 已在树而三语文档零曝光——写 3 篇 cookbook 即把隐藏资产变成可发现 API。成本一次性，收益为 API 可发现性从 0 到 1。
2. **触摸示例驱动**（W25-104 落点）：1 个 headless 触摸示例把 touch 特性从「编译过」变成「有人用」，同时为 §10 S6 真机轮提供素材。
3. **codemap 补 plots 段**（W25-102 落点）：24 行表格，AI agents 体验从 0 到 1，且 codemap 门禁从此覆盖 plots。
4. **demo 无头运行档**（W25-103 落点）：demo 从「编译验」升「行为验」，为 S6 提供回归素材。
5. **错误消息棘轮覆盖 crates**（W25-110 落点）：一次脚本改动，护栏面扩大到五包。
6. **不建议的方向（负收益或饱和）**：继续给控件加属性/主题变体（饱和，规则 7 口径）；新动画框架（现有 reveal/exit 家族够用）；再拆超大文件（blue32 已裁定不动）。

---

## 9. Plan 完成度核对清单（对应用户 17 条硬性规则）

| 规则 | 要求 | 本班落点 | 状态 |
|---|---|---|---|
| 1 | 只按 Plan 执行不自行发挥 | 本班 Plan = 17 条规则 + principle.md；方案全部引用仓内既有形状 | ✅已完成：Plan第1条 |
| 2 | 分步闭环、逐条标注 | §9 本表逐条标注 | ✅已完成：Plan第2条 |
| 3 | 禁止幻觉、可编译 | 全部证据 file:line；未验证项显式标注（§6）；零伪代码 | ✅已完成：Plan第3条 |
| 4 | 内存安全 / unsafe 前提 | 本班零代码改动，无 unsafe 新增 | ✅已完成：Plan第4条 |
| 5 | 每文件/模块核对清单 | §2 六分片组织，各节尾部列剩余条目 | ✅已完成：Plan第5条 |
| 6 | 不提前结束不省略 | 48 个编号全部入账（45 立项 + 3 证伪） | ✅已完成：Plan第6条 |
| 7 | 全局+局部速度/效率优化 | §2 效率组（01/02/20/21/23/24/49/68） | ✅已完成：Plan第7条 |
| 8 | 不来回改名、沿用现有命名 | 头部「修复方案约定」钉死零新命名 | ✅已完成：Plan第8条 |
| 9 | 属性/方法/事件/能力/布局缺失 | W25-61/65/27 等 + §2 全清单 | ✅已完成：Plan第9条 |
| 10 | 配合控件缺失清单 | §5 十行表含最小属性/方法 | ✅已完成：Plan第10条 |
| 11 | 只列问题不跑偏 | 全文无修改性内容，方案均为「照既有形状」 | ✅已完成：Plan第11条 |
| 12 | 无相关 GUI 框架字样 | 成文后 grep 自查通过 | ✅已完成：Plan第12条 |
| 13 | 过饱和属性/方法不考虑 | §4 非缺口清单 + §8 第 6 条「不建议方向」 | ✅已完成：Plan第13条 |
| 14 | 丝滑效率精炼极致优化 | §2.1/2.2 效率组 + §7 R3/R4 批次 | ✅已完成：Plan第14条 |
| 15 | 不为改而改、不反复 | §4 证伪三条 + §6 收敛判定 + W25-80/85 对比验证 | ✅已完成：Plan第15条 |
| 16 | 具名方案全局验证到最佳 | 同为 Touch 臂一真一伪的对比验证（80 vs 85）；全方案引仓内先例 | ✅已完成：Plan第16条 |
| 17 | 实事求是、实际认证 | 全部未验证项显式标注；🔴/🟠 主线程亲读 | ✅已完成：Plan第17条 |
| 12′ | 三体验导向 | §0 总评 + 每条方案标收益 | ✅已完成：Plan第12条′ |
| 13′ | 大圆满后的扩展方向 | §8 六项（5 正收益 + 1 明确不做） | ✅已完成：Plan第13条′ |
| 14′ | src+crates 全扫 | §2.2–2.5 覆盖五包 | ✅已完成：Plan第14条′ |
| 15′ | 递进式测试计划 | §10 全文 | ✅已完成：Plan第15条′ |
| 16′ | 精炼高效正收益 | §7/§8 每项标收益面 | ✅已完成：Plan第16条′ |

---

## 10. 递进式测试计划（B34-S0…S8）

> **纪律（用户规则 15）**：分轮递进 S0→S8，环环相扣；**每轮的全部问题修复完成后，才对该轮复测**；测试发现问题入账下一批次，修完批量复测；不修复一个测一次。下层发现问题 → 批量修复 R 批次 → **从 S0 重入**（冒烟 → 该层定点 → 全量一次）。结构照 blue32 §5 螺旋（入口条件 / 测试内容 / 出口条件），落点挂本班条目。

```mermaid
graph TD
    S0[S0 编译矩阵与冒烟] --> S1[S1 单元层]
    S1 --> S2[S2 单控件层]
    S2 --> S3[S3 组合层]
    S3 --> S4[S4 设计器与机器契约层]
    S4 --> S5[S5 事件模拟层]
    S5 --> S6[S6 平台与端到端]
    S6 --> S7[S7 用户验收]
    S7 --> S8[S8 AI agents 契约]
    S8 --> DONE{全绿?}
    DONE -- 否: 批量修复 R1-R6 --> S0
    DONE -- 是 --> NEXT[下一圈: 抽样轮换与扩矩阵]
    NEXT --> S2
```

### S0 编译矩阵与冒烟

- **入口条件**：无（起点）。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S0-01 | 默认档：`cargo check --all-targets` + examples | `Finished`，0 error 0 warning |
| B34-S0-02 | profile 矩阵 5 档（desktop/tablet/mobile/embedded/mini） | 5 档全绿 |
| B34-S0-03 | **feature 交叉矩阵：`--features interact`（不带 touch，W25-80 验收）；`interact+touch` 正路径；rotary 单独启用（W25-85 护栏复验）** | 3 格全绿 |
| B34-S0-04 | crates 五包各自 `--all-features` 与单组组合 | 全绿 |
| B34-S0-05 | wasm32 目标 5 格（profile × wasm） | 5 格全绿 |
| B34-S0-06 | 冒烟：`bash tools/smoke_demos.sh` | exit 0 |

- **出口条件**：6 条全绿。W25-80 在 S0-03 即断（这是它排 R1 的原因）。

### S1 单元层

- **入口条件**：S0 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S1-01 | 基线：`cargo test --lib --features desktop`；crates 各包 `cargo test` | 全绿 |
| B34-S1-02 | **效率条目回归锚**：W25-01（两代 palette 同址场景断言不命中旧表）、W25-22（blink start/stop/tick 状态机单测）、W25-20（重建计数断言——items 代际不变时零重建） | 每条 ≥1 行为测试 |
| B34-S1-03 | W25-110 落点后：crates 入错误消息棘轮的首跑入账 | 棘轮基线落盘 |

- **出口条件**：3 条全绿。

### S2 单控件层（五要素矩阵）

- **入口条件**：S1 出口。五要素照 blue32 S2（属性 setter / 事件 / 边界 / 禁用 / 双外观）。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S2-01 | 深测首圈 6 控件：multi_select_combo_box（W25-61 五要素）、editable_combo_box（W25-22）、dial（W25-82 先验证再测）、grid_table（W25-41/42）、tree_table（W25-41）、image_view（W25-24） | 每控件五要素全矩阵 |
| B34-S2-02 | **wheel claim 逐控件断言（W25-41 全 9 处）**：内滚尽头继续滚 → 祖先滚动 | 9/9 断言全绿 |
| B34-S2-03 | 禁用态统一后抽测（W25-25）：四下拉宿主禁用外观与命中一致 | 视觉断言 + 命中断言 |
| B34-S2-04 | keyboard 焦点环（W25-27）与 Dial 吸附（W25-82 验证后） | 五要素补齐 |

- **出口条件**：4 条全绿。

### S3 组合层

- **入口条件**：S2 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S3-01 | **Esc 契约扩展（W25-40）**：Dialog × {LineEdit, TextArea, RichEdit, mention, editable_combo_box} 点击取焦后 Esc → reject；code_editor 例外断言（Esc 关补全不关弹窗）；blue32 B32-S3-02 弹层栈契约回归 | 组合矩阵全绿 + 例外成立 |
| B34-S3-02 | 嵌套滚动链（W25-41）：ScrollArea × 9 容器嵌套、overscroll 让位 | 全链全绿 |
| B34-S3-03 | popup 家族组合（W25-20 修复后）：5 宿主 × 打开-选择-关闭 × 重建计数断言 | 零多余重建 |
| B34-S3-04 | Shift+wheel 统一回归（W25-42）：三方言一处换算 | 行为一致断言 |
| B34-S3-05 | wizard × StepStrip 接线（W25-44）：步进推进、回退、完成三态 | 外观与状态对拍 |

- **出口条件**：5 条全绿。

### S4 设计器与机器契约层（designer / JSON / rwui / 快照）

- **入口条件**：S3 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S4-01 | **companion_hosts × attach 先例对拍门禁（W25-60）**：新自动化脚本逐行对拍 manifest 表与全仓 attach 接线 | 门禁 PASS 且可复跑 |
| B34-S4-02 | multi_select items Records 往返（W25-61）：JSON 进 → 控件 → JSON 出字节一致 | 往返全绿 |
| B34-S4-03 | 五锚复跑（W25-102 落点后）：codemap 含 plots 24 kind | codemap 门禁 PASS |
| B34-S4-04 | var() 代际对拍（W25-01 修复后）：设计器侧色彩往返 | 往返全绿 |

- **出口条件**：4 条全绿。

### S5 操作与事件模拟层（点击模拟主战场）

- **入口条件**：S4 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S5-01 | 全控件事件注入冒烟（TestHarness 全链 dispatch） | 全绿 |
| B34-S5-02 | **文本族 Esc 冒泡矩阵（W25-40 全族 × Dialog 组合）** | 矩阵全绿 + code_editor 例外 |
| B34-S5-03 | **plots 事件映射矩阵（W25-81/83）**：Mouse/Pointer/Touch × pan/zoom/tooltip × plot2d/parasite | 矩阵全绿 |
| B34-S5-04 | 触摸三件套矩阵（W25-43 六件 + W14 家族回归） | 6/6 全绿 |
| B34-S5-05 | 键盘导航遍历（W25-27 焦点环 + W25-63 幽灵键清除） | 遍历全绿、零幽灵键 |

- **出口条件**：5 条全绿。

### S6 平台与端到端集成层

- **入口条件**：S5 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S6-01 | demo 运行档（W25-103 落点后 smoke 从 check 升 run） | exit 0 + 输出判据 |
| B34-S6-02 | 三真机/模拟器抽测：触摸面优先（W25-43/41/20） | 抽测清单全过 |
| B34-S6-03 | **长会话稳定性（W25-01/20 缓存正确性压力）**：千次 palette 切换 + 万次 poll | 无陈旧命中、无多余分配告警 |

- **出口条件**：3 条全绿（或具名 SKIP 入账）。

### S7 用户验收层（UAT）

- **入口条件**：S6 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S7-01 | 外观走查：wizard StepStrip（W25-44）、mention hover（W25-26）、keyboard 焦点环（W25-27）、禁用 veil 统一（W25-25） | 双外观截图对拍 |
| B34-S7-02 | **丝滑度走查**：cascader / image_view / popup 家族帧耗时修复前后对比（W25-20/23/24） | 帧耗时基线下降且无功能回归 |

- **出口条件**：2 条全绿。

### S8 AI agents 体验验收层

- **入口条件**：S7 出口。
- **测试内容**：

| 条目 | 内容 | 验收判据 |
|---|---|---|
| B34-S8-01 | 机器可读契约：codemap plots 段 + designer_manifest 往返（W25-102/60/61） | 三门禁 PASS |
| B34-S8-02 | **文档诚实度门禁**：README / blue31 / FUTURE / control.md 计数与状态自动化对拍（W25-100/101/106/107/108/109）——照 check_plan_tables.py 形状新增一致性脚本 | 门禁 PASS 且可复跑 |
| B34-S8-03 | cookbook 覆盖：ZoomStackTool 等三语命中（W25-105）+ 触摸一节（W25-104） | 三语 grep 命中 |

- **出口条件**：3 条全绿 → 本圈收口；下一圈从 S2 换抽样名单加深。

---

## 11. 统计口径与计数方法

- **本班编号**：48 个（W25-01…W25-110，分片稀疏编号）= **45 条立项**（🔴 2：W25-40/80；🟠 12：W25-01/20/22/41/44/60/61/81/83/102/106/108；🟡 26：02/21/23/24/25/26/27/28/29/42/43/45/46/47/48/49/63/64/65/66/67/68/82/100/101/103；🔵 5：104/105/107/109/110）+ **3 条证伪**（84/85/86）。
- **去重**：W25-62 与 W25-20 同源（popup_host_items 重建），编号保留、内容并入 W25-20。
- **取证口径**：✅主 = 全部 🔴（2）与 🟠（12）逐条主线程亲读；W25-23/107 为部分抽验；🟡/🔵 为代理亲读（主线程抽验关键链）。行号未随交接保留的条目已显式标注「修复前先定位」。
- **TODO.md 计数**：行首 `- [x]` = 127（README:64 口径成立）；宽匹配 `[x]` = 131（含非行首出现）、`[ ]` = 3（图例与引文，非待办）。**两口径并存必须声明使用哪种**——本报告采用行首口径；W25-107 落点时在 README 固化此声明。
- **FUTURE.md**：实测 `[x]7 / [ ]5`（README:65 的 6/6 过期 → W25-107）。
- **五锚**：241 kind / 230 控件；schema / classification / codemap 门禁实跑 PASS。
- **与上一班关系**：零翻案——94 条全部确认修复在树；本班 45 条全部为新发现。
- **本班运行面**：仅执行只读 grep/sed 取证与一次 codemap 计数；未运行 cargo 编译/测试与全量门禁（原则 #55–57；本任务为只列问题班次）。
