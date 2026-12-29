# rust_widgets — 纯 Rust GUI 库

<p align="center">
  <img src="snapshots/header.jpg" alt="rust_widgets" width="800">
</p>

`rust_widgets` 是一个用纯 Rust 写的跨平台 GUI 库。**每一个控件都由它自己绘制**——没有 `NSButton`、
没有 `gtk_button_new`、没有 `android.widget.Button`。平台后端只保留只有操作系统才能提供的东西：
窗口、事件循环、输入转换、IME、剪贴板、文件对话框与 DPI。除此之外的全部逻辑在所有目标上都是同一份
代码，因此同一棵控件树在每个平台上的外观与行为都一致。

它可以把控件渲染到真实窗口、PNG 或 SVG。`mini` 与 `embedded` 都选择软件渲染配置，但目标与支持状态不同。

> **设备目标边界：** `mini` 的目标是走向类似 LVGL 的资源受限配置，面向 MCU、RTOS 与裸机，并最终拥有真正的
> `no_std` 核心。这是目标，不是当前支持保证：`src/lib.rs` 为 `mini` 启用 `#![no_std]`，但宿主构建仍显式
> 链接 `std`，裸机构建仍然失败。不得声称已支持 RTOS 或裸机。`embedded` 面向资源相对宽裕的环境，保留现有
> `std` surface/runtime。GTK 与 Wayland 仅属于可选的 Linux 桌面/宿主集成，不是 `mini` 核心的一部分。
> `mini` 的设计目标是超越 LVGL 的 RAM 限制，并支持 RAM 比 LVGL 可适配设备更小的设备；这不是已实现或已测得的
> 能力，也不承诺最低 RAM。任何对比必须固定相同硬件、界面/功能、像素格式与刷新率，测量静态 RAM、堆/栈峰值
> 及帧缓冲，并公开基准结果与硬件条件。
> 当前 `mini` 依赖包括启用默认 fallback 与 `require-cas` 的 `portable-atomic` 1.15.0，以及 `num-traits`/`libm`。
> 在带 CAS 的 32 位目标上，fallback 可能使用全局锁；若在 Cortex-M 中断中重入，可能死锁。当前未接入
> critical-section 后端，因此不能宣称中断安全。无 CAS 的目标会因 `require-cas` 编译失败。
> 当前 `mini` 使用 `alloc`，包括整帧缓冲；它尚不是无堆或总内存有界的实现。
> 触控事件需要另行启用 `touch` feature。同步事件泵交付原始触控事件；宿主仍须提供输入，并按需处理
> 手势识别或触控到鼠标事件的转换。

## 特点

- **241 种控件 / 232 个核心控件名**——输入、表格、树、停靠面板、对话框、媒体、图表、编辑器等，所有平台共用同一套实现。可选 suites 另外提供 **40 个控件**，分 7 组，安装到同一个 `WidgetFactory`。
- **级联菜单与真实会话状态**——下拉菜单、菜单按钮与菜单可展开至多四级子菜单；控件可选择实现 `SaveState`，让宿主用明确、跨重启稳定的键还原用户状态。
- **输出可复现**——每个控件、每种外观都有提交到仓库的 SVG 与像素快照，视觉变化因此是可审阅的 diff，
  而不是聊天窗口里的一张截图。
- **能力诚实**——宿主提供不了的服务返回 `false` / `None`；不会先假装成功再报告“已完成”。
- **运行时可扩展**——可以注册自己的图标与字体，也可以通过稳定的 C ABI 从 C、C++、Python、Java 或 Node
  驱动整个库。
- **配置可裁剪**——同一套控件既能编译进完整桌面，也能编译进手机、浏览器标签页，或目标是逐步支持裸机的
  资源受限软件光栅配置。

## 截图

这些界面由库自身软件光栅器绘制——不依赖窗口服务，也不是拼贴的效果图：

| 仪表盘（浅色） | 仪表盘（深色） |
|---|---|
| ![分析仪表盘](docs/screenshots/dashboard.png) | ![深色外观的分析仪表盘](docs/screenshots/dashboard-dark.png) |

| 设置 | 控件画廊 |
|---|---|
| ![工作区设置](docs/screenshots/settings.png) | ![控件画廊](docs/screenshots/gallery.png) |

**图表画廊**——六个组合场景（折线、分组柱状、箱线、极坐标、3D 曲面与仪表盘）：

<p align="center">
  <img src="docs/screenshots/charts-gallery.png" alt="图表画廊" width="100%">
</p>

这些图是预览。**可运行的程序**在 [`demo/atlas_console`](demo/atlas_console) 与
[`demo/chart_examples`](demo/chart_examples)：每个程序都打开一个真实的平台窗口（macOS 上是
cocoa，Windows 上是 Win32），控件全部可操作，不是看图器。左侧导航在界面之间切换，离开再返回时
每个控件都保留自己的状态。

| 界面 | 运行 |
|---|---|
| 仪表盘 | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin dashboard` |
| 仪表盘（深色） | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin dashboard -- --dark` |
| 设置 | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin settings` |
| 控件画廊 | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin gallery` |
| 主题 | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin theme` |
| 图表画廊 | `cargo run --manifest-path demo/chart_examples/Cargo.toml` |
| 重新生成 charts-gallery.png | `cargo run --manifest-path demo/chart_examples/Cargo.toml --bin gallery_png` |
| 四个界面 + 导航 | `cargo run --manifest-path demo/atlas_console/Cargo.toml` |

四个界面程序打开的是同一个真实窗口，只是起始界面不同；界面源码在
`demo/atlas_console/src/screens/`。图表画廊由 `demo/chart_examples/src/scenes/` 中的组合场景构建。

## 安装

> **4.6.1** 是当前版本：BLUE33 将图表能力迁入嵌套包
> [`rust-widgets-plots`](crates/rust-widgets-plots)。图表控件（`LineChart`、`BarChart`、`PieChart`、
> `RadarChart`、`Sparkline`、`Heatmap`、`MiniChart`、`ChartWidget`、`Gauge`、`Dial`、`AxisPicker`
> 以及图表数据绑定桥）不再由 `rust_widgets` 导出；宿主需添加该包并在共享 factory 首次使用前注册
> `rust_widgets_plots::install`。详见 [迁移指南](docs/MIGRATION_GUIDE.md) 与 [changelog](CHANGELOG.md)。

```toml
[dependencies]
rust_widgets = "4.6.1"
```

**必须且只能选择一个设备配置**。它们互斥：`mini` 与 `embedded` 会把 crate 的一部分*编译掉*，
与 `desktop` 叠加不是“取最小公共集”，而是一个无法工作的构建。

```toml
rust_widgets = "4.6.1"                                                             # 默认特性集
rust_widgets = { version = "4.6.1", features = ["desktop"] }                       # 仅 desktop profile
rust_widgets = { version = "4.6.1", default-features = false, features = ["tablet"] }
rust_widgets = { version = "4.6.1", default-features = false, features = ["mobile"] }
rust_widgets = { version = "4.6.1", default-features = false, features = ["embedded"] }
rust_widgets = { version = "4.6.1", default-features = false, features = ["mini"] }
```

| 配置 | 适用场景 |
|---|---|
| `desktop` | Windows、macOS、Linux/BSD——原生表面、wgpu、图表、无障碍、内置文本数据（打印/PDF 为可选特性） |
| `tablet` | 触屏优先设备——wgpu、原生控件、内置文本数据，不含桌面附加项 |
| `mobile` | iOS、Android、HarmonyOS——触摸、wgpu、移动平台服务 |
| `embedded` | 面向资源相对宽裕环境的软件光栅配置；保留 `std` surface/runtime |
| `mini` | 面向资源受限、类似 LVGL 的目标；目前尚非真正 `no_std`，也未通过裸机验证 |

两个编辑器控件与它们共享的词法器都是**独立特性**，默认特性集三项全开：

| 特性 | 编译内容 | 默认开启 |
|---|---|---|
| `code-editor` | `CodeEditor`——行号槽、minimap、折叠、补全、诊断 | 是 |
| `markdown-editor` | `MarkdownEditor` 及其工具栏与大纲面板 | 是 |
| `builtin-languages` | `BuiltinHighlighter` 背后的真实词法器（21 个语言族） | 是 |

**只给 device profile** 的构建（`--no-default-features --features desktop`）不编译任何一个编辑器；
用 `default-features = false` 且需要编辑器时，必须显式点名特性，需要语法高亮时再加上
`builtin-languages`（不开时词法器是诚实的桩，不产生任何 token）。两个控件保留全部历史 import 路径；
`editor` 是它们共享的下层，不是第三个编辑器控件。详见 cookbook → 快速开始 → *第四轴*。

> `cargo check --features embedded` 是**错误**的，而且错得很安静：`desktop` 是默认特性，这条命令会同时
> 打开两个互斥配置。选择 `desktop` 以外的配置时，必须加 `--no-default-features`。

## 你好，控件

```rust
use rust_widgets::core::{Color, Rect};
use rust_widgets::style::WidgetStyle;
use rust_widgets::widget::base_widgets::button::Button;
use rust_widgets::widget::Widget;   // 让 `set_style` 进入作用域

fn main() {
    // 控件就是放进 `Rect` 里的一个值。渲染成 SVG 是看到它的最短路径；
    // 后端只改变像素去哪里，不改变控件怎么画。
    let mut button = Button::new("点我".to_string(), Rect::new(0, 0, 160, 36));

    // Style 是一组可选值：未设置的字段会继承主题解析结果，而不是覆盖它。
    let style = WidgetStyle {
        background_color: Some(Color::rgb(33, 150, 243)),
        text_color: Some(Color::WHITE),
        border_radius: Some(6),
        ..WidgetStyle::default()
    };
    button.set_style(style);

    println!("{}", rust_widgets::widget::svg::render_to_svg(&mut button));
}
```

窗口创建、事件循环、布局、主题、i18n 与 C ABI 各有独立章节——从
[`cookbook/zh-CN/src/README.md`](cookbook/zh-CN/src/README.md) 开始。

## 开发范式：触屏脚手架或桌面工作台

库提供两种组合范式，应用只根据一个**运行时**事实（主显示器的宽度）来选择，绝不根据操作系统选择：

| 视口 | 范式 | 控件 |
|---|---|---|
| 窄于 840 逻辑像素 | AppBar + 底部导航 + FAB + 正文/抽屉 | `AdaptiveScaffold`（通过 `AdaptiveScaffoldBuilder` 构建） |
| 840 像素或更宽 | 带层叠/平铺的独立顶级窗口 | `SdiWorkbench`；窗口内分栏用 `MdiArea` |

[`examples/paradigm_selection.rs`](examples/paradigm_selection.rs) 给出完整决策——一个 `match`，
没有 `cfg(target_os)`——控件演示同时展示两种范式。脚手架自身的断点（底部栏 / 侧栏 / 抽屉）使用同一个
宽度，因此外层选择与脚手架内部适配不会互相矛盾。两种范式都是普通控件：像其他控件一样挂载到表面上。

## 组成方式

控件拿到的是一个矩形，这个矩形是它**可以占用**的区域，而不是它应该画多大。控件的期望尺寸由三部分
组成：下限（最小可点击区域）、内容尺寸、上限；布局逐个子控件询问这三个答案，而不是提前猜一个数。
`ControlMetrics` 暴露这条公式，`widget::metrics::dimensions` 保存每一个控件尺寸，因此同一个事实只有
一处定义。

颜色按一条阶梯解析：控件显式样式 → 主题为该控件解析出的样式 → 最后的字面默认值。未显式设置的控件
会跟随外观切换；调用方明确指定的颜色永远优先。

行为是明确的，而不是碰巧如此：`clicked` 要求释放落在控件内部；按住后连续拖动时 `pressed` 保持；
焦点环只在用户确实使用键盘时绘制。

可选包放在库旁边、而不是塞进库内，并且它们是**分组**而不是分叉：
[`rust-widgets-suites`](crates/rust-widgets-suites) 承载不适合放进核心的控件组（表单、Web、金融、
地图、项目、开发工具、媒体播放），[`rust-widgets-plots`](crates/rust-widgets-plots) 承载图表控件
以及 2D/3D 绘图引擎、图元、交互、极坐标、表盘、多图与 3D 族。每个包都安装到同一个
`WidgetFactory`，并拥有自己的名字、schema 与构造器。

## `crates/` 下的六个包

库旁边有六个包。它们都不会被编译进核心 `rust_widgets` 包；宿主按需显式接入。

| 包 | 是什么 | 宿主如何使用 |
|---|---|---|
| `rust-widgets-font` | `fonts-*` 特性背后的 OFL 字体数据，单独拆出以让核心包低于 crates.io 的 10 MiB 上限。 | 间接使用：开启某个 `fonts-*` 特性即可；不要直接依赖它。 |
| `rust-widgets-icons` | `icons-*` 特性背后的 Material Symbols 图标数据与 `IconName` 名称表，拆出原因同上。`IconName` 与 `register_icon` 家族仍由核心包重导出，现有调用点不变。 | 间接使用：开启某个 `icons-*` 特性；运行时图标走 `register_icon` / `register_icon_on_grid`。 |
| `rust-widgets-suites` | 七个可选控件组——`form`、`webview`、`finance`、`maps`、`project`、`devtools`、`media-playback`——共 **40 个控件**，具备与核心控件相同的属性、事件、布局、接线与无障碍面。原先独立的 `rust-widgets-webview` 包现在是 `webview` 组。 | `rust_widgets_suites::install(&mut factory)`，或单个组的 `install_*_group`。 |
| `rust-widgets-plots` | 可选绘图套件：迁移的图表控件（`LineChart`、`BarChart`、`PieChart`、`RadarChart`、`Sparkline`、`Heatmap`、`MiniChart`、`ChartWidget`、`Gauge`、`Dial`、`AxisPicker`），以及 `Plot2D`/`PolarChart`/`PlotFigure`/`ParasitePlot`/`Chart3D` 容器、2D 图元、交互、表盘、多图、极坐标与 3D 族。 | 在共享 factory 首次使用前调用 `rust_widgets::widget::register_shared_extension(rust_widgets_plots::install)`；特性 `charts`/`interact`/`polar`/`meter`/`figure`/`spatial3d`/`export-png`/`export-pdf`。 |
| `mobile-services` | 面向 Android、iOS、HarmonyOS 的移动应用外壳服务：常亮、触感反馈、权限、通知、分享、深链、安全区与方向锁定。不属于 GUI 核心。 | 在移动目标上使用 `rust_widgets_mobile_services::*`；桌面构建不会链接它。 |
| `rust-widgets-cli` | 设计器命令行工具，二进制名 `rwui`：校验项目 bundle（`check`）、由它生成并校验已提交的 Rust（`json2rust`，`--check` 查漂移）、规范化文档（`fmt`）、为单个设备 profile 生成可运行工程（`create`）。它直接调用库自身的生成器，因此不会与库产生分歧。CSS 级联与反向解析属于 BLUE31 后续阶段，尚不在这个二进制里。 | `cargo run --manifest-path crates/rust-widgets-cli/Cargo.toml -- check <bundle-or-json>`。 |

suites 包不是 workspace 成员：它依赖 `rust_widgets`，反过来不成立；父包的 `include` 列表排除了
`crates/**`，所以根目录的 `cargo package` 既不会打包也不会编译它。CLI 包以同样方式打包。

## 文本、字体与图标

- `desktop`、`tablet`、`mobile` 配置内置 Latin、复杂脚本与 CJK 的 OFL 子集；`desktop` 还内置彩色
  emoji。`mini` 与 `embedded` 不携带字体数据，使用内置 8x8 位图字体覆盖 ASCII 字符。
- 文本质量按特性选择：`fonts-vector-latin`、`fonts-complex`、`fonts-cjk`、`fonts-cjk-bitmap`、
  `fonts-emoji-color` 可以独立开启。字体数据的许可证记录在
  [`crates/rust-widgets-font/NOTICE`](crates/rust-widgets-font/NOTICE)；根目录 `NOTICE` 记录非字体素材。
- 运行时可注册字体：`render::text::register_face`（特性 `runtime-fonts`）。系统字体在 Apple 平台
  通过 CoreText、Windows 通过 DirectWrite、Linux/BSD 通过 fontconfig、Android 通过 `/system/fonts`
  枚举。`FontDialog` 与 `FontComboBox::load_system_fonts` 共用一份进程级快照；选择某个家族时，如果
  后端给出了对应文件，就通过 `register_face` 真正加载它。
- 内置的 `fonts-cjk` 字体是**子集**：ASCII、CJK 标点、假名、全角形式与 U+4E00 起的前 1000 个汉字。
  界面文字超出该子集时，宿主在启动时调用一次 `render::text::register_system_cjk_font()`
  （特性 `runtime-fonts`）：它按顺序尝试常见中文字体，为第一个已安装的家族注册其文件并返回家族名。
  返回 `None` 表示本机没有可用的 CJK 字体，缺失的字会画成方框——选择由宿主决定，因为用哪个
  家族属于排版决策。
- `CodeEditor` 按**实际字体度量**排版，而不是固定字符格：内置拉丁字体是比例字体（Open Sans），
  `column × cell` 从来就不是字形真正落下的位置。行高为 `font_size × line_height_ratio`（默认 `1.5`，
  Zed 的 `Standard` 是 `1.3`、`Comfortable` 是 `1.618`），`line_advance(0.0)` 表示“由字号推导”。
  指针在正文上是 I 型光标，在行号槽、缩略图和滚动条上恢复箭头；点击缩略图会按比例滚动视口。
  输入法的预编辑串在提交前绘制在光标处；标签页宽度按字体度量，带关闭按钮与悬停底色；
  点击行号选中整行；`Ctrl`+点击增加光标；软换行的续行沿用该行的缩进；
  `relative_line_numbers` 把行号槽切换为相对光标的编号。
- `Icon` 提供 **4,323** 个 `IconName` 令牌：其中 75 个由本仓自己命名，其余来自完整的 Material
  Symbols 目录。三个完整配置默认绘制真实的 **Material Symbols** 轮廓；`mini` / `embedded` 只为
  这 75 个命名令牌绘制由同一份轮廓生成的几何图形，目录里的其余令牌在这种构建中会如实报告
  “没有回退几何”，而不是画出错误的形状。宿主可以用 `register_icon` 或 `register_icon_on_grid`
  添加自己的图标。

## 渲染后端

| 后端 | 用途 | 说明 |
|---|---|---|
| 软件光栅 | 所有配置可用 | 抗锯齿、不需要 GPU、可无界面运行 |
| SVG | 快照、打印、矢量输出 | 字节可复现；`snapshots/svg/` 保存的就是它 |
| wgpu | GPU 加速 | Vulkan / Metal / DX12 / WebGPU → GL → CPU 阶梯 |

文本原点是字形盒的**左上角**，不是基线；软件光栅与 SVG 都遵守这一条契约。正因如此，提交到仓库的
SVG 才能作为评审材料，而不是一个会悄悄给出不同结果的第二渲染器。

## 平台

| 目标 | 后端 | 说明 |
|---|---|---|
| Windows | Win32 | 真实表面与事件循环；DirectWrite 字体枚举；打印 |
| macOS | AppKit（`cocoa` / `objc2`） | CoreText 字体；无障碍桥；原生文件对话框 |
| Linux / BSD | GTK（默认）或 Wayland 原生 | fontconfig；Wayland 支持 portal 外观设置 |
| iOS / Mac Catalyst | UIKit | CoreText 字体；场景生命周期与安全区 |
| Android | JNI | `/system/fonts`、`PrintManager`、生命周期转发 |
| HarmonyOS | 原生 C + ArkTS 桥 | 窗口、震动、权限与通知服务 |
| Web（wasm32） | WebGL / WebGPU 表面 | 可见性、DPR 与安全区 |
| Redox | Orbital | 软件表面 |
| `embedded` | 默认 surface/stub | 内存缓冲；保留 `std` |
| `mini` | 宿主持有 surface；Linux GTK/Wayland 宿主可选 | 宿主集成不代表已支持裸机 |

后端确实提供不了某项服务时，会通过 `Platform::capabilities` 与对应方法如实报告，而不是返回一个
看起来合理的假结果。

## C ABI

`src/bindings/` 里的 C ABI 用 **152 个 `rw_*` 函数**把每个控件暴露出去，配一套基于能力（capability）
的属性与事件模型。C、C++、Python、Java（JNI）与 Node 绑定都在 CI 里跑过；生成的头文件由
`tools/check_abi.sh` 检查漂移。从
[`cookbook/zh-CN/src/chapters/language-bindings.md`](cookbook/zh-CN/src/chapters/language-bindings.md)
开始。

## 文档

| 文档 | 内容 |
|---|---|
| [`cookbook/`](cookbook/) | 手册——English、简体中文、繁體中文 |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | 模块划分与分层规则 |
| [`docs/MIGRATION_GUIDE.md`](docs/MIGRATION_GUIDE.md) | 从 1.x 迁移（原生控件已在 2.0 移除） |
| [`CHANGELOG.md`](CHANGELOG.md) | 版本说明，以及每个修复的证据 |
| [`docs/plans/`](docs/plans/) | 设计计划与背后的工程原则 |
| [`docs/log/`](docs/log/) | 每一轮的工程记录 |
| [`docs/reports/`](docs/reports/) | 审计与质量报告 |
| [`control.md`](control.md) | 由注册表生成的控件画廊 |
| [`crates/rust-widgets-cli`](crates/rust-widgets-cli) | `rwui`——校验项目 bundle、由它生成 Rust、规范化文档、生成初始工程 |

## Agent 技能（DSH）

[`dsh-plugin/`](dsh-plugin/) 把 `rust-widgets-maintainer` 技能打包给
[DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness)——仓库规则、控件/能力检查清单
与验证门禁合为一个 bundle。安装该 bundle 即完成全部配置：

```sh
dsh plugin --profile web add "git+https://github.com/mikewolfli/rust-widgets.git#main&path:/dsh-plugin"
```

同一个 bundle 也列在 **Plugins → Discover** 的 format-1 索引中：
<https://raw.githubusercontent.com/mikewolfli/rust-widgets/main/dsh-plugin/market-index.json>。

## 验证改动

```bash
cargo fmt --all -- --check
cargo check --all-targets --no-default-features --features "desktop,code-editor,markdown-editor,builtin-languages"
cargo clippy --all-targets --no-default-features --features "desktop,code-editor,markdown-editor,builtin-languages" -- -D warnings
cargo test  --no-default-features --features "desktop,code-editor,markdown-editor,builtin-languages" -q

for profile in embedded mini tablet mobile; do
  cargo test --no-default-features --features "$profile" -q
done

bash tools/run_all_gates.sh
```

不要用 `--all-features` 代替矩阵：`desktop` 与 `mini` 互斥。`mini` 会设置 `no_std` crate attribute，
但当前仍显式链接 `std`；宿主上的 profile 检查不代表真正的 `no_std` 或裸机构建，也不能替代矩阵。
宿主条件不满足的检查会显示为跳过；GTK、Apple 与 Android 的原生测试在对应平台的 CI 任务中运行。

## 环境要求

Rust **1.88+**。绘制控件不需要任何 GUI 工具链。Linux 上的 `desktop` 配置会启用 GTK 做宿主集成，
也可以选择 `wayland-native` 特性构建纯 Wayland 版本。图像编解码是纯 Rust，因此交叉编译到 Android、
iOS 或 wasm 不需要 `pkg-config` sysroot。

## 许可证

MIT——见 [LICENSE](LICENSE)。第三方字体、图标与编解码数据的许可证记录在 [`NOTICE`](NOTICE) 与
[`crates/rust-widgets-font/NOTICE`](crates/rust-widgets-font/NOTICE)。

## 链接

- [English README](README.md)
- [手册](cookbook/)
- [问题反馈](https://github.com/mikewolfli/rust-widgets/issues)
