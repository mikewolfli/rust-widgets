# BLUE35 — 各平台测试补齐与验证深度提升计划

> **目标**：仿照 BLUE32 的分层、螺旋式结构，按当前 `src/platform/`、`Platform` trait、
> 设备 profile、构建 feature 与已有本地平台门禁，制定覆盖平台契约、交叉编译、
> 原生运行、宿主集成和真实设备验证的可执行测试计划。
>
> **本轮范围**：只修改本计划；不修改生产代码、测试、门禁或其他文档。
>
> **基线**：当前工作树。平台方法与后端列以生成文件
> `docs/plans/platform_facts_matrix.md` 为动态底账；能力声明以
> `docs/plans/platform_capability_matrix.md` 和实际后端实现为准。文件数、方法数、
> 控件数变化时由生成器更新，不把手工数字作为长期门槛。
>
> **闭环口径**：条目必须同时满足可执行测试/门禁、验收结果、适用平台范围和未覆盖原因。
> `SKIP(host-limited)` 是未验证，不计入 PASS 或闭环。

---

## 目录

- §1 目标、原则与扫描边界
- §2 当前平台结构与测试资产
- §3 已知覆盖边界和风险
- §4 通用测试契约与证据等级
- §5 螺旋测试计划 P0–P8
- §6 平台 × 能力验证矩阵
- §7 本地测试、门禁与工具改造要求
- §8 缺陷闭环纪律
- §9 追踪表与完成口径
- §10 扫描收敛与后续重启条件

---

## §1 目标、原则与扫描边界

### 1.1 目标

本计划不是把每个 trait 方法机械地在每个 OS 上重复一遍，而是证明以下事实：

1. 每个支持的目标能选择正确后端，不会静默落入错误后端或 stub。
2. `Platform` 统一契约在各后端真实兑现；能力旗标、默认值和实际行为一致。
3. 纯逻辑、状态后端、目标编译、原生运行、设备/模拟器与真实系统服务各有对应证据。
4. 平台差异被诚实表达；不支持的能力不会伪报成功，降级路径可见且有测试。
5. 新后端、新 trait 方法、新 feature、新 target 都能自动进入验证矩阵，减少手工矩阵漂移。

### 1.2 范围

| 纳入层 | 代表范围 | 测试目标 |
|---|---|---|
| 统一契约 | `src/platform/types/traits.rs`、`values.rs`、`contract_tests.rs` | 生命周期、ID、能力缺省、未知 ID、错误与退化行为 |
| 共享运行时 | `runtime.rs`、`state.rs`、`state_impl.rs`、`stub.rs`、`portable/` | 后端选择、状态一致性、surface/window/frame 协作 |
| 桌面后端 | Windows、macOS Cocoa、macOS objc2、Linux GTK/X11、Wayland、Redox | 原生窗口、显示、输入、剪贴板、绘制/呈现等实际接线 |
| 移动端与设备端 | Android、iOS/UIKit、Harmony、Embedded/Mini | JNI/UIKit/ArkUI 接口、surface 生命周期、设备 capability 与 profile |
| 浏览器端 | WASM/Web APIs | 浏览器运行时、事件/Canvas/剪贴板能力边界与降级 |
| 横切能力 | IME、clipboard、accessibility、DPI/displays、system environment、printing、GPU/presentation、menus、文件选择、DnD、main-thread、lifecycle | 逐项核实 capability 与真实实现 |
| 集成工程 | C ABI/JNI、测试 APK/应用、examples、本地平台门禁 | 构建产物与运行时接口端到端一致 |

不把“所有控件在所有平台都应有原生控件”作为要求。控件绘制属于上层/自绘路径；
本计划验证平台承载面、平台服务和统一接口，不重新引入重复控件实现。

### 1.3 强制原则

- 遵守 `docs/plans/principle.md`，尤其是平台隔离、真实 capability、profile 命令、
  超时、host-limited SKIP、独立修复证据与不得静默失败等原则。
- 操作系统相关断言只能位于平台后端测试或明确的 host integration test；上层共同行为用
  `StubPlatform`/测试平台，不靠 `cfg(target_os)` 复制业务逻辑。
- 所有测试和门禁均在本地执行，不使用 GitHub Actions 或其他远程自动化；按当前宿主及
  已具备的 SDK、target、显示服务、模拟器或设备选择平台相关测试。
- 与 OS 无关的共享逻辑和契约测试在一次验证中只执行一次；平台相关测试独立执行，
  不等待其他系统完成，也不因其他系统缺失阻塞共享测试或后续阶段。
- 不具备条件的平台相关测试记录为 `SKIP(host-limited)`；尚未探测或执行的记录为
  `NOT-RUN`。两者不计为通过，也不阻塞当前环境中其他适用测试。
- “源码编译成功”只证明可编译；“状态对象测试通过”只证明状态实现；二者都不能标为
  原生运行通过。
- 不支持是合法结果，但必须是稳定、可查询、与实现一致的明确结果。
- 新增测试先复用 `Platform` trait、现有 contract tests、backend private instance、
  `with_platform` 和现存平台应用/门禁，不创建第二套平台测试框架。

---

## §2 当前平台结构与测试资产

### 2.1 当前后端与目标族

平台实现和编译选择以 `src/platform/mod.rs`、`runtime.rs` 与 build feature 为准；
当前覆盖的后端/运行环境至少包括：

| 平台/后端族 | 当前验证落点（现状） |
|---|---|
| Windows | `src/platform/windows/`；具备 Windows 环境时运行 desktop lib tests，有交叉工具链时执行 Windows cross-check |
| macOS Cocoa 与 objc2 | `src/platform/macos/`、`src/platform/macos_objc2/`；具备 Apple 环境时分别测两后端和 iOS Simulator |
| Linux GTK/X11 | `src/platform/linux/`；具备 GTK 依赖与显示环境时执行相关 check、clippy、tests 与重复运行 |
| Wayland | `src/platform/wayland/`；有 compositor 运行脚本、剪贴板外部粘贴测试和交叉编译路径 |
| Android | `src/platform/android/`、`android_jni.rs`；Android ABI 构建、JNI/APK 校验、emulator e2e |
| iOS/UIKit | `src/platform/ios/`；iOS device target 编译与 Simulator app e2e |
| Harmony | `src/platform/harmony/`；专门 SDK/target cross-check 和 backend tests |
| WASM | `src/platform/wasm/`；wasm target 编译、Node 逻辑运行测试 |
| Redox | `src/platform/redox/`；单独 cross-target 检查，运行时受目标环境限制 |
| Stub / Portable / Mobile extension | `stub.rs`、`portable/`、`mobile.rs` 及 trait 默认实现；支撑共享契约和降级行为 |

Apple Cocoa 与 objc2 是两个不同后端，不得被一个“macOS 已测”标签合并；
Wayland 与 GTK/X11 也分别统计。Android 的不同 ABI、iOS device 与 Simulator target
分别记录，不以其中一格替代全部格。

### 2.2 已有测试与工具（优先复用）

| 资产 | 当前用途 |
|---|---|
| `src/platform/contract_tests.rs`、`teardown_tests.rs`、`tests.rs` | 公共 trait 契约、未知 ID、创建/销毁、状态与能力一致性 |
| 后端局部测试 | `linux/tests.rs`、`windows/tests.rs`、`macos/tests.rs`、`macos_objc2/tests.rs`、`wayland/tests.rs`、`harmony/tests.rs`；Android/iOS 部分测试位于 `platform_impl.rs` |
| backend 事实矩阵 | `tools/generate_platform_facts_matrix.py` / `check_platform_facts_matrix.sh`：从 trait 与实现生成各方法覆盖矩阵 |
| capability 矩阵 | `tools/generate_platform_capability_matrix.py` / `check_platform_capability_matrix.sh`：控件与平台 capability 文档一致性 |
| 后端选择 | `tools/check_target_backend_selection.sh`：检查 target 到具体 backend 的选择 arm |
| 实现分类/创建覆盖 | `check_platform_impl_matrix.sh`、`check_platform_create_coverage.sh` |
| profile 与 target | `check_profiles.sh`、`check_profile_target_matrix.sh`、`check_platform_impl_matrix.sh` 及独立 cross scripts |
| Linux/Wayland 运行 | 本地 GTK 和 Wayland 测试；具备 compositor 时测系统剪贴板 |
| Apple 运行 | 本地 Apple 环境中验证两种 macOS backend、UIKit Simulator app 和可用 Apple target |
| Android 运行 | 本地具备 SDK 和模拟器/设备时验证 APK/JNI 与 Android e2e |
| Harmony/Windows/Redox/WASM | 各自 cross check；Windows 原生测试、WASM Node 测试；Harmony/Redox 运行时仍需各自环境 |
| 运行时证据 | `check_present_matrix.sh`、`run_present_macos.sh`、Android/iOS/Wayland test-app scripts |

上述资产覆盖面已不低；BLUE35 的重点是把“同一命令到底证明了什么”、哪些平台能力实际执行、
哪些只被静态或交叉编译覆盖显式化，并补全差异测试，复用可本地运行的资产。

### 2.3 证据标签

每条测试记录只可使用以下状态：

| 状态 | 含义 | 可计入闭环 |
|---|---|---|
| `PASS(contract)` | 与 OS 无关的统一契约/状态逻辑通过 | 仅该契约 |
| `PASS(cross)` | 指定 target/profile/feature 真实编译通过 | 仅该编译格 |
| `PASS(native)` | 在对应本地 OS 环境运行后端测试通过 | 该环境中的已测行为 |
| `PASS(simulator)` | 模拟器/合成器实际启动且测试确实执行 | 指定模拟器能力 |
| `PASS(device)` | 真实设备/系统服务实测通过 | 仅标明的设备与能力 |
| `SKIP(host-limited)` | 前置探测缺少 SDK/设备/服务/显示会话 | 否，单独记账 |
| `FAIL` | 测试已执行且断言/构建失败 | 否，必须进入缺陷闭环 |
| `NOT-RUN` | 没运行或无证据 | 否，不得包装为 SKIP 或 PASS |

---

## §3 已知覆盖边界和风险

### 3.1 按现有证据需要显式区分的边界

| 风险 ID | 当前边界/风险 | 计划落点 |
|---|---|---|
| P35-F01 | 跨编译不能证明 OS API 真正运行；状态 backend 通过也不能证明 native window/input/clipboard 工作 | P3、P4 |
| P35-F02 | Wayland 与 GTK 测试可能因 compositor/display 不可用而退回 state-only 或提前结束；默认通过不得掩盖没有执行 live 分支 | P4、P7 |
| P35-F03 | 平台矩阵中能力和方法维度都很宽；若每个 trait 方法变更仅更新静态表而没有行为测试，仍可能出现 capability 假报 | P1、P2 |
| P35-F04 | backend 选择、profile、target、optional feature 是正交维度，单独跑默认 desktop 会漏掉条件编译分支 | P2 |
| P35-F05 | 当前 Windows/Apple/Android 的运行测试分布不对称；有真机/模拟器路径不表示输入法、显示变化、无障碍、打印等每项均被验证 | P4–P6 |
| P35-F06 | host-limited 条目可能从未运行；缺前置探测或状态账本会把未验证误读为通过 | P7 |
| P35-F07 | generated matrix 可保持字节同步但语义列/后端维度仍可能过时或混并 | P1、P7 |
| P35-F08 | 原生事件循环、主线程、窗口销毁、surface resize、DPI/monitor change、剪贴板外部来源具有时序/资源生命周期风险 | P3–P5 |
| P35-F09 | GPU/present 的硬件能力、软件回退、真实窗口可呈现三个维度不能互相代替 | P5、P6 |
| P35-F10 | 公开绑定、JNI 导出和本地 API 的编译通过不等于 APK/App 真正调用到了 backend | P6 |

### 3.2 需要范围盘点而非预设结论的主题

每项以实际实现、已有 contract 和 capability 表为依据，确定“实现并测 / 明确不支持 /
受宿主限制 / 仅有统一默认”：

- 窗口创建、单/多窗口约束、窗口属性、关闭/销毁与重复销毁；
- surface mount/resize/unmount、窗口尺寸、重绘/局部失效、隐藏恢复；
- DPI、显示器枚举、窗口归属、display generation、safe area/text scale；
- 键盘、指针、滚轮、触摸/笔、DnD、菜单快捷键、主线程与事件循环；
- clipboard 本地 round-trip 与外部应用读写；IME composition/commit/cancel；
- 文件/颜色/字体对话框、打印、系统字体、locale/theme/accent/reduce-motion；
- accessibility capability 与真实 platform bridge；
- raw window/display handles、frame pacing/vsync、GPU adapter ladder/presentation；
- mobile Activity/View 生命周期、权限/配置变化、surface 丢失与恢复；
- WASM 浏览器安全模型、用户手势限制、异步 API 与不支持的系统服务。

---

## §4 通用测试契约与证据等级

### 4.1 公共 backend contract

共享契约在本地用 state backend 或 stub 执行一次；以下属性中涉及具体 backend 的部分，
仅在该 backend 的本地运行条件具备时独立验证：

1. `backend_name` 非空，family 与选择结果一致；能力声明与相应 method 的真实路径吻合。
2. 创建返回的 ID 非零且唯一；未知 ID 不会伪装成有效窗口/控件；销毁幂等且不会复用旧 ID。
3. 明确不支持的 method 返回诚实 absence/false/error；不会 panic、假造数据或静默表示成功。
4. 支持的窗口/surface 生命周期执行 create → mount → resize → invalidate → unmount → destroy，
   顺序错误有定义且资源最终释放。
5. 可选能力 default、显式 override 与 capability flag 一致；新加 trait method 必须有默认策略、
   适用后端清单、至少一个正向和一个不支持/错误路径验证。
6. 同一 backend 的测试使用 private/fresh instance；只有线程/进程全局资源必须串行时才用
   共享 guard，避免测试顺序决定结果。
7. 平台环境变量、runtime mode、语言区域和 display state 测试要恢复输入状态；不依赖系统当前时间、
   活跃窗口或用户剪贴板作为隐式 fixture。

后端之间允许的差异由能力矩阵声明，不允许测试通过“所有 backend 一律相同”掩盖合法差异。

### 4.2 主断言形状

每个平台能力至少选择适用的断言：

- **正向**：调用成功且可观察到副作用（返回对象、窗口状态变化、事件入队、文件/像素变化）。
- **反向**：未知 ID、缺失服务、不支持能力、被销毁对象、权限拒绝、错误输入不能伪装成功。
- **往返**：set/get、序列化/反序列化、surface 尺寸、clipboard payload、状态保存/恢复。
- **时序**：事件顺序、main-thread dispatch、cancel/quit、重建/恢复、并发交错。
- **跨实现**：共享纯逻辑契约只测一次；不同 backend 的实现差异只在相应本地环境检验。
- **视觉/帧**：不以“进程退出码 0”代替可见输出；有条件时比较像素/命令/实际 present 计数。

### 4.3 负向与失效注入

至少覆盖以下故障注入：空/未知/重复 ID、失效 surface、尺寸为零或极端、系统 clipboard 不可读、
无 display、无 IME bridge、无法创建 GPU adapter、线程不匹配、重复退出/销毁、权限拒绝、
外部服务未安装。每类测试必须验证明确的结果和资源收尾，而不只是 `catch_unwind` 未 panic。

---

## §5 螺旋测试计划 P0–P8

> 每层设入口、交付项和出口；发现缺陷按 §8 修复后回到 P0 冒烟。层内先做小而敏感的测试，
> 仅在阶段出口执行当前环境适用的门禁组合，最后执行本地最终验证。
> 下图是各类工作的组织顺序，不是跨平台执行屏障：某平台缺少条件时记录后继续，
> 共享测试及后续阶段不等待所有平台测试完成。

```mermaid
flowchart TD
    P0[P0 清点与基线] --> P1[P1 trait 契约]
    P1 --> P2[P2 target/profile/feature]
    P2 --> P3[P3 平台服务单项]
    P3 --> P4[P4 native backend 集成]
    P4 --> P5[P5 图形/窗口/输入时序]
    P5 --> P6[P6 bindings 与应用端到端]
    P6 --> P7[P7 稳定性/host-limited/本地门禁]
    P7 --> P8[P8 文档/追踪/最终验收]
    P8 --> DONE{闭环?}
    DONE -- 否 --> P0
    DONE -- 是 --> NEXT[下一轮扩展平台/能力覆盖]
```

### P0 — 平台事实清点与基线

| ID | 范围 | 验收 |
|---|---|---|
| B35-P0-01 | 将当前 backend 构造、target 选择、profile/feature 入口与本地测试入口清单化 | 生成“backend × target × profile × feature × 运行级别”清单；每格有支持/不支持/待确认状态 |
| B35-P0-02 | 逐项核对 `platform_facts_matrix.md` 和 capability matrix 的列名与真实后端 | Cocoa/objc2、GTK/X11/Wayland、Android/iOS/Harmony/WASM/Redox/Stub 等实际分开；旧别名有映射说明 |
| B35-P0-03 | 建立测试基线和证据字典 | 本地 scripts / unit & integration tests 按 `contract/cross/native/simulator/device/SKIP` 分类，并区分共享与平台专属测试 |
| B35-P0-04 | 对现有平台门禁做“证明什么/不证明什么”盘点 | 门禁无重复算覆盖；所有 host-limited 行有缺失条件与可复跑命令 |

**出口**：平台和运行级别清单可从代码及本地测试入口复核，未将缺失证据误标为 PASS。

### P1 — 统一 trait 与状态后端契约

| ID | 范围 | 验收 |
|---|---|---|
| B35-P1-01 | 扩展公共 contract tests 到 window/surface 生命周期与错误路径 | 创建、挂载、resize、绘制失效、卸载、销毁和未知对象路径均有可观察断言 |
| B35-P1-02 | 逐方法核对 capability/default/override | 使用生成的 facts matrix 作为清单；每个 method 按“默认/共享宏/手写 override”分类，缺失分类为零 |
| B35-P1-03 | 建立 capability ↔ 行为双向契约 | capability=true 必须有可执行正向行为；false 必须在调用时如实拒绝/absence；至少一个反向注入测试 |
| B35-P1-04 | 事件/菜单/窗口触发队列一致性 | enqueue → poll/pop → exactly-once、顺序、未知 window、销毁期间事件及兼容 API 不重复投递 |
| B35-P1-05 | 对 trait 新增/删除方法建立反向注入守门 | 故意添加未分类方法/错标 capability 时门禁失败；门禁形状遵守原则 #106 |
| B35-P1-06 | 独立检查 Stub/Portable truthful fallback | 无 display/native handles/IME/a11y/GPU 等数据返回诚实缺失；不输出固定假数据，不误报支持 |

**出口**：contract 测试与现有 `check_platform_facts_matrix.sh`、`check_platform_capability_matrix.sh`
全绿；新增的门禁至少通过一次反向注入。

### P2 — target、profile、backend 选择和 feature 组合

| ID | 范围 | 验收 |
|---|---|---|
| B35-P2-01 | target → backend 选择矩阵 | 覆盖 Windows、macOS 两 backend 选择、Linux GTK/X11、Wayland、Android、iOS/UIKit、Harmony、WASM、Redox 与明确 stub fallback；每格核实 runtime 构造实型，不只 grep backend 名称 |
| B35-P2-02 | host profile 编译/测试矩阵 | desktop/tablet/mobile/embedded/mini 采用 `--no-default-features --features <profile>`；另测无 device profile 的合法配置，互斥 profile 不组合 |
| B35-P2-03 | 目标 × profile 的历史故障格 | Windows、Android ABI、Apple device/simulator、OHOS、WASM、Wayland/Linux-gnu、Redox 按本地条件执行适用 cross check；每个 cell 输出 RUN/PASS/FAIL/SKIP/NOT-RUN |
| B35-P2-04 | optional backend 和 service feature | gtk-native、wayland-native、android-jni、ios-uikit-ffi、macOS backend、WASM、GPU、print、PDF、video/audio 等按依赖闭包及本地条件验证；共享 feature 不按 OS 重跑，禁止只靠 `--all-features` |
| B35-P2-05 | target 兼容/不兼容 feature 明确化 | 每个不支持组合有 feature gate 或清晰 build error，并测试禁止组合；不允许“勉强编过但 runtime stub” |
| B35-P2-06 | `cargo check --all-targets` 与 test/clippy 对齐 | 当前环境可执行的格至少编译生产代码、tests、examples 中可用目标；记录本地命令，所有长命令显式超时 |

**出口**：当前环境已执行的适用组合通过；不支持组合有稳定可读的失败或 capability 缺失证据；
host 缺 target 的格单独 SKIP，尚未探测的格记 NOT-RUN，不阻塞后续阶段。

### P3 — 平台服务单项行为

以共享逻辑测试为主，后端专属测试补真实边界。

| ID | 服务域 | 最低验证面 |
|---|---|---|
| B35-P3-01 | Window / lifecycle / main-thread | 创建/销毁、单窗口后端的第二窗口拒绝、退出/重复退出、主线程要求、跨线程请求排队与取消 |
| B35-P3-02 | Surface / repaint | mount/resize/unmount、未知 surface、重复 resize、零尺寸、局部失效、隐藏/恢复、销毁 race |
| B35-P3-03 | Displays / DPI / safe area | list 与 window association、display generation 变更、DPI 缩放、混合 DPI 窗口移动、insets 未知 vs 零值 |
| B35-P3-04 | Clipboard | empty text vs unavailable、文本/多格式、外部来源、owner 退出、读取失败/权限拒绝 |
| B35-P3-05 | IME / keyboard / pointer | composition/update/commit/cancel、disabled/read-only、光标坐标、键位修饰符、触摸与鼠标去重 |
| B35-P3-06 | DnD / menus / shortcuts | 拒绝/接受 target、payload 一次投递、取消清理、快捷键显示与实际激活、菜单队列 exactly-once |
| B35-P3-07 | System environment | locale、theme、accent、high contrast、reduce motion/transparency、generation 通知与缓存更新 |
| B35-P3-08 | Accessibility | capability 诚实性、role/name/value/actions、树生命周期、标识和更新事件；OS bridge 留到 P4/P6 |
| B35-P3-09 | File/color/font dialogs & fonts | 用户取消、路径/过滤器、无桌面服务、字体枚举空集、fallback、资源释放 |
| B35-P3-10 | Printing / process / host facts | spawn 不等于成功、退出码语义、超时/中止、资源事实缺失与错误传播 |
| B35-P3-11 | GPU / frame presentation | pin backend、降级阶梯、adapter 不可用、per-window support、intent 被消费/未消费、present/repaint 计数 |
| B35-P3-12 | Mobile lifecycle | Activity/View 失效、配置变化、surface 重建、暂停/恢复、权限/上下文缺失与 callback 顺序 |

**出口**：每项列出具体已测 backend 与未测 OS 层，统一契约测试通过，不支持路径没有假阳性。

### P4 — 原生 backend 集成验证

| ID | 平台 | 运行级验收 |
|---|---|---|
| B35-P4-01 | Windows | 本地原生环境创建/销毁窗口，窗口状态、DPI/display、clipboard、键盘/快捷键、surface resize 与异常窗口句柄 |
| B35-P4-02 | macOS Cocoa | 主线程/非主线程限制、AppKit window lifecycle、display/DPI、clipboard、menu shortcut、system theme 与 modal/关闭语义 |
| B35-P4-03 | macOS objc2 | 与 Cocoa 共享契约但独立运行；同一组 window/clipboard/display/capability 核心案例，避免只由另一 backend 托底 |
| B35-P4-04 | Linux GTK/X11 | GTK 初始化/主线程、GDK display/window、clipboard、display info、quit/unwind；区分无 display 时 state-only fallback |
| B35-P4-05 | Wayland | 真实 compositor session、surface configure/resize/close、clipboard 外部 copy→paste、IME protocol、菜单/触发事件和无 compositor fallback |
| B35-P4-06 | Android | emulator/设备上 Activity、JNI、窗口/surface 创建与重建、clipboard/IME/input、前后台和 APK 中真实 `.so` 装载 |
| B35-P4-07 | iOS/UIKit | Simulator 中 app 启动、UIView/surface 生命周期、触摸输入、safe area、键盘/IME 可用路径和 app suspend/resume |
| B35-P4-08 | Harmony | 有 SDK/模拟器时验证 XComponent/surface、ArkUI bridge、生命周期、输入/剪贴板与 capability；无 runtime 时如实保留 cross-only |
| B35-P4-09 | WASM | 浏览器实际启动而非只 Node：Canvas/ResizeObserver、pointer/touch、async clipboard 的 user-gesture 限制、页面隐藏/恢复 |
| B35-P4-10 | Redox | 支持时运行 Orbital backend 最小窗口/生命周期探针；没有可运行宿主就只记 cross，不能宣称 native runtime |

每个平台的原生覆盖目标至少包含一个**确定在执行 native 分支**的测试，仅在本地条件具备时运行。
探测失败返回 SKIP 并输出缺失依赖，不阻塞其他测试或后续阶段；若检测成功但 native
初始化/断言失败则 FAIL，不允许 catch 后退回状态测试再 PASS。

### P5 — 绘制、呈现、输入和时序系统测试

| ID | 范围 | 验收 |
|---|---|---|
| B35-P5-01 | 多窗口与窗口迁移 | 支持多窗口的平台测试隔离；单窗口平台准确拒绝；移动窗口跨显示器后 DPI/display association 更新 |
| B35-P5-02 | 重绘与尺寸风暴 | resize/invalidations 连续合并正确，无丢帧/旧 surface 使用；关闭或隐藏后不无限提交 |
| B35-P5-03 | Present 三路径 | Default/Exact/Smooth 分别确认是否支持、是否真的消费 intent、帧字节/区域和呈现计数；降级状态可观测 |
| B35-P5-04 | GPU 阶梯 | pinned backend 必须尊重；primary/GL/software 顺序；适配器移除、设备丢失、无 adapter 的错误与回退；软件回退不冒充真实 GPU |
| B35-P5-05 | 输入时序 | pointer press/move/release、双击、滚轮嵌套让位、触摸/笔、多点手势、键盘焦点与菜单快捷键端到端 |
| B35-P5-06 | IME 时序 | preedit 多次更新、commit/cancel、窗口切换、焦点丢失、控件禁用/只读；确认 composition 不残留 |
| B35-P5-07 | 拖放与剪贴板外部交互 | 两个独立进程/应用间传输；成功、拒绝、取消、目标关闭期间拖动、剪贴板 owner 消失 |
| B35-P5-08 | Thread/race stress | 多线程请求 quit/dispatch、native callback 与销毁交错、重复启动/停止；限定迭代并记录失败最小复现 |

**出口**：确定性状态测试无时序 sleep 猜测；native 测试有有界 wait、明确条件和 teardown；
不以运行一次“没有崩溃”替代语义断言。

### P6 — 语言绑定、应用和真实使用链

| ID | 范围 | 验收 |
|---|---|---|
| B35-P6-01 | C ABI 平台调用 | C consumer 编译并运行 create/window/surface/event/error/destroy 最小链；所有目标平台的导出/头文件一致 |
| B35-P6-02 | Android JNI/APK | 编译的 Java declarations、Rust symbols、实际 `.so` exports 对齐；APK 启动并执行窗口/输入 probe |
| B35-P6-03 | iOS app bundle | Simulator app 使用 public API 建窗/挂 surface/呈现至少一帧；不是仅运行 Rust unit test |
| B35-P6-04 | 桌面最小宿主 | Windows/macOS/Linux GTK/Wayland 各至少一个可运行 smoke app，检查错误日志、退出状态和资源关闭 |
| B35-P6-05 | WASM host | 在本地可用的 Chromium/Firefox/WebKit 中至少运行一套真实浏览器场景；Node 测试只覆盖纯逻辑 |
| B35-P6-06 | 扩展验证 | 可选 `mobile-services`、GTK/Wayland host 和语言绑定单独以 manifest/feature 验证，根 crate 测试不得代替嵌套包测试 |

### P7 — 稳定性、门禁可信度与 host-limited 台账

| ID | 范围 | 验收 |
|---|---|---|
| B35-P7-01 | 重复稳定性 | GTK/Wayland/Apple/Windows/Android native suites 对线程敏感测试重复执行；报告每次结果，禁止 flaky 自动重试掩盖 |
| B35-P7-02 | 资源与退出 | 窗口、surface、JNI refs、clipboard ownership、timer/frame callback teardown；循环创建/销毁后资源数量回到基线或有界 |
| B35-P7-03 | SKIP 行为 | 每个需要外部设备/SDK/显示服务的脚本先探测；缺失时快速退出 `unsupported host`/规定 skip code 并输出安装/启动指引 |
| B35-P7-04 | 隐藏失败检查 | 本地汇总列 RUN/PASS/FAIL/SKIP/NOT-RUN；无测试 case 运行、native 分支未进入或矩阵格缺行时不得报告该项通过 |
| B35-P7-05 | 门禁反向注入 | 每个新/修改的扫描门禁分别注入“缺 backend arm / 错 capability / 缺 override / 假 native run / 隐藏 skip”，确认会失败 |
| B35-P7-06 | 成本/超时控制 | 依原则 #58/#59：每个测试、脚本、交叉构建有界；最小历史易坏格先测；不用外层 timeout 包裹带内部 timeout 的脚本 |
| B35-P7-07 | 失败工件 | native/crash 测试收集系统版本、backend/profile、target、日志、截图/帧摘要、失败测试名；不得上传用户隐私或原始 clipboard 数据 |

### P8 — 追踪、文档与最终验收

| ID | 范围 | 验收 |
|---|---|---|
| B35-P8-01 | 平台矩阵文档和生成器口径 | 每个平台列区分 compile/runtime/simulator/device；自动校验文档与代码一致，能力描述注明实测证据 |
| B35-P8-02 | Platform trait 变更流程 | PR 检查要求更新默认行为、方法矩阵、能力矩阵、正向/负向测试与相关 host test |
| B35-P8-03 | 开发者复跑文档 | 每个 tier 给出可复制的本地命令、前置依赖、探测行为、SKIP 结果及共享/平台专属分类 |
| B35-P8-04 | 最终验证 | 根 crate、nested crate、profile/feature 共享测试各运行一次；本地条件具备的平台相关 target、native 测试和 gates 独立运行并记录最后代码变更后的证据，其余记 SKIP 或 NOT-RUN |
| B35-P8-05 | 残项分类 | 每个平台/能力的剩余项标为 PASS、具名 SKIP(host-limited)、不支持、延期或 NOT-RUN；无空白项、无“预计通过” |

**最终出口**：B35-P0–P8 当前本地环境适用范围内无未解释 FAIL；已运行能力有对应等级证据；
所有未运行的环境依赖项具名记录并从完成率中排除，不宣称全部平台覆盖完成。

---

## §6 平台 × 能力验证矩阵

### 6.1 证据级别速查

共享的 contract/state 测试在当前本地环境运行一次，结果单独记账，不按下表每行重复。
下表为各平台专属证据目标，而非每次运行的必跑清单：只执行本地具备条件的格，
缺条件的格记 SKIP，未探测的格记 NOT-RUN，不阻塞其他格、共享测试或后续阶段。

| 平台 | 平台专属 contract/state | cross build | native runtime | simulator/compositor | 真机/外部服务重点 |
|---|---:|---:|---:|---:|---|
| Windows | 必须 | 必须 | 必须 | — | DPI、多显示器、快捷键、clipboard、文件选择、GPU/present |
| macOS Cocoa | 必须 | 必须 | 必须 | — | AppKit 主线程、menu/modal、display link、clipboard、a11y |
| macOS objc2 | 必须 | 必须 | 必须 | — | 与 Cocoa 独立验证 window/surface/presentation/clipboard |
| Linux GTK/X11 | 必须 | 必须 | 必须 | 有 display/Xvfb 可执行 | GTK main thread、GDK clipboard/monitor、退出清理 |
| Wayland | 必须 | 必须 | 必须 | 必须有 live compositor | configure、clipboard external source、IME、seat/input |
| Android | 必须 | 必须（至少发布 ABI） | bridge/unit | 必须有 emulator 或 device | Activity、JNI `.so`、surface 重建、触摸、IME、lifecycle |
| iOS/UIKit | 必须 | 必须（device + simulator target） | bridge/unit | iOS Simulator | UIView/surface、safe area、触摸、app lifecycle |
| Harmony | 必须 | 必须（可用 SDK target） | bridge/unit | SDK/emulator/device 可用时 | XComponent、ArkUI lifecycle、输入/权限 |
| WASM | 必须 | 必须 | Node 仅纯逻辑 | 本地浏览器 | DOM/canvas/resize、async clipboard、page visibility |
| Redox | 必须 | 目标可用时 | 有运行环境才计 | — | Orbital 窗口/事件；无环境保持 cross-only |
| Embedded/Mini | 必须 | host + 已支持 targets | 无桌面 native 语义 | — | software backend、内存约束、no_std profile |
| Stub/Portable | 按实现差异 | host profiles | state/contract | — | 共享契约只运行一次；capability 缺失与错误路径不伪造 OS 服务 |

### 6.2 所有平台共同能力清单

| 能力组 | 共通合同 | 平台专属补充 |
|---|---|---|
| window/surface | lifecycle、ID、尺寸、resize、销毁、错误路径 | OS event loop、window attributes、窗口数量 |
| events/input | queue 顺序、消费/冒泡、重复/未知窗口 | native key mapping、touch/pointer/seat、modifier |
| display/geometry | generation、scale、insets、缺失值语义 | 多显示器、DPI 变更、safe area、window-to-display |
| environment | generation/通知与状态刷新 | locale/theme/accent/high contrast/reduced motion 来源 |
| clipboard/IME | 输入输出 payload、取消、不可用/失败 | 外部 app、protocol、IME candidate/composition |
| accessibility | capability 与树契约 | 系统 accessibility API、announcement/action/update |
| dialogs/printing | cancel/error/success distinction | chooser、spooler、系统打印 UI、权限 |
| graphics/present | capability/intent/degrade report | raw handles、GPU adapter、vsync、实际可见帧 |
| lifecycle/threading | shutdown、callback invalidation、resource cleanup | main-thread dispatch、activity/app suspend-resume |

---

## §7 本地测试、门禁与工具改造要求

### 7.1 本地执行与平台隔离

复用可本地运行的测试与脚本，按以下方式组织：

1. 将共享逻辑与平台专属测试分开，标注测试等级、依赖和实际 case 数；共享测试每次验证只运行一次。
2. 先探测当前本地环境；只运行满足宿主、SDK、target、显示服务及设备条件的平台相关测试。
3. Apple 两个后端、GTK 和 Wayland、Android ABIs、iOS device/Simulator 按各自语义记录，
   条件不具备的格记 SKIP，未探测的格记 NOT-RUN，不等待其他系统。
4. 每个平台入口只运行该平台独有的编译、运行或集成验证，不重复执行共享测试；
   native 测试须确认实际进入 native 分支。
5. 共享测试和其他具备条件的测试可继续执行；平台专属证据在相应本地环境具备时补跑，
   未取得的证据保持未闭环，不以其他平台结果替代。

### 7.2 门禁职责

| 门禁/资产 | 保留职责 | 计划改进 |
|---|---|---|
| platform facts matrix | trait 方法与实现覆盖情况 | 另列“已行为测试/仅实现分类/trait default”状态，不用 override 当作测试证据 |
| capability matrix | 平台/控件 capability 描述 | 将平台 alias、实际 backend、运行级证据拆开；旧符号文档不宣称 device-tested |
| target backend selection | target arm 有对应 backend | 使用编译/单测证明选择结果类型；注释和文档不能满足代码选择断言 |
| profile/target matrix | feature-target 构建 | 显式列稳定 cell 名称及期望，缺目标 SKIP 有明细；矩阵零 RUN 不得 PASS |
| native run scripts | OS 服务、真实窗口、应用桥 | 前置探测、失败保留错误、无测试执行不可退出 0 |
| present/GPU tests | backend 选择与帧呈现 | 区分 adapter 选择、命令消费、实际 surface present 三种证明 |
| Android/iOS applications | JNI/UIKit app side integration | 断言 app 真正启动、Rust 调用和可观察结果，保存日志与启动失败摘要 |

### 7.3 新门禁最低规范

- 锚定实现语法/配置结构，而非只 grep 文档注释或单个旧名字（原则 #106）。
- 输出当前验证涉及的每个 backend/target 的逐格结果、被测分支数、未运行原因；共享结果单独记录一次。
- 每个门禁编写一次反向注入测试并记录于 `tools/gates_reverse_injection.md`。
- 门禁退出码明确区分 failure 与 unsupported host；不通过 `|| true`、宽泛 `catch` 或忽略错误伪装绿色。
- 大矩阵优先生成 cell 清单，脚本每格打印进度并设预算/超时；不将所有 target 放进不可定位的单条命令。

---

## §8 缺陷闭环纪律

### 8.1 问题处理流程

1. 定位失败属于源代码、测试错误、环境不可用或矩阵配置错误；用实际输出证明分类。
2. 修根因并扫描同类 backend/相同 trait method/相似 feature gate，不能只修第一处。
3. 同一轮先完成该能力族全部相关改动，再运行定点测试；当前环境适用的完整验证只在阶段/计划最终出口执行。
4. 每条修复新增可观察断言；必要时反向注入证明测试能抓住缺陷。
5. 更新平台矩阵、本地运行说明与追踪状态；原有 public API 变更遵循兼容/迁移要求。

### 8.2 Host-limited 和不支持项

- 脚本先检测本地环境条件（SDK、target、display、compositor、emulator、device、GPU），缺失时快速输出
  `unsupported host`/`SKIP(host-limited)` 和恢复方式。
- 不允许在运行测试后吞掉初始化错误、自动退回 state test 并照常报告 PASS。
- 本地暂不可用的设备记录负责人、缺失条件、复跑命令、结果日期和证据位置；条件具备后本地补跑。
- “不支持”必须由 feature/capability/文档和负向测试共同确认；“未运行”不等于不支持。

### 8.3 不允许的验收替代

| 不足以闭环 | 必须补充 |
|---|---|
| `cargo check --target` 通过 | 指定 target 的 native/simulator behavior，或清楚标记 cross-only |
| backend 源码有 override | 有测试实际调用 override 并验证结果 |
| capability matrix 列 ✅/支持 | 正向调用产生可观察副作用，且负向格诚实拒绝 |
| emulator/APK build 成功 | 应用实际启动并完成 native bridge 调用 |
| Node/WASM 测试通过 | 浏览器专属行为另有真实 browser run |
| compositor 安装成功 | compositor session 存在且测试确认 live path 已运行 |
| 测试进程 exit 0 | 非零测试数、目标分支命中和关键输出断言 |

---

## §9 追踪表与完成口径

### 9.1 主追踪表

| 阶段 | 条目 | 数量 | 状态 | 完成率 |
|---|---|---:|---|---:|
| P0 | B35-P0-01…04 | 4 | ☐ | 0/4 |
| P1 | B35-P1-01…06 | 6 | ☐ | 0/6 |
| P2 | B35-P2-01…06 | 6 | ☐ | 0/6 |
| P3 | B35-P3-01…12 | 12 | ☐ | 0/12 |
| P4 | B35-P4-01…10 | 10 | ☐ | 0/10 |
| P5 | B35-P5-01…08 | 8 | ☐ | 0/8 |
| P6 | B35-P6-01…06 | 6 | ☐ | 0/6 |
| P7 | B35-P7-01…07 | 7 | ☐ | 0/7 |
| P8 | B35-P8-01…05 | 5 | ☐ | 0/5 |
| **合计** | | **64** | | **0/64** |

阶段条目状态只有在验收完成并附命令/输出证据后方可标记闭合。`SKIP(host-limited)`、
“待设备”“未来做”均单独记录，不提高完成率。

### 9.2 平台运行台账模板

| 平台/backend | target/profile/features | 级别 | 测试/门禁 | 结果 | 未覆盖/host 限制 | 证据日期 |
|---|---|---|---|---|---|---|
| 共享（仅一次） | 当前本地配置 | contract/state | | PASS/FAIL/NOT-RUN | | |
| （逐实际 backend 建行） | | contract/cross/native/simulator/device | | PASS/FAIL/SKIP/NOT-RUN | | |

### 9.3 变更记录模板

每轮结束回写：

```text
【BLUE35 阶段：B35-Px-yy】
变更：文件路径 + 行为范围
验证：实际执行命令、退出码、通过/失败/跳过数量
覆盖：backend/target/profile/feature/运行等级
修复：根因与同类扫描结果
未闭环：条目 ID、阻塞条件、推荐复跑方式
```

---

## §10 扫描收敛与后续重启条件

本计划以当前目录结构、本地测试入口、平台能力矩阵、事实矩阵和已有测试为基线。
后续执行中遇到以下情况必须重开对应扫描，不得沿用旧矩阵推断：

1. 新增/删除 `Platform` 方法、backend、target、profile 或 OS feature。
2. 后端从共享状态实现切换为原生调用，或原生实现退化为 stub/default。
3. 新增 clipboard/IME/accessibility/display/window/GPU/frame/lifecycle 等平台服务。
4. 本地宿主、SDK、仿真器、compositor 或测试入口发生变化。
5. 矩阵生成器新增/删除列，生成结果与实际 backend 选择不一致。
6. 平台运行测试出现“意外 state-only pass”、无测试执行、被吞错或重复 flake。
7. host-limited 阻塞消除（设备/SDK 到位）或原有运行环境不再可用。

**收敛判据**：完成一次“源码/trait 清单 → 生成矩阵 → 本地测试入口 → 脚本实际执行路径”
交叉核对，当前环境已执行的 cell 有相应等级证据，其他 cell 有明确状态和归因，
且新增/修改门禁通过反向注入。不同平台的未取得证据继续单独跟踪，不阻塞本地其他验证，
也不得以计划条目数量或总测试数代替平台覆盖完整性。
