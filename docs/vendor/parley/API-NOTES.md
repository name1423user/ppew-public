# parley API メモ（0.13.0）

- `FontContext`（フォントのデータベース）と `LayoutContext`（作業領域）はアプリで1つずつ作って使い回す。
- `Layout` の作り方は3通り: `layout_cx.ranged_builder(&mut font_cx, text, scale, quantize)`（範囲ごとのスタイル）/ `tree_builder` / `style_run_builder`。文字やスタイルが変わったら作り直す。幅が変わるだけなら `break_all_lines` と `align` をやり直すだけでよい。
- 機能: `std`・`system`（OS のフォント）が既定。**日本語の改行には `complex-scripts` 機能が要る**（無いと CJK は1文字単位で折る）。

```rust
use parley::{FontContext, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};

let mut font_cx = FontContext::new();
let mut layout_cx = LayoutContext::new();
let text = "見出し本文";
let mut b = layout_cx.ranged_builder(&mut font_cx, text, 1.0, true);
b.push_default(StyleProperty::FontSize(16.0));
b.push(StyleProperty::FontWeight(FontWeight::new(600.0)), 0..9); // バイト範囲
let mut layout: Layout<()> = b.build(text);
layout.break_all_lines(Some(300.0));
for line in layout.lines() {
    for item in line.items() {
        if let PositionedLayoutItem::GlyphRun(run) = item { /* グリフ ID と位置を DisplayList へ */ }
    }
}
```
- 範囲はバイト単位（文字単位ではない）。
- フォントの代わり（AC-019）: 同梱の Noto Sans JP は `font_cx.collection.register_fonts(...)` で登録する。正確なシグネチャは `parley-0.13.0/src/` と依存の `fontique` を grep して確かめてから書く。
- 文字の編集補助（カーソル・選択、M3-T03）: `parley::editing`（`PlainEditor` など）。使う前にソースで確かめる。
