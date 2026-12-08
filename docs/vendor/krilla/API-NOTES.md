# krilla API メモ（0.8.2）

- 流れ: `Document::new()` → `document.start_page_with(PageSettings::from_wh(w, h)?)` → `page.surface()` で描く → `surface.finish()` → `page.finish()` → `document.finish() -> KrillaResult<Vec<u8>>`。
- 単位はポイント（1/72 インチ）。EMU からの変換: `pt = emu / 12700`。
- 描画（`Surface`）:
  - `set_fill(Option<Fill>)` / `set_stroke(Option<Stroke>)` → `draw_path(&Path)`（`geom::PathBuilder` で作る）
  - `push_transform(&Transform)` … `pop()`
  - `draw_image(Image, Size)`
  - **文字は `draw_glyphs` を使う**（`draw_text` は krilla 自身が文字を配置するので使わない。配置は parley の結果をそのまま渡す）:
    ```rust
    pub fn draw_glyphs(&mut self, start: Point, glyphs: &[impl Glyph], font: Font,
                       text: &str, font_size: f32, outlined: bool)
    ```
    `text` と各グリフの `text_range` から ToUnicode が作られ、PDF の文字が検索・コピーできる（AC-014）。`outlined = false` で埋め込みフォントのまま描く。
- `Font::new(data: Data, index: u32) -> Option<Font>`。フォントは使った分だけ自動で部分埋め込みされる。
- 自前のグリフ型に `text::Glyph` トレイトを実装する（`glyph_id`・`text_range`・`x_advance(size)`・`x_offset(size)`・`y_offset(size)`・`y_advance(size)`・`location`）か、`KrillaGlyph::new(..)` を使う。advance・offset は「フォントサイズ1あたり」ではなく、引数の size に対する値を返す点に注意（ソースの `text/glyph/mod.rs` を確認）。
- グリフの値（`x_offset` など）は krilla がサイズ 1 でも問い合わせるので、サイズに比例する値を返すこと。固定値を返すと文字が消える（M2-T02 で判明）。

## PDF のしおり（outline）（WR-M0-4d、2026-12-08。行は krilla-0.8.2 のソース）

- `krilla::outline::{Outline, OutlineNode}`（interchange/outline.rs:101-175）、`krilla::destination::XyzDestination::new(page_index, Point)`（interactive/destination.rs:121、ページは0始まり、点はポイントで左上原点）。`Document::set_outline(outline)`（document.rs:105）を `finish()` の前に呼ぶ。
- `OutlineNode::new(String, XyzDestination).with_open(bool)`、子は `push_child`。日本語の見出しは通る。
- **page_index が範囲外だと finish() で panic する**（destination.rs:133-141）。作る前にページ数を確かめる。
