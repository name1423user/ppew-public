# ooxmlsdk API メモ（0.15.0）

## 開く・保存
`PresentationDocument`（`ooxmlsdk::parts::presentation_document`）に次の関数が生成される:
```rust
fn new_with_settings<R: Read + Seek>(reader: R, open_settings: OpenSettings) -> Result<Self, SdkError>
fn new_from_reader_at<R: ReadAt + 'static>(source: R) -> Result<Self, SdkError>
fn new_from_file<P: AsRef<Path>>(path: P) -> Result<Self, SdkError>
fn save<W: Write + Seek>(&self, writer: W) -> Result<(), SdkError>
fn save_as_file<P: AsRef<Path>>(&self, path: P) -> Result<(), SdkError>
fn to_package_bytes(&self) -> Result<Vec<u8>, SdkError>
fn presentation_part(&self) -> ...   // 主部品
```
- `OpenSettings { open_mode, markup_compatibility_process_settings, ignore_calculation_chain_part_relationship }`。
- 部品の型付きの中身は `part.root_element(&doc)` / `root_element_mut(&mut doc)`。生のバイトは `data`・`set_data`。外部の関係は `external_relationships`、リンクは `hyperlink_relationships`。

## 往復保存の性質（README より）
- 部品一覧は先に読み、各部品の中身と型付きの木は**遅延**で読む。保存時、読み込んでいない部品は**元の圧縮データを再利用**する → 触っていない部品はバイト単位で保たれる見込み（POC-002 で確かめる）。
- スキーマの拡張・ワイルドカードの中身は保持される。`mce` 機能で `mc:AlternateContent` を処理（往復保存では処理しない方が安全な可能性。POC-002 で判断）。

## 安全性の注意（AC-023〜025）
- **ooxmlsdk は自分で zip を開き、展開量の上限を持たない。** 人からもらったファイルを直接 `new_from_file` に渡さない。先に `ppew-core::package` で中央ディレクトリを上限つきで検査（合計2GB・1部品512MB・展開率100倍・部品数・部品名の正規化）し、合格したものだけを渡す。
- XML は quick-xml。quick-xml は外部実体を解決しないが、DTD を含む部品を拒否するかどうかは ppew 側で検査する（AC-024）。
- 外部の関係（`TargetMode="External"`）は辿らない（AC-027）。

## 使う前に確かめること
- スライド部品・グラフ部品・埋め込み Excel の辿り方は生成コード（`src/parts/presentation_part.rs`・`slide_part.rs`・`chart_part.rs`・`embedded_package_part.rs`）を grep して確かめる。
