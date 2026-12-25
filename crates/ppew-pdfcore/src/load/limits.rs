//! 読み込みの上限（docs/DECISIONS.md D-114）。hayro と lopdf の両方の経路がこの型だけを読む。

const MIB: usize = 1 << 20;

/// 上限の一式。どれも「ちょうど」は通し、超えたら開かない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// 入力ファイルのバイト数。
    pub max_input_bytes: usize,
    /// ストリーム1つの展開後（フィルタ1段ごと）。ページ1枚の内容の合計にも使う。
    pub max_stream_bytes: usize,
    /// 1つの文書の展開後の累計。
    pub max_total_bytes: usize,
    /// オブジェクトストリームの展開後の累計（中身は読み込んで持ち続ける、D-119）。
    pub max_objstm_bytes: usize,
    /// 全ページの内容の展開後の合計（開いている間ずっと残る、D-119）。
    pub max_page_contents_bytes: usize,
    /// 展開後が `ratio_floor_bytes` 以上のストリームの、元の大きさに対する倍率。
    pub max_ratio: usize,
    pub ratio_floor_bytes: usize,
    /// 配列・辞書の入れ子、間接参照の鎖、ページの木の深さ。
    pub max_nesting_depth: usize,
    /// フォーム XObject の呼び出しの入れ子。
    pub max_form_depth: usize,
    pub max_objects: usize,
    /// lopdf が作る値（数・名前・配列・辞書など）の数（`open_lopdf` だけ）。下見の上界と、読み込んだ実数の
    /// 両方に当てる。最悪の形で値1つ約 1 KB なので、500 MB に収まる数（D-120）。
    pub max_values: usize,
    pub max_pages: usize,
    /// 画像1枚の画素数（辞書の宣言）。
    pub max_image_pixels: u64,
    /// 署名に使う .p12 のバイト数（署名 PD-M1-5a）。
    pub max_p12_bytes: usize,
    /// .p12 の署名者の証明書の鎖の長さ。
    pub max_signer_certs: usize,
    /// 検証する署名の数（PD-M1-5b）。
    pub max_signatures: usize,
    /// 署名1つの /Contents（CMS）のバイト数（PD-M1-5b）。
    pub max_signature_bytes: usize,
    /// 1ページから取り出す文字（グリフ）の数。
    pub max_text_chars: usize,
    /// 1ページから取り出す行の数。
    pub max_text_lines: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 128 * MIB,
            max_stream_bytes: 64 * MIB,
            max_total_bytes: 1024 * MIB,
            max_objstm_bytes: 48 * MIB,
            max_page_contents_bytes: 192 * MIB,
            max_ratio: 1000,
            // 白紙のスキャン画像は 1000 倍を超えて縮むので、A4・300dpi（約 26 MiB）までは倍率を問わない
            ratio_floor_bytes: 32 * MIB,
            max_nesting_depth: 64,
            max_form_depth: 16,
            max_objects: 1_000_000,
            max_values: 500_000,
            max_pages: 10_000,
            max_image_pixels: 40_000_000,
            max_p12_bytes: MIB,
            max_signer_certs: 8,
            max_signatures: 64,
            max_signature_bytes: 256 * 1024,
            max_text_chars: 100_000,
            max_text_lines: 5_000,
        }
    }
}
