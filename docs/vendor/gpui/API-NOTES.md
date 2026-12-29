# gpui API メモ（v1.29.2 / 2de9e435）

## 構成の変化（古い記憶との違い）
| 古い書き方 | 今の書き方 |
|---|---|
| `gpui::App::new().run(...)` / `Application::new().run(...)` | `gpui_platform::application().run(\|cx: &mut App\| ...)`（プラットフォーム層が別 crate `gpui_platform` に分かれた） |
| `AppContext` を引数に取る | `&mut App`（アプリ全体）、`&mut Context<T>`（エンティティ）、`&mut Window` |
| `cx.new_view(...)` / `View<T>` | `cx.new(\|cx\| T { .. })` が `Entity<T>` を返す |
| `ScrollWheelEvent` / `.on_scroll_wheel(...)` | `ScrollEvent` / `.on_scroll(...)`（旧名は deprecated。`event.delta.pixel_delta(行の高さ)` で px に） |
| ヘッドレスのテスト | `gpui_platform::headless()`、`gpui` の `test-support` 機能 |

- 依存: `gpui` と `gpui_platform` を同じ rev で。`gpui_platform` は `default-features = false, features = ["font-kit", "wayland", "x11"]`（Zed 本体と同じく既定機能を切る。`font-kit` は macOS、`wayland`/`x11` は Linux 用）。

## 最小例（このリポジトリの `crates/ppew-slides/src/main.rs` と同じ形）
```rust
use gpui::{App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};

struct Root;
impl Render for Root {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0x1e1f22)).child("PPEW Slides")
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let _ = cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
            |_, cx| cx.new(|_| Root),
        );
        cx.activate(true);
    });
}
```
- `rgb(u32) -> Rgba` は `const fn` ではない（定数にするなら `Rgba { r, g, b, a }` を直接書く）。
- `cx.open_window(...)` は `Result<WindowHandle<V>>`。ライブラリ側では `unwrap` せず扱う。

## M1 以降で読む examples（固定 rev の `crates/gpui/examples/`）
| 目的 | example |
|---|---|
| 自前の描画（パス・塗り） | `painting.rs`、`paths_bench.rs`、`gradient.rs`、`shadow.rs` |
| 文字入力・IME | `input.rs`、`text.rs`、`text_layout.rs` |
| 長い一覧（スライド一覧） | `uniform_list.rs`、`list_example.rs`、`scrollable.rs` |
| ドラッグ＆ドロップ（並べ替え） | `drag_drop.rs` |
| 画像 | `image/`、`image_loading.rs`、`image_gallery.rs` |
| メニュー・ウィンドウ | `set_menus.rs`、`window.rs`、`window_positioning.rs` |
| テスト | `testing.rs`、`toggle_headless.rs` |
| アニメーション（スライドショー） | `animation.rs`、`opacity.rs` |

API-NOTES にない API を使う前に `crates/gpui/src/` を grep してシグネチャを確かめ、分かったずれは上の対照表に足す。

## 複数のウィンドウと表示先のディスプレイ（M7-T04 で確認、固定 rev のソース）
| やりたいこと | 使う API | 根拠（`~/.cargo/git/checkouts/zed-*/2de9e43/crates/`） |
|---|---|---|
| つながっているディスプレイの一覧 | `cx.displays() -> Vec<Rc<dyn PlatformDisplay>>`（`id()`・`bounds()`・`visible_bounds()`） | `gpui/src/app.rs:1661`、`gpui/src/platform.rs:665` |
| 今のウィンドウがあるディスプレイ | `window.display(cx) -> Option<Rc<dyn PlatformDisplay>>` | `gpui/src/window.rs:3312` |
| 表示先を指定して開く | `WindowOptions { display_id: Some(id), window_bounds: Some(WindowBounds::Fullscreen(b)), focus: false, .. }`（`None` は主ディスプレイ） | `gpui/src/platform.rs:2692`・`2795`、`gpui/src/window.rs:1730`（Fullscreen は開いた後に `toggle_fullscreen`） |
| 開く位置をそのディスプレイの中央に | `Bounds::centered(Some(id), size, cx)` | `gpui/src/geometry.rs:740` |
| 各 OS が `display_id` を使うか | macOS は `MacDisplay::find_by_id` の画面に置く、Windows は `WindowsDisplay::new(display_id)` | `gpui_macos/src/window.rs:1052`、`gpui_windows/src/window.rs:520`、例 `gpui/examples/window_positioning.rs:56` |
| ウィンドウを閉じる | `handle.update(cx, \|_, window, _\| window.remove_window())` | `gpui/src/window.rs:2599`・`7711` |
| 閉じられたことを知る | `cx.on_window_closed(\|cx, id\| ..)` | `gpui/src/app.rs:2867` |

- 結論: 2つのウィンドウに分けて表示先を選べる（D-020 の TBD-006 は A）。2つ目のディスプレイが無いときは B（1ウィンドウ内）。

## 読み上げ（AccessKit。`src/_accessibility.rs`・`window/a11y.rs`・`examples/a11y.rs`）
- 木に載るのは `id` と `role` の両方がある要素だけ。文字の子（`.child("…")`）は名前にならないので `aria_label` を付ける。PPEW では `ppew_ui::a11y::named`。
- 同じ画面で「先祖の id の列＋自分の id」が重なると、debug は落ち、release は黙って捨てる。
- `on_click` があれば読み上げ側の Click は自動で付く。
- テストの窓（`TestPlatform`）は `a11y_init` を持たず、木を作る口が無い（`Window::debug_a11y_tree_json` も有効化されないと空）。テストは名前の記録（`ppew_ui::a11y::capture`）を読む。
- Linux で実物を見る: `xvfb-run` ＋ `dbus-run-session` で `at-spi-bus-launcher` を起こし、`org.a11y.Status` の `IsEnabled` を true にしてアプリを起こし、libatspi（python3-gi）で読む。
