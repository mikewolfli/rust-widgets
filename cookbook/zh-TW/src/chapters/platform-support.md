# 平台支援

rust-widgets 在九個支援的平台上提供統一的 API。本章涵蓋平台抽象層、後端選擇、裝置檢測、剪貼簿、拖放、IME、無障礙、選單、能力協商及虛擬鍵盤支援。

> **請先讀這一段 —— 每個控件都是自繪的。**
>
> 後端**不會**建立作業系統的原生控件。它只擁抱四件事，除此之外別無其他：**繪製面**、**事件迴圈**、**輸入轉譯**，以及**平台服務**（IME、剪貼簿、無障礙、原生選單、檔案對話框、DPI、桌布）。
>
> 因此下方的「平台支援」指的是*某個平台如何提供這四件事* —— **而不是**有哪些控件存在。控件是否可用屬於**設定檔**問題，而非作業系統問題；請參閱 [§1.2](#12-widget-可用性取決於設定檔而非作業系統)。

---

## 1. 九個支援的平台

### 1.1 後端

| # | 平台 | 後端提供 | 功能標誌 | 狀態 |
|---|----------|------------------|:---:|:---:|
| 1 | **Windows** | Win32 視窗 + 訊息迴圈 | `windows` | ✅ 已驗證 |
| 2 | **macOS** | Cocoa/objc2 `NSView` 繪製面 | `macos` | ✅ 已驗證 |
| 3 | **macOS**（預覽版） | objc2，狀態驅動 | `macos` | ✅ 預覽版 |
| 4 | **Linux (GTK)** | GTK3 視窗 + 事件迴圈 | `linux-gtk` | ✅ 已驗證 |
| 5 | **Linux (Wayland)** | Wayland `wl_surface` + 輸入 | `linux-wayland` | ✅ 已驗證 |
| 6 | **iOS** | UIKit 繪製面，狀態驅動 | `ios` | ✅ 已驗證 |
| 7 | **Android** | JNI 繪製面，狀態驅動 | `android` / `android-jni` | ✅ 已驗證 |
| 8 | **HarmonyOS** | NAPI 橋接 | `harmony` | ✅ 預覽版 |
| 9 | **WASM** | DOM 畫布 + 瀏覽器事件 | `wasm` | ✅ 已驗證 |
| 10 | **Portable** | 記憶體內幀緩衝區，無作業系統 | —（無任何後端匹配時的預設值） | ✅ 已驗證 |

在 Linux 上，執行時期會透過 `$WAYLAND_DISPLAY` 和 `$XDG_SESSION_TYPE` 環境變數自動偵測 Wayland 與 X11/GTK。

若無任何後端符合目標平台，就會選擇 `portable`：一個背後沒有作業系統的記憶體內繪製面。這是一種受支援的設定，而非降級設定 —— `mini` 與無宿主環境的 `embedded` 建構就是這樣運作的，而且它與其他任何後端一樣可測試，因為繪製路徑中沒有任何東西與作業系統相關。

### 1.2 Widget 可用性取決於設定檔，而非作業系統

因為每個控件都是自繪的，**相同的 241 種 widget 在每個作業系統上都能運作**。真正有差異的是「有多少 widget 集合被編譯進來」，而這是由*設定檔*決定的：

| 設定檔 | Widget 種類數 | 註冊表 | 自訂繪製控件 | 渲染器 |
|---------|:-----------:|:--------:|:-----------------------:|----------|
| `desktop` | 241（完整） | ✅ | ✅ | wgpu (GPU) |
| `tablet` | 241（完整） | ✅ | ✅ | wgpu (GPU) |
| `mobile` | 241（完整） | ✅ | ✅ | wgpu (GPU) |
| `embedded` | 精簡的核心集合 | — | — | 軟體 |
| `mini` | 精簡的核心集合 | — | — | 軟體 |

破折號代表**不存在，而非降級**：該模組已被編譯掉，因此 `supports_custom_widgets()` 會回報 `false`，而你應該拒絕該操作，而不是把它掛載到一片空白的繪製面上。

**實際的影響：** 你在 macOS 上編寫並測試的控件，在 Windows、Linux、iOS 與網頁上會以相同方式渲染，逐像素一致，而且你的程式碼裡不需要任何一個 `cfg(target_os)`。唯有當你需要後端所擁有的四件事之一時，才需要碰觸作業系統特定的 API。

### 1.3 平台服務確實會因作業系統而異

使用 `PlatformCapabilities` 查詢*宿主*提供哪些能力。絕不要假設 —— 執行在非其編譯目標之作業系統上的後端會回報 `false`。

| 作業系統 | DPI 縮放 | IME | 無障礙 | 原生選單 |
|----|:-----------:|:---:|:-------------:|:-----------:|
| Windows | ✅ | ✅ | ✅ | ❌ |
| macOS | ❌ | ✅ | ✅ | ❌ |
| Linux / BSD（GTK） | ✅ ¹ | 執行時 ⁷ | ✅ | ❌ |
| Linux / BSD（Wayland） | ✅ | 執行時 ⁶ | ❌ | ❌ |
| iOS / tvOS / visionOS | ✅ ³ | 執行時 ⁵ | ❌ | ❌ |
| Android | ✅ ³ | ✅ ⁴ | ❌ | ❌ |
| HarmonyOS | ✅ ³ | 執行時 ⁵ | 執行時 ² | ❌ |
| WASM | ❌ | ❌ | ❌ | ❌ |
| Portable | ❌ | ❌ | ❌ | ❌ |

¹ Linux/GTK 的 `dpi_scaling` 由 `dpi_scale_factor() != 1.0` 得出，因此它是關於
目前顯示器的一個**執行時**答案，而非固定值；在未縮放的機器上它會回報 `false`，但它仍是
一個能夠作答的後端。

³ iOS、tvOS、visionOS、Android 與 HarmonyOS 在宿主綁定存在時從各自的顯示服務取得 `dpi_scaling`
（`UIScreen.scale`、`DisplayMetrics.densityDpi / 160`、`OH_NativeDisplayManager`）。沒有該綁定的
預覽建置回報 `false`。三個 UIKit 平台共用一個後端（`cfg(apple_uikit)`）。

⁴ Android 的 IME 欄覆蓋透過 `InputMethodManager` 進行的**軟鍵盤顯示/隱藏**
（與 winit 的 Android 後端執行的操作相同）。合成文字仍由宿主 Activity 提供；
本後端不聲稱實作 `GameTextInput` 協定。

² HarmonyOS 在已綁定的 XComponent 擁有 ArkUI provider 時回報 `accessibility`。
此橋可傳送通知，但尚不能回應無障礙樹查詢。

⁵ iOS 與 Harmony 的 IME 初始為不可用。宿主僅在輸入元件已轉送組合文字和提交文字後
宣告就緒，並在解除綁定前撤銷；此宣告不證明原生輸入已實際運作。

⁶ Wayland 在綁定 text-input-v3 物件後回報 IME 可用；保留焦點橋本身不表示協定可用。

⁷ GTK IME 需要未裁剪的 GTK 後端、GTK 主執行緒、顯示與 seat；僅連線 IBus 不表示
原生事件已接線。此宣告不證明使用者已實際完成組合輸入。

除了上面四個能力旗標，還有兩個**方法**事實：`Platform::system_theme()`（`Some(true)` = 深色，
`None` = 系統沒有告知）在 Windows、macOS、iOS/tvOS/visionOS 與 Android 上實作；
`Platform::safe_area_insets(window)` 在 iOS/tvOS/visionOS、macOS 與 Android 上讀真實值，
Windows/GTK/Wayland/Orbital 回傳 `Some(0)`（桌面客戶區不被系統 UI 遮擋，這是測量而不是「不知道」），
HarmonyOS/Web 回傳 `None`。`text_scale()` 讀 Windows 的 `TextScaleFactor` 與 Android 的
`Configuration.fontScale`，其餘後端保持誠實的 `1.0`。BSD 家族（FreeBSD/NetBSD 已交叉檢查）與
Linux 共用 GTK/Wayland 後端。

這張表只代表「上次有人對著 `Platform::capabilities` 核對過」的樣子。上表的取值是從各後端
的 `platform_impl.rs` 讀出來的；有疑問時應直接呼叫 `capabilities()`，而不是相信一張表。

Wayland 沒有選單列的協議，因此它的後端會把選單樹留在行程內並由宿主渲染 —— 在此處宣稱有原生選單會是不實的。

`native_menu` 這個欄位很容易誤讀，因此值得了解這些值的來源：`Platform::capabilities` 的預設是誠實的全 `false`，由後端覆寫為自己真正接通的能力。**這個旗標記錄的是「有沒有實作」，不是「這個 OS 有沒有該功能」**：Windows 與 macOS 都*有* OS 選單 API（Win32 選單、`NSMenu`），但兩者的 `native_menu` 仍是 `❌`，因為這兩個後端都沒有呼叫它 —— `grep` 在 `src/platform/windows/` 與 `src/platform/macos/` 找不到任何 `create_menu_bar` / `menu_add_item`。macOS 的 `dpi_scaling` 同理：AppKit 能提供螢幕縮放，但後端沒有查詢，所以它誠實回報 `false`，而不是許下一個兌現不了的承諾。Linux (GTK)、Wayland、iOS、Android 與 HarmonyOS 都把選單保存在行程內。`default_capabilities_for(family)` 會公開這個預設值，讓你可以將它與後端自身的回報做比較，而且上表有測試把關，因此不會與原始碼脫節。

### 1.4 宿主服務是另一個問題

另外三個旗標回答的是「這個後端能用*宿主的某項服務*嗎」，而不是「它與哪個工具包整合」。
它們存在，是為了讓宿主在**動手之前**就能判斷，而不是靠一次「什麼都不回傳」的呼叫才發現不可用。

| 作業系統 | 宿主剪貼簿 | 外部開啟 | 檔案選擇器 |
|----|:--------------:|:-------------:|:-----------:|
| Windows | ✅ | ✅ | ✅ ⁴ |
| macOS | ✅ | ✅ | ✅ ⁴ |
| Linux / GTK | ✅ ¹ | ✅ | ✅ ¹ |
| Linux / Wayland | 執行時 ⁵ | ✅ ⁵ | ❌ |
| iOS | ✅ ² | ❌ | ❌ |
| Android | ✅ ² | ❌ | 執行時 ⁶ |
| HarmonyOS | ✅ ³ | ❌ | ❌ |
| WASM | ❌ | 瀏覽器 ⁷ | ❌ |
| Portable | ❌ | ❌ | ❌ |

¹ Linux/GTK 的剪貼簿答案取決於**工作階段**：`gtk-native` 把介面
（`GtkClipboard`）連結進來，還需要帶有 seat 的顯示服務；所以該旗標 = `gtk-native`
**且** 當前在 GTK 主執行緒能取得顯示剪貼簿。沒有 `gtk-native` 時（以及在所有純狀態後端上），
`set_clipboard_text` 寫的是**行程內**記錄 —— 在函式庫內有用，但其它應用程式看不到，
因此該旗標為 `false`，而不是一個宿主會誤信的承諾。

² 行動端的答案是**執行期**的：只有宿主完成握手後該旗標才為 `true`
（iOS：編譯進 UIKit FFI；Android：`JavaVM` 已保存**且** `Activity` 的 `Context` 已附加）。
在此之前，行程內記錄是本行程唯一能觸及的剪貼簿，旗標也如實如此回答。

³ HarmonyOS 在 OpenHarmony 目標上連結 SDK 的 `libpasteboard`/`libudmf`；
宿主建置編譯的是惰性替身，因此報 `false`。

⁵ Wayland 綁定 `wl_data_device` 後回報宿主剪貼簿；外部開啟交給 `xdg-open`，
旗標不保證系統已安裝處理程式。

⁶ Android 的非同步檔案選擇器取決於 JNI 宿主就緒狀態。

⁷ 瀏覽器建置可以請求 `window.open`，非瀏覽器預覽不支援。

⁴ Windows 與 macOS 把選擇器當作**建置**事實回報：後端呼叫 `GetOpenFileNameW` /
`SHBrowseForFolderW` 與 `NSOpenPanel` / `NSSavePanel`，而任何「叫不出來」的情況
都在每次呼叫時以 `Err(Unavailable)` 回報，而不是由旗標事先否定。

- **宿主剪貼簿**（`clipboard`）：複製的內容能否離開本行程。讀取請用
  [`clipboard_text()`](../api-reference/functions.md)，它把「沒有文字」與空字串分開。
- **外部開啟**（`open_external`）：後端能否把 URL 或路徑交給宿主預設處理器。請呼叫
  [`Platform::open_external`]，而不是自己 spawn `open` / `xdg-open` / `cmd` —— 它在一處
  拒絕形如選項的目標，並把「沒有安裝處理器」與「請求被拒絕」分開回報。

- **檔案選擇器**（`file_dialog`）：後端能否叫出**作業系統自帶**的選擇器並回傳一個路徑。
  請呼叫 [`choose_path`](../api-reference/functions.md)（或它的三個具名形式 `open_path` /
  `save_path` / `select_directory`），而不是自己畫一份清單。`Ok(Some(path))` 是選取，
  `Ok(None)` 是取消 —— 這是一次完整的互動而不是錯誤 —— `Err(Unavailable)` 表示**本次工作階段**
  叫不出來（沒有顯示服務，或不在允許的執行緒上），`Err(Unsupported)` 表示該後端沒有，
  正是你正在讀的這個旗標。

  **這是一項服務，而不是 [`FileDialog`](../api-reference/widgets.md) 控件。** 兩者都存在，
  回答的是不同問題。`FileDialog` 是本 crate 繪製、由**宿主**填入的控件：它自身沒有目錄清單，
  因此當宿主已有一份檔案清單（工程樹、最近檔案）時它是正確選擇。`choose_path` 問的是平台，
  由平台自己去瀏覽檔案系統，因此當宿主沒有清單時它是正確選擇。本章早先的版本說沒有這種能力，
  原因是它把「有沒有選擇器控件」與「能不能讓作業系統替我瀏覽」當成同一個問題；這兩者不同，
  而這個旗標就是把第二個問題在呼叫之前變得可回答。

---

## 2. `Platform` Trait — 通用合約

`Platform` trait 定義了後端必須提供的**六個必要方法** —— 繪製面、事件迴圈與生命週期。其餘所有方法都有誠實的預設實作：對宿主缺少的能力回報 `UnsupportedOnWidget` / `None`，而不是回報成功卻未實際生效的寫入。

```rust
use rust_widgets::platform::{Platform, PlatformCapabilities};

fn inspect_backend(platform: &dyn Platform) {
    println!("Backend: {}", platform.backend_name());
    println!("Family:  {:?}", platform.family());

    let caps: PlatformCapabilities = platform.capabilities();
    println!("DPI scaling:    {}", caps.dpi_scaling);
    println!("IME:            {}", caps.ime);
    println!("Accessibility:  {}", caps.accessibility);
    println!("Native menus:   {}", caps.native_menu);
    println!("File chooser:   {}", caps.file_dialog);
    println!("Clipboard:      {}", caps.clipboard);
    println!("Open external:  {}", caps.open_external);
}
```

### Widget 建立方法（子集）

| 方法 | Widget | 簽名 |
|--------|--------|-----------|
| `create_window` | Window | `(title, x, y, w, h) -> ObjectId` |
| `create_button` | Button | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_checkbox` | CheckBox | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_line_edit` | LineEdit | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_label` | Label | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_radio_button` | RadioButton | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_slider` | Slider | `(parent, x, y, w, h) -> ObjectId` |
| `create_progress_bar` | ProgressBar | `(parent, x, y, w, h) -> ObjectId` |
| `create_combo_box` | ComboBox | `(parent, x, y, w, h) -> ObjectId` |
| `create_list_box` | ListBox | `(parent, x, y, w, h) -> ObjectId` |
| `create_panel` | Panel | `(parent, x, y, w, h) -> ObjectId` |
| `create_menu_bar` | MenuBar | `(parent, x, y, w, h) -> ObjectId` |
| `create_menu` | Menu | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_tool_bar` | ToolBar | `(parent, x, y, w, h) -> ObjectId` |
| `create_status_bar` | StatusBar | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_message_box` | MessageBox | `(parent, title, text, x, y, w, h) -> ObjectId` |
| `create_file_dialog` | FileDialog | `(parent, x, y, w, h) -> ObjectId` |
| `create_color_dialog` | ColorDialog | `(parent, x, y, w, h) -> ObjectId` |
| `create_font_dialog` | FontDialog | `(parent, x, y, w, h) -> ObjectId` |
| `create_spin_box` | SpinBox | `(parent, x, y, w, h) -> ObjectId` |
| `create_list_view` | ListView | `(parent, x, y, w, h) -> ObjectId` |
| `create_scroll_area` | ScrollArea | `(parent, x, y, w, h) -> ObjectId` |

常見 widget 變異方法：`show_widget`、`hide_widget`、`set_widget_geometry`、`set_widget_text`、`get_widget_text`、`set_widget_enabled`、`is_widget_enabled`、`set_widget_visible`、`is_widget_visible`、`set_widget_ime_enabled`、`is_widget_ime_enabled`、`set_widget_accessibility_name`、`get_widget_accessibility_name`。

---

## 3. `BackendState<K>` — 執行緒安全的 HashMap 狀態儲存

`BackendState<K>` 是一個執行緒安全、可序列化的狀態儲存，用於狀態驅動的後端（Android、iOS、WASM、Harmony、Embedded）。它在 `Mutex` 防護下儲存 widget 記錄、選單事件、widget 觸發事件、剪貼簿文字以及拖放事件。

```rust
use rust_widgets::platform::state::BackendState;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum MyKind { Button, Label }

let state = BackendState::<MyKind>::new();

// 建立一個 widget；回傳自動遞增的 ObjectId
let id = state.create_widget(MyKind::Button, "Click Me", 0, 0, 120, 32);

// 查詢 widget 狀態
assert!(state.contains_widget(id));
assert_eq!(state.kind_of(id), Some(MyKind::Button));
assert!(state.is_kind(id, MyKind::Button));
assert_eq!(state.text(id), "Click Me");

// 變異 widget 狀態
state.set_visible(id, false);
state.set_geometry(id, 10, 20, 200, 40);
state.set_text(id, "Updated");
state.set_enabled(id, false);
state.set_ime_enabled(id, true);
state.set_accessibility_name(id, "Submit button");
```

### 事件佇列

`BackendState` 維護內部佇列，用於選單、widget 觸發、剪貼簿及拖放事件：

```rust
// 選單事件
state.push_menu_event(item_id);
while let Some(id) = state.pop_menu_event() {
    println!("Menu item {} triggered", id);
}

// 型別化 widget 觸發事件
state.inject_widget_trigger_event(widget_id, WidgetTriggerKind::Clicked);
while let Some(event) = state.pop_widget_trigger_event() {
    match event.kind {
        WidgetTriggerKind::Clicked => { /* 處理點擊 */ }
        WidgetTriggerKind::ValueChanged => { /* 處理變更 */ }
        _ => {}
    }
}

// 剪貼簿
state.set_clipboard_text("Hello clipboard");
let text = state.clipboard_text();
```

---

## 4. 執行時期後端選擇

後端選擇在編譯時期進行，並在執行時期自動偵測：

### 編譯時期選擇

```rust
// src/platform/runtime.rs — 按目標進行條件編譯。
//
// 注意一個後端是「為了什麼」被選中的：它的繪製面與事件迴圈。它絕不是因為
// 「能建立哪些控件」而被選中，因為每個後端繪製的都是同一套 Rust 自繪控件。

#[cfg(all(target_os = "windows", not(feature = "embedded")))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(WindowsPlatform::new())
}

#[cfg(all(target_os = "macos", not(feature = "embedded")))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(SelectedMacOSPlatform::new())  // Dispatches to objc2 or cocoa
}

#[cfg(all(target_os = "linux", not(feature = "embedded"), feature = "linux-wayland"))]
fn create_native_platform() -> Box<dyn Platform> {
    if is_wayland_session() {
        Box::new(WaylandPlatform::new())
    } else {
        Box::new(LinuxPlatform::new())
    }
}

// No OS matched: an in-memory surface with no host behind it. This is a
// supported backend, not an error — it is what makes `mini` testable.
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(PortablePlatform::new())
}
```

### 控件從哪裡來

由於後端已不再建立控件，要取得一個控件必須透過 control backend / factory，而不是 `Platform`：

```rust
use rust_widgets::widget::WidgetFactory;
use rust_widgets::core::Rect;

let factory = WidgetFactory::new_with_defaults();
let mut button = factory
    .create("button", Rect::new(10, 10, 100, 30), "OK")
    .expect("button is a registered widget kind");

// Properties are read and written through the same contract, whatever the OS.
let label = factory.read_property(button.as_ref(), "text")?;
factory.write_property(button.as_mut(), "text", "Save".into())?;
# Ok::<(), rust_widgets::CapabilityAccessError>(())
```

請優先使用這個通用屬性 API。每個控件都自行實作 `WidgetProperties`，因此存在的屬性在每個平台都能以相同方式讀取與寫入 —— 呼叫端不需要任何依作業系統分支的 `if`/`else`。

### 全域單例

平台後端儲存在 `OnceLock` 單例中，首次存取時初始化：

```rust
use rust_widgets::platform;

// 初始化、執行、結束
platform::init();
platform::run();
platform::quit();

// 查詢能力
let caps = platform::capabilities();

// 取得 DPI 縮放因子
let dpi = platform::dpi_scale_factor();

// 檢查執行時期 GUI 模式
match platform::runtime_gui_mode() {
    RuntimeGuiMode::NativeInteractive => println!("以原生視窗執行"),
    RuntimeGuiMode::PreviewOrStub => println!("以預覽/存根模式執行"),
}
```

---

## 5. 裝置類別與觸控目標

可用的裝置類別定義在 `TouchTargetSize` 中，目前建置屬於哪一類由 platform 層回答（呼叫方不做 OS 嗅探）。

```rust
use rust_widgets::core::Size;
use rust_widgets::platform::profile::recommended_touch_target;

// 目前建置屬於哪一類：Phone (mobile)、Tablet、Desktop 或 Embedded。
let class = recommended_touch_target();

// 建議的最小目標尺寸與間距（邏輯像素）。
let target = class.dimensions();
let spacing = class.spacing();
println!("目標 {}x{}，間距 {}", target.width, target.height, spacing);

// 只擴大命中測試區域，視覺幾何不變。
let hit = rect.expand_to_touch_target(target);

// 佈局也可以擴大子項（由呼叫方鉗制到父矩形）。
let child = rust_widgets::layout::grow_to_min_touch_size(child_rect, target);

// 同一事實的主題／控制項側入口。
let minimum_hit = rust_widgets::widget::metrics::minimum_hit_size();
```

### 觸控目標尺寸

| 類別 | 目標 | 間距 | 典型裝置 |
|-------|:---:|:---:|-------------|
| `TouchTargetSize::Desktop` | 32×32 | 8px | 滑鼠 + 鍵盤，可選觸控 |
| `TouchTargetSize::Tablet` | 44×44 | 12px | 觸控優先的大螢幕 |
| `TouchTargetSize::Phone` | 48×48 | 16px | 單手觸控 |
| `TouchTargetSize::Embedded` | 40×40 | 10px | 專用硬體 |
| `TouchTargetSize::Projection` | 24×24 | 6px | 遙控器導航（`projection` 特性） |

`LayoutContext::min_touch_size` 預設取同一個值，因此佈局與控制項自身的命中區域不會互相矛盾。

### 環境偏好

縮放與動效偏好來自已安裝的環境快照：

```rust
use rust_widgets::style::environment::environment;

let env = environment();
let text_scale = env.effective_text_scale();    // 鉗制在 0.25..=8.0
let layout_scale = env.effective_layout_scale();
let reduced_motion = env.prefers_reduced_motion();
```

高對比度是主題設定，不是環境欄位：

```rust
use rust_widgets::style::HighContrastMode;
use rust_widgets::theme::global_theme_manager;

global_theme_manager().set_high_contrast(HighContrastMode::WhiteOnBlack);
```

---

## 6. 剪貼簿系統

### `RichClipboardBackend` Trait

每個平台可以實作豐富的剪貼簿支援，包括文字、HTML、RTF、圖片和檔案清單：

```rust
use rust_widgets::platform::clipboard::{
    RichClipboardBackend, ClipboardContent, MockClipboard,
};

// 使用 MockClipboard 進行測試
let clip = MockClipboard::new();

// 設定純文字
clip.set_contents(ClipboardContent::Text("Hello".into()));

// 設定 HTML 並附帶純文字備援
clip.set_contents(ClipboardContent::Html {
    html: "<b>bold</b>".into(),
    plain: "bold".into(),
});

// 檢查格式支援
assert!(clip.has_format("text/plain"));
assert!(!clip.has_format("text/html"));

// 取得內容
if let Some(content) = clip.get_contents() {
    match content {
        ClipboardContent::Text(t) => println!("Text: {}", t),
        ClipboardContent::Html { html, plain } => println!("HTML: {}, Plain: {}", html, plain),
        ClipboardContent::Rtf(data) => println!("RTF: {} bytes", data.len()),
        ClipboardContent::Image { width, height, .. } => println!("Image: {}×{}", width, height),
        ClipboardContent::Files(paths) => println!("Files: {:?}", paths),
    }
}
```

### 平台剪貼簿整合

`Platform` trait 的 `clipboard_backend()` 回傳 `Option<&dyn RichClipboardBackend>`。
Wayland 即使沒有宿主通道也會回傳 rich clipboard 物件，宿主服務是否可用應查看
`capabilities().clipboard`；WASM、portable 與未編入對應平台通道的建置回傳 `None`。
各後端支援的格式不同，應按所需格式檢查，不能假定集合相同。

分支前需要知道兩個宿主事實：Linux/GTK 除了要開啟 feature，還需要能取得*顯示*服務；行動端需要宿主已完成握手（iOS：編譯進 UIKit FFI；Android：`JavaVM` + `Activity` 的 `Context`）。

```rust
let platform = rust_widgets::platform::get_platform();

// 透過 Platform trait 使用純文字
platform.set_clipboard_text("Copied text");
let text = platform.get_clipboard_text();

// 透過後端使用豐富內容
if let Some(backend) = platform.clipboard_backend() {
    backend.set_clipboard_html("<h1>Title</h1>", "Title");
    backend.set_clipboard_image(&rgba_data, 64, 64);
}
```

---

## 7. 拖放（Drag & Drop）

```rust
use rust_widgets::platform::types::DropEvent;

// 從來源 widget 開始拖曳操作
platform.begin_drag(source_id, "text/plain", b"Dragged text");

// 輪詢放置事件
while let Some(event) = platform.poll_drop_event() {
    println!("Source:  {}", event.source_widget_id);
    println!("Target:  {}", event.target_widget_id);
    println!("MIME:    {}", event.mime);
    println!("Payload: {} bytes", event.payload.len());
}

// 程式化注入（用於測試）
platform.inject_drop_event(DropEvent {
    source_widget_id: 1,
    target_widget_id: 2,
    mime: "text/plain".into(),
    payload: b"test".to_vec(),
});
```

`BackendState` 提供相同操作：

```rust
state.begin_drag(src_id, "text/plain", payload);
if let Some(event) = state.pop_drop_event() {
    // 處理放置
}
state.inject_drop_event(event);
```

> **範圍。** 這裡的拖放是**應用程式內**拖放。各後端把拖曳記錄在 `BackendState`，但都不建立作業系統級
> 拖曳所需的原生物件（Windows 的 `IDropSource`/`IDropTarget`，經由
> `DoDragDrop`/`RegisterDragDrop`；其他桌面平台對應的 pasteboard/XDND 物件）。因此，從桌面拖入
> 的檔案不會以 `DropEvent` 的形式到達。接管作業系統級拖曳的宿主仍可透過
> `inject_drop_event` 投遞結果——這是受支援的擴充點。

---

## 8. IME 系統

IME 橋接器提供東亞語言輸入的輸入法編輯器整合。

### `ImeBridge` Trait

```rust
use rust_widgets::platform::ime::{
    ImeBridge, ImeComposition, ImeCandidatePosition, MockImeBridge,
};

let bridge = MockImeBridge::new();

// Widget 獲得輸入焦點
bridge.focus_in(text_edit_id);

// 更新組字預覽（預編輯文字）
bridge.set_composition(&ImeComposition {
    text: "nihao".into(),
    cursor_position: 5,
    selection_length: 0,
});

// 提交最終文字
bridge.commit_text("你好");

// 定位候選視窗
bridge.set_candidate_window_position(ImeCandidatePosition { x: 100, y: 200 });

// Widget 失去焦點
bridge.focus_out(text_edit_id);

assert_eq!(bridge.focused_widget(), None);
```

### 平台 IME 後端

| 平台 | 實作 | 模組 |
|----------|---------------|--------|
| Linux | IBus 整合 | `platform::ime_linux` |
| macOS | `NSTextInputContext` | `platform::ime_macos` |
| Windows | TSF (文字服務框架) | `platform::ime_windows` |

`Platform` trait 公開 `ime_bridge() -> Option<&dyn ImeBridge>`：

```rust
let platform = rust_widgets::platform::get_platform();
if let Some(bridge) = platform.ime_bridge() {
    if bridge.is_active() {
        bridge.focus_in(widget_id);
    }
}
```

---

## 9. 無障礙（Accessibility）

### `A11yTree` — 跨平台無障礙節點樹

無障礙系統追蹤 28 種語意角色，並支援螢幕閱讀器導航。

```rust
use rust_widgets::platform::accessibility::{
    A11yTree, A11yNode, A11yState, A11yRole, A11yProvider,
};

let mut tree = A11yTree::new();

// 註冊一個 widget 節點
let node = A11yNode::new(
    42,
    A11yState {
        role: A11yRole::Button,
        label: "Submit".into(),
        enabled: true,
        ..Default::default()
    },
);
tree.register_node(node);

// 按角色查詢
let buttons = tree.find_by_role(A11yRole::Button);
for id in &buttons {
    if let Some(node) = tree.get(*id) {
        println!("Found button: {}", node.state.label);
    }
}

// 焦點導航
tree.focus_next();
tree.focus_previous();

// 動態查詢
let query_results = tree.query(|node| {
    node.state.role == A11yRole::Button && node.state.enabled
});
```

### A11yRole 列舉（28 種角色）

`Unknown` • `Button` • `Label` • `TextField` • `CheckBox` • `RadioButton` • `Slider` • `ProgressBar` • `List` • `Table` • `Image` • `Link` • `Heading` • `Paragraph` • `Group` • `Window` • `Dialog` • `Menu` • `MenuItem` • `Tab` • `Switch` • `Alert` • `ComboBox` • `SpinButton` • `StatusBar` • `ToolTip` • `Tree`

角色會自動對應到平台特定角色：`NSAccessibilityRole`（macOS）、UIA 控制項類型（Windows）和 AT-SPI 角色（Linux）。

### `A11yProvider` Trait

```rust
pub trait A11yProvider {
    fn register_widget(&mut self, id: ObjectId, role: A11yRole, label: &str);
    fn unregister_widget(&mut self, id: ObjectId);
    fn update_widget_state(&mut self, id: ObjectId, state: A11yState);
    fn announce(&self, message: &str);
    fn focus_next(&mut self) -> Option<ObjectId>;
    fn focus_previous(&mut self) -> Option<ObjectId>;
    fn tree(&self) -> &A11yTree;
    fn tree_mut(&mut self) -> &mut A11yTree;
}
```

### `AccessibilityBridge` Trait（平台層級）

```rust
pub trait AccessibilityBridge {
    fn set_accessibility_name(&self, id: ObjectId, name: &str);
    fn accessibility_name(&self, id: ObjectId) -> String;
    fn notify_name_changed(&self, id: ObjectId);
    fn notify_value_changed(&self, id: ObjectId);
    fn notify_state_changed(&self, id: ObjectId);
    fn notify_focus_changed(&self, id: ObjectId);
    fn set_aria_properties(&self, id: ObjectId, properties: AriaProperties);
}
```

將焦點管理連結到無障礙系統：

```rust
use rust_widgets::platform::wire_focus_manager_to_a11y;
use rust_widgets::event::focus::FocusManager;

let mut fm = FocusManager::new();
wire_focus_manager_to_a11y(&mut fm);
// 焦點變更現在會轉發到平台無障礙橋接
```

### 平台無障礙模組

| 平台 | 模組 | 橋接器 |
|----------|--------|--------|
| macOS | `platform::accessibility::macos` | NSAccessibility |
| Windows | `platform::accessibility::windows` | UIAutomation |
| Linux | `platform::accessibility::linux` | AT-SPI（透過 zbus） |

---

## 10. 選單系統

```rust
use rust_widgets::platform::get_platform;

let platform = get_platform();

// 建立附加到視窗的選單列
let menu_bar = platform.create_menu_bar(window_id, 0, 0, 800, 24);
platform.attach_menu_bar_to_window(window_id, menu_bar);

// 建立子選單
let file_menu = platform.create_menu(menu_bar, "File", 0, 0, 60, 24);

// 新增選單項目
let new_id = platform.menu_add_item(file_menu, "New", Some("Ctrl+N"));
let open_id = platform.menu_add_item(file_menu, "Open...", Some("Ctrl+O"));
platform.menu_add_item(file_menu, "Save", Some("Ctrl+S"));

// 輪詢選單觸發
while let Some(triggered_id) = platform.poll_menu_triggered() {
    if triggered_id == new_id {
        println!("New file");
    } else if triggered_id == open_id {
        println!("Open file");
    }
}

// 程式化注入（用於測試）
platform.inject_menu_trigger(new_id);

// 輪詢型別化 widget 觸發
while let Some(trigger) = platform.poll_widget_trigger_event() {
    match trigger.kind {
        WidgetTriggerKind::Clicked => { /* 處理點擊 */ }
        WidgetTriggerKind::ValueChanged => { /* 處理數值變更 */ }
        WidgetTriggerKind::SelectionChanged => { /* 處理選擇變更 */ }
        WidgetTriggerKind::Closed => { /* 處理關閉 */ }
        WidgetTriggerKind::Unknown => { /* 後備處理 */ }
    }
}
```

### `WidgetTriggerKind` 列舉

| 變體 | 數值 | 說明 |
|---------|:---:|-------------|
| `Unknown` | 0 | 無具體觸發語意 |
| `Clicked` | 1 | 主要啟用（按鈕點擊、核取方塊切換） |
| `ValueChanged` | 2 | 有狀態數值變更（文字編輯、滑桿） |
| `SelectionChanged` | 3 | 當前選擇更新（下拉式、清單、樹狀、表格） |
| `Closed` | 4 | Widget/視窗關閉的生命週期觸發 |

---

## 11. 能力協商（Capability Negotiation）

`CapabilityContract` 系統在原生桌面設定檔與受限的嵌入式設定檔之間協商執行時期能力。

### `PlatformCapabilities` 旗標

```rust
pub struct PlatformCapabilities {
    pub dpi_scaling: bool,           // 高 DPI 支援
    pub ime: bool,                   // IME 整合
    pub accessibility: bool,         // 無障礙橋接
    pub native_menu: bool,           // 原生選單支援
    pub typed_widget_trigger: bool,  // 型別化 widget 事件
    pub clipboard: bool,             // 宿主剪貼簿
    pub open_external: bool,         // 把 URL/路徑交給宿主處理器
}
```

### `NativeCapabilityContract`

由具備桌面能力的執行時期（Windows、macOS、Linux）使用。

這是 `PlatformCapabilities` 的**型別別名**，而非另一個獨立的 struct。它帶有相同的旗標，而且必須如此：否則協商結果與後端自身的回報可能會互相矛盾，而新加入的能力可能被加入到其中一邊、卻被另一邊默默丟掉。之所以保留這個名稱，是因為它是協商 API 的詞彙（`CapabilityContract::Native(..)`、`Platform::native_capability_contract`）；由於它是別名，兩者可互換使用，也不存在任何可能寫錯的轉換。

| 欄位 | 說明 |
|-------|-------------|
| `dpi_scaling` | 感知 DPI 的幾何和文字 |
| `ime` | 輸入法編輯器支援 |
| `accessibility` | 螢幕閱讀器橋接 |
| `native_menu` | 平台原生選單列 |
| `typed_widget_trigger` | 型別化觸發事件 |
| `clipboard` | 有宿主剪貼簿（不只是行程內緩衝） |
| `open_external` | 能把 URL/路徑交給宿主預設處理器 |

### `EmbeddedCapabilityContract`

由嵌入式/受限執行時期使用：

| 欄位 | 說明 |
|-------|-------------|
| `fixed_dpi` | 固定 DPI 縮放因子 (1.0) |
| `low_memory_mode` | 預期低記憶體行為 |
| `typed_widget_trigger` | 型別化觸發事件 |

### 協商

```rust
use rust_widgets::platform::{negotiate_capability_contract, CapabilityContract};
use rust_widgets::core::RuntimeProfile;

let contract = negotiate_capability_contract(RuntimeProfile::Full);
match contract {
    CapabilityContract::Native(native) => {
        println!("DPI scaling:   {}", native.dpi_scaling);
        println!("IME:           {}", native.ime);
        println!("Accessibility: {}", native.accessibility);
        println!("Native menus:  {}", native.native_menu);
    }
    CapabilityContract::Embedded(embedded) => {
        println!("Fixed DPI:       {}", embedded.fixed_dpi);
        println!("Low memory mode: {}", embedded.low_memory_mode);
    }
}
```

當平台後端未發布合約時，會提供備援合約，確保在所有環境中都有確定性行為。

---

## 12. 螢幕上鍵盤（行動裝置）

> **本節先前記錄的是 `rust_widgets::platform::virtual_keyboard::{VirtualKeyboard, KeyboardNotch, KeyboardState}`。**
> crate 中**不存在**該模組 —— 它在 2.0.0 之前就已被移除（見
> [`docs/MIGRATION_GUIDE.md`](../../../docs/MIGRATION_GUIDE.md)，其中把
> `platform::virtual_keyboard::VirtualKeyboard` 列為已刪除）。先前給出的範例**無法編譯**。
> 下文已更換為真實存在的 API。

本函式庫**不負責**螢幕上鍵盤。軟體鍵盤是宿主的職責：iOS 與 Android 透過系統顯示與隱藏它，
平台層只把由此產生的事實報告出來，供佈局程式碼回應。可觀測的入口是輸入法（IME）契約
加上後端報告的能力集：

```rust
use rust_widgets::platform::{backend_name, capabilities, get_platform};

// 詢問後端是什麼。呼叫方程式碼裡沒有 `cfg(target_os)`：答案是一個執行期事實。
println!("backend: {}", backend_name());

// 觸控裝置上的文字輸入走輸入法入口。每個後端實作 `ImeBridge` trait
// （見 `src/platform/ime.rs`）；宿主透過平台的 IME 入口驅動組字過程，
// 而不是透過一個本函式庫不得不憑空發明的「鍵盤生命週期物件」。
let _ = get_platform();

// 能力是後端報告的事實，因此同一份呼叫方程式碼在每個平台上都能執行並在執行期自適應。
let caps = capabilities();
println!("ime: {}", caps.ime);
```

注意：文字輸入應檢查的能力項是 `ime`；**沒有**單獨的「軟體鍵盤」旗標 —— 鍵盤是硬體還是
螢幕上的，是宿主的事情；而 *輸入法組字* 才是本函式庫支援的部分。

---

## 13. 平台特定後端概覽

### Linux

```rust
// 自動偵測 Wayland 與 X11/GTK
#[cfg(all(target_os = "linux", feature = "linux-wayland"))]
fn is_wayland_session() -> bool {
    std::env::var("WAYLAND_DISPLAY").is_ok()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|t| t.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false)
}
```

### macOS（objc2 橋接）

`macos_objc2` 模組提供現代的 Objective-C 橋接。`SelectedMacOSPlatform` 根據功能標誌分派到適當的後端。

### Windows

`WindowsPlatform` 提供完整的 Win32 API 整合，包括原生視窗、剪貼簿、拖放以及透過 UIAutomation 的無障礙支援。

### 行動裝置（iOS / Android）

狀態驅動後端（`IosMobilePlatform`、Android JNI 橋接）使用 `BackendState<K>` 進行 widget 管理。Android JNI 橋接公開用於建立檢視的原生方法。

```rust
#[cfg(feature = "mobile-api")]
rust_widgets::platform::mobile_attach_to_native_view(native_handle);
let name = rust_widgets::platform::mobile_backend_name();
```

### WASM / 嵌入式

兩者都使用基於 `BackendState` 的狀態管理。嵌入式目標透過 `mini` 功能標誌支援 `no_std`，並使用競技場分配的集合。

---

## 14. 跨平台模式

### 功能標誌控制的平台程式碼

```rust
#[cfg(target_os = "linux")]
fn platform_specific_setup() { /* GTK 初始化 */ }

#[cfg(target_os = "macos")]
fn platform_specific_setup() { /* NSApplication 初始化 */ }

#[cfg(target_os = "windows")]
fn platform_specific_setup() { /* CoInitialize */ }
```

### 執行時期查詢後端身份

請優先使用 `runtime_gui_mode()`，**不要**手寫 `match platform.backend_name()`。
名字是後端自己挑的字串，改名時不會有任何東西編譯失敗，於是手寫的 match 會靜默變舊。
`runtime_gui_mode()` 回答的才是你真正想問的那個問題。

```rust
use rust_widgets::{runtime_gui_mode, RuntimeGuiMode};

if runtime_gui_mode() == RuntimeGuiMode::PreviewOrStub {
    // 這個組建不會建立視窗：不是由宿主負責呈現，就是原生工具鏈沒編進來。
    // 請明確告知使用者，而不是留給他們一份進度日誌正常、卻看不到視窗的執行。
}
```

確實需要身份本身時（診斷輸出、問題回報）就讀出來列印，
但**不要**拿它做能力判斷 —— 能力判斷的權威查詢是 `capabilities()`：

```rust
let platform = rust_widgets::platform::get_platform();
let caps = platform.capabilities();
println!("backend={} family={:?}", platform.backend_name(), platform.family());
println!(
    "dpi={} ime={} a11y={} native_menu={}",
    caps.dpi_scaling, caps.ime, caps.accessibility, caps.native_menu
);
```

截至本修訂，各個名字如下：

| 後端 | `backend_name()` |
|---|---|
| Windows | `WindowsPlatform` |
| macOS（cocoa-legacy） | `cocoa` |
| macOS（objc2 預覽） | `macos-objc2-preview` |
| Linux/GTK | `gtk`（未啟用 `gtk-native` 時為 `linux-state-backend`） |
| Linux/Wayland | `wayland` |
| iOS | `ios-state-backend` |
| Android | `android-state-backend`（JNI 行動預覽為 `android-mobile`） |
| HarmonyOS | `harmony-state-backend` |
| WASM | `wasm-state-backend` |
| Portable / `mini` | `portable` |

> 本節早先的版本 match 的是 `"harmony-desktop"`，該名字已不存在 —— 後端改名為
> `harmony-state-backend`，因為舊名字聲稱了一個它並不執行的 *desktop* 分類
> （HarmonyOS 才是它存在的那個行動 OS）。當時沒有任何東西編譯失敗。
> 這就是「請改用 `runtime_gui_mode()`」的全部論據。

### 將無障礙系統連結到焦點管理器

```rust
use rust_widgets::platform::wire_focus_manager_to_a11y;
use rust_widgets::event::focus::FocusManager;

let mut fm = FocusManager::new();
wire_focus_manager_to_a11y(&mut fm);
// 所有焦點變更現在都會轉發到平台無障礙橋接
```

### 完整的跨平台初始化

```rust
use rust_widgets::platform;
use rust_widgets::platform::profile::recommended_touch_target;
use rust_widgets::core::RuntimeProfile;

fn main() {
    let class = recommended_touch_target();
    println!("執行於 {:?} 裝置類別", class);

    platform::init();

    let caps = platform::capabilities();
    if caps.ime {
        println!("IME support: enabled");
    }

    if let Some(bridge) = platform::get_platform().accessibility_bridge() {
        println!("Accessibility bridge: available");
    }

    let contract = negotiate_capability_contract(RuntimeProfile::Full);
    println!("Capability contract: {:?}", contract);

    // ... 建立視窗、widget ...

    platform::run();
}
```
