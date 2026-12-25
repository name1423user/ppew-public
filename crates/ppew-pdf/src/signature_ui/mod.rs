//! 画面の署名（見た目の署名。電子署名とは別）の登録と配置（PD-M4-2b、AC-013、SPEC:125, 158）。ウィンドウに依存しない。
//! 手書き（点列）か画像（PNG・JPEG）を、アプリの設定フォルダに複数登録し、選んでページの矩形に置く。
//! 置くときは追記保存（手書きは `append_ink`、画像は `append_image_stamp`）。
//! 署名の点列・画像は個人情報に近いので、ログ・文言に出さない。
//! 置いたあとの移動・拡大縮小は、ふつうの注釈と同じ（`annotate_ui` の選択・ドラッグ・右下のつまみ）。電子署名の枠は注釈として読まないので動かせない。

use ppew_ui::files::Stamp;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

use ppew_pdfcore::load::{Limits, OpenError};
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, Geometry, MAX_INK_POINTS, MAX_INK_STROKES, SaveError,
    append_image_stamp, append_image_stamp_with_password, append_ink, append_ink_with_password,
    image_size,
};

use ppew_ui::line_input::LineInput;

use crate::annotate_ui::{INK_MIN_DIST, PageGeom, thin};
use crate::autosave::{CHANGED_TEXT, Fail, make_backup, replace};
use crate::sign_cert_ui::ENCRYPTED_TEXT;
use crate::sign_ui::{Drag, MIN_DRAG, is_image_path, read_capped};

pub const NAME_MAX_CHARS: usize = 40;
pub const MAX_SIGNATURES: usize = 30;
pub const INK_WIDTH: f32 = 1.5;

pub const NAME_EMPTY: &str = "署名の名前を入れてください";
pub const NAME_LONG: &str = "署名の名前は40文字までです";
pub const NAME_BAD: &str = "署名の名前に使えない文字があります";
pub const NAME_DUP: &str = "同じ名前の署名がすでにあります";
pub const NO_INK: &str = "署名を書いてください";
pub const TOO_MANY: &str = "登録できる署名は30個までです";
pub const IMAGE_BAD: &str = "画像を読めませんでした。PNG か JPEG（8 ビット）を選んでください";
pub const IMAGE_BIG: &str = "画像のファイルが大きすぎます";
pub const NO_DIR: &str = "署名の保存先を決められませんでした";
pub const STORE_FAILED: &str = "署名を保存できませんでした";
pub const PLACED_TEXT: &str = "署名を置きました";
pub const PLACE_HINT: &str =
    "置きたい所をクリックしてください。ドラッグすると大きさも決められます（Esc で中止）";
/// クリックで置くときの幅と、高さの上限（pt）。
const CLICK_W: f32 = 150.0;
const CLICK_H_MAX: f32 = 100.0;
const INK_CLICK_H: f32 = 60.0;
const BROKEN_PLACE: &str = "署名を置けませんでした。元のファイルは変わっていません";
const BACKUP_FAILED: &str = "元ファイルの控えを作れなかったので、署名を置きませんでした";
const READ_FAILED: &str = "ファイルを読めませんでした";
const MISSING: &str = "登録した署名を読めませんでした";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Windows,
    Other,
}

impl Platform {
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

/// 登録した署名を置くフォルダ（SPEC:158 のアプリ設定フォルダの下）。環境変数は呼ぶ側が読む。
pub fn signatures_dir(
    os: Platform,
    home: Option<&Path>,
    appdata: Option<&Path>,
) -> Option<PathBuf> {
    let base = match os {
        Platform::Mac => home?.join("Library").join("Application Support"),
        Platform::Windows => appdata?.to_path_buf(),
        Platform::Other => home?.join(".config"),
    };
    Some(base.join("PPEWPDF").join("signatures"))
}

pub fn default_dir() -> Option<PathBuf> {
    let env = |k| {
        std::env::var_os(k)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    signatures_dir(
        Platform::current(),
        env("HOME").as_deref(),
        env("APPDATA").as_deref(),
    )
}

/// 署名の名前。前後の空白を除き、1〜40 文字・制御文字なし。
pub fn valid_name(s: &str) -> Result<String, &'static str> {
    let t = s.trim();
    if t.is_empty() {
        Err(NAME_EMPTY)
    } else if t.chars().count() > NAME_MAX_CHARS {
        Err(NAME_LONG)
    } else if t.chars().any(char::is_control) {
        Err(NAME_BAD)
    } else {
        Ok(t.to_string())
    }
}

// ---- 手書き ----

/// 手書きの作成中の線（入れ物の中の座標 px）。
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Pad {
    strokes: Vec<Vec<[f32; 2]>>,
    drawing: bool,
}

impl Pad {
    pub fn strokes(&self) -> &[Vec<[f32; 2]>] {
        &self.strokes
    }

    pub fn point_count(&self) -> usize {
        self.strokes.iter().map(Vec::len).sum()
    }

    pub fn begin(&mut self, p: [f32; 2]) {
        if self.strokes.len() < MAX_INK_STROKES && self.point_count() < MAX_INK_POINTS {
            self.strokes.push(vec![p]);
            self.drawing = true;
        }
    }

    /// 近すぎる点は足さない。上限を超えたら足さない。
    pub fn add(&mut self, p: [f32; 2]) {
        if !self.drawing || self.point_count() >= MAX_INK_POINTS {
            return;
        }
        if let Some(s) = self.strokes.last_mut()
            && s.last().is_none_or(|q| dist(*q, p) >= INK_MIN_DIST * 2.0)
        {
            s.push(p);
        }
    }

    pub fn end(&mut self, p: [f32; 2]) {
        self.end_with(Some(p));
    }

    fn end_with(&mut self, p: Option<[f32; 2]>) {
        if let Some(p) = p {
            self.add(p);
        }
        self.drawing = false;
        // 点だけの線は捨てる（クリックだけで線にならない）。
        if self.strokes.last().is_some_and(|s| s.len() < 2) {
            self.strokes.pop();
        }
    }

    /// 入れ物の外で離した（最後の点は足さない）。
    pub fn end_here(&mut self) {
        self.end_with(None);
    }

    /// 登録した署名の線を読み込む。
    pub fn load(&mut self, strokes: Vec<Vec<[f32; 2]>>) {
        self.strokes = strokes;
        self.drawing = false;
    }

    pub fn clear(&mut self) {
        self.strokes.clear();
        self.drawing = false;
    }

    /// 最後の1本を取り消す。
    pub fn undo(&mut self) {
        self.strokes.pop();
        self.drawing = false;
    }

    /// 保存する形（間引き・原点を左上に寄せる）。線が無ければ `None`。
    pub fn finish(&self) -> Option<Vec<Vec<[f32; 2]>>> {
        let thin_s: Vec<Vec<[f32; 2]>> = self
            .strokes
            .iter()
            .map(|s| thin(s, INK_MIN_DIST))
            .filter(|s| s.len() >= 2)
            .collect();
        let (x0, y0, ..) = bbox(&thin_s)?;
        Some(
            thin_s
                .into_iter()
                .map(|s| s.into_iter().map(|p| [p[0] - x0, p[1] - y0]).collect())
                .collect(),
        )
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// `(最小x, 最小y, 最大x, 最大y)`。点が無い・有限でない点があれば `None`。
fn bbox(strokes: &[Vec<[f32; 2]>]) -> Option<(f32, f32, f32, f32)> {
    let mut it = strokes.iter().flatten().peekable();
    it.peek()?;
    let mut b = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for p in it {
        if !p[0].is_finite() || !p[1].is_finite() {
            return None;
        }
        b = (b.0.min(p[0]), b.1.min(p[1]), b.2.max(p[0]), b.3.max(p[1]));
    }
    Some(b)
}

/// 点列を、表示の矩形 `[x0,y0,x1,y1]` に縦横比を保って収め、中央に寄せる（表示の pt）。
/// 点が1つの点や一直線でも割り算で壊れない。矩形に大きさが無い・点列が空なら `None`。
pub fn fit_strokes(strokes: &[Vec<[f32; 2]>], rect: [f32; 4]) -> Option<Vec<Vec<[f32; 2]>>> {
    let (x0, y0, x1, y1) = bbox(strokes)?;
    let (w, h) = (x1 - x0, y1 - y0);
    let (rw, rh) = (rect[2] - rect[0], rect[3] - rect[1]);
    if !(rw > 0.0 && rh > 0.0) || !rect.iter().all(|v| v.is_finite()) {
        return None;
    }
    let scale = match (w > 0.0, h > 0.0) {
        (true, true) => (rw / w).min(rh / h),
        (true, false) => rw / w,
        (false, true) => rh / h,
        (false, false) => return None,
    };
    let (ox, oy) = (
        rect[0] + (rw - w * scale) / 2.0,
        rect[1] + (rh - h * scale) / 2.0,
    );
    Some(
        strokes
            .iter()
            .map(|s| {
                s.iter()
                    .map(|p| [ox + (p[0] - x0) * scale, oy + (p[1] - y0) * scale])
                    .collect()
            })
            .collect(),
    )
}

// ---- 登録の保存 ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ext {
    Png,
    Jpg,
}

impl Ext {
    fn text(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// 左上を原点にした点列。
    Ink(Vec<Vec<[f32; 2]>>),
    Image {
        ext: Ext,
        transparent: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Registered {
    /// 保存のファイル名（英数字だけ。利用者の入れた名前は使わない）。
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

const MAGIC: &str = "ppew-sig 1";

fn new_id(dir: &Path) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    (0u32..)
        .map(|n| format!("{nanos:x}{:x}{n:x}", std::process::id()))
        .find(|id| !dir.join(format!("{id}.sig")).exists())
        .unwrap_or_default()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 一時ファイルに書き切ってから名前を付ける（書きかけを残さない）。
fn write_atomic(dir: &Path, file: &str, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = dir.join(format!(".{file}.tmp"));
    let r = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, dir.join(file))
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

fn encode(name: &str, kind: &Kind) -> String {
    let mut s = format!("{MAGIC}\n");
    match kind {
        Kind::Ink(strokes) => {
            s += "ink\n";
            s += name;
            for st in strokes {
                s += "\n";
                let pts: Vec<String> = st.iter().map(|p| format!("{},{}", p[0], p[1])).collect();
                s += &pts.join(" ");
            }
        }
        Kind::Image { ext, transparent } => {
            s += &format!("image {} {}\n{name}", ext.text(), u8::from(*transparent));
        }
    }
    s
}

/// 読み込む形。外部のファイルとして疑い、上限と形を確かめる。
fn decode(id: &str, text: &str) -> Option<Registered> {
    let mut lines = text.lines();
    if lines.next()? != MAGIC {
        return None;
    }
    let head: Vec<&str> = lines.next()?.split(' ').collect();
    let name = valid_name(lines.next()?).ok()?;
    let kind = match head.as_slice() {
        ["ink"] => {
            let mut strokes = Vec::new();
            for l in lines {
                let mut s = Vec::new();
                for t in l.split(' ') {
                    let (a, b) = t.split_once(',')?;
                    s.push([a.parse().ok()?, b.parse().ok()?]);
                }
                strokes.push(s);
            }
            let n: usize = strokes.iter().map(Vec::len).sum();
            if strokes.is_empty()
                || strokes.len() > MAX_INK_STROKES
                || n > MAX_INK_POINTS
                || strokes.iter().any(|s| s.len() < 2)
                || bbox(&strokes).is_none()
            {
                return None;
            }
            Kind::Ink(strokes)
        }
        ["image", ext, t] => Kind::Image {
            ext: match *ext {
                "png" => Ext::Png,
                "jpg" => Ext::Jpg,
                _ => return None,
            },
            transparent: *t == "1",
        },
        _ => return None,
    };
    Some(Registered {
        id: id.to_string(),
        name,
        kind,
    })
}

/// 登録済みの署名（名前順）。読めないファイルは飛ばす。
pub fn list(dir: &Path) -> Vec<Registered> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<Registered> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let id = n.strip_suffix(".sig")?;
            if !valid_id(id) || e.metadata().ok()?.len() > 4 * 1024 * 1024 {
                return None;
            }
            decode(id, &std::fs::read_to_string(e.path()).ok()?)
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    v.truncate(MAX_SIGNATURES);
    v
}

fn check_room(dir: &Path, name: &str) -> Result<String, &'static str> {
    let name = valid_name(name)?;
    let have = list(dir);
    if have.len() >= MAX_SIGNATURES {
        return Err(TOO_MANY);
    }
    if have.iter().any(|r| r.name == name) {
        return Err(NAME_DUP);
    }
    Ok(name)
}

pub fn register_ink(
    dir: &Path,
    name: &str,
    strokes: Vec<Vec<[f32; 2]>>,
) -> Result<Registered, &'static str> {
    if strokes.is_empty() {
        return Err(NO_INK);
    }
    std::fs::create_dir_all(dir).map_err(|_| STORE_FAILED)?;
    let name = check_room(dir, name)?;
    let id = new_id(dir);
    let kind = Kind::Ink(strokes);
    // 保存する形で読み戻せなければ、点列が壊れているので断る。
    let text = encode(&name, &kind);
    let reg = decode(&id, &text).ok_or(NO_INK)?;
    write_atomic(dir, &format!("{id}.sig"), text.as_bytes()).map_err(|_| STORE_FAILED)?;
    Ok(reg)
}

/// 空白の最小の PDF（画像を実際に置いてみて、読めるか・上限内かを pdfcore に確かめさせる）。
fn blank_pdf() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let x = out.len();
    out.extend(b"xref\n0 4\n0000000000 65535 f \n");
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").bytes());
    out
}

fn stamp(page: usize, rect: [f32; 4]) -> Annotation {
    Annotation {
        kind: AnnotationKind::Stamp,
        page,
        rect,
        ..Default::default()
    }
}

/// 画像の形式。PNG・JPEG の先頭の印だけ見る。
pub fn image_ext(bytes: &[u8]) -> Option<Ext> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Ext::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        Some(Ext::Jpg)
    } else {
        None
    }
}

/// 画像を読む（大きさを先に確かめる）。`max` は `Limits::default().max_input_bytes`。
pub fn read_image(path: &Path, max: usize) -> Result<Vec<u8>, &'static str> {
    let mut v = read_capped(path, max)
        .map_err(|_| IMAGE_BAD)?
        .ok_or(IMAGE_BIG)?;
    Ok(std::mem::take(&mut *v))
}

/// 画像の中身が置けるか（形式・画素数・バイト数を pdfcore の上限で確かめる）。
pub fn check_image(bytes: &[u8], transparent: bool) -> Result<Ext, &'static str> {
    let limits = Limits::default();
    if bytes.len() > limits.max_input_bytes {
        return Err(IMAGE_BIG);
    }
    let ext = image_ext(bytes).ok_or(IMAGE_BAD)?;
    append_image_stamp(
        &blank_pdf(),
        &stamp(0, [10.0, 10.0, 60.0, 40.0]),
        bytes,
        transparent,
        0.0,
        &limits,
    )
    .map_err(|_| IMAGE_BAD)?;
    Ok(ext)
}

pub fn register_image(
    dir: &Path,
    name: &str,
    source: &Path,
    transparent: bool,
) -> Result<Registered, &'static str> {
    let bytes = read_image(source, Limits::default().max_input_bytes)?;
    let ext = check_image(&bytes, transparent)?;
    std::fs::create_dir_all(dir).map_err(|_| STORE_FAILED)?;
    let name = check_room(dir, name)?;
    let id = new_id(dir);
    let kind = Kind::Image { ext, transparent };
    let text = encode(&name, &kind);
    write_atomic(dir, &format!("{id}.img"), &bytes).map_err(|_| STORE_FAILED)?;
    // 見出しは最後に書く（画像だけ残っても一覧には出ない）。
    if write_atomic(dir, &format!("{id}.sig"), text.as_bytes()).is_err() {
        let _ = std::fs::remove_file(dir.join(format!("{id}.img")));
        return Err(STORE_FAILED);
    }
    Ok(Registered { id, name, kind })
}

pub fn delete(dir: &Path, id: &str) -> Result<(), &'static str> {
    if !valid_id(id) {
        return Err(MISSING);
    }
    let sig = std::fs::remove_file(dir.join(format!("{id}.sig")));
    let _ = std::fs::remove_file(dir.join(format!("{id}.img")));
    sig.map_err(|_| STORE_FAILED)
}

fn image_bytes(dir: &Path, r: &Registered) -> Result<Vec<u8>, &'static str> {
    if !valid_id(&r.id) {
        return Err(MISSING);
    }
    read_image(
        &dir.join(format!("{}.img", r.id)),
        Limits::default().max_input_bytes,
    )
    .map_err(|_| MISSING)
}

// ---- 配置 ----

/// 登録した署名を、表示の矩形 `rect`（表示の pt）に置いた PDF のバイト列（追記保存）。
#[cfg(test)] // 製品は `place_with` を使う
pub fn place(
    data: &[u8],
    r: &Registered,
    image: Option<&[u8]>,
    page: usize,
    geom: &PageGeom,
    rect: [f32; 4],
) -> Result<Vec<u8>, &'static str> {
    place_with(data, r, image, page, geom, rect, None)
}

/// [`place`]。`password` があれば、暗号化した PDF に暗号を保ったまま追記する。
pub fn place_with(
    data: &[u8],
    r: &Registered,
    image: Option<&[u8]>,
    page: usize,
    geom: &PageGeom,
    rect: [f32; 4],
    password: Option<&str>,
) -> Result<Vec<u8>, &'static str> {
    let limits = Limits::default();
    match (&r.kind, image) {
        (Kind::Ink(strokes), _) => {
            let fitted = fit_strokes(strokes, rect).ok_or(BROKEN_PLACE)?;
            // 表示の座標で収めてから用紙の座標へ（回転・上下の向きは geom が持つ）。
            let user: Vec<Vec<[f32; 2]>> = fitted
                .iter()
                .map(|s| s.iter().map(|p| geom.point_to_user(*p)).collect())
                .collect();
            let a = Annotation {
                kind: AnnotationKind::Ink,
                page,
                rect: geom.rect_to_user(rect),
                color: [0.0, 0.0, 0.0],
                geometry: Geometry::Strokes(user.clone()),
                ..Default::default()
            };
            match password {
                Some(p) => append_ink_with_password(data, &a, &user, INK_WIDTH, 1.0, p, &limits),
                None => append_ink(data, &a, &user, INK_WIDTH, 1.0, &limits),
            }
            .map_err(place_error)
        }
        (Kind::Image { transparent, .. }, Some(bytes)) => {
            let s = stamp(page, geom.rect_to_user(rect));
            match password {
                Some(p) => {
                    append_image_stamp_with_password(data, &s, bytes, *transparent, 0.0, p, &limits)
                }
                None => append_image_stamp(data, &s, bytes, *transparent, 0.0, &limits),
            }
            .map_err(place_error)
        }
        _ => Err(MISSING),
    }
}

fn place_error(e: SaveError) -> &'static str {
    match e {
        SaveError::Open(OpenError::Password) => ENCRYPTED_TEXT,
        _ => BROKEN_PLACE,
    }
}

/// 置く仕事（裏で実行する）。
pub struct PlaceJob {
    pub file: PathBuf,
    pub backup: bool,
    pub dir: PathBuf,
    pub sig: Registered,
    pub page: usize,
    pub geom: PageGeom,
    pub rect: [f32; 4],
    /// 暗号化した PDF の権限パスワード。
    pub password: Option<Zeroizing<String>>,
}

/// 置いて、元のファイルを差し替える。控えは `backup` のとき先に作る。
pub fn place_and_write(job: PlaceJob) -> Result<(), &'static str> {
    let known = Stamp::read(&job.file);
    let data = std::fs::read(&job.file).map_err(|_| READ_FAILED)?;
    let image = matches!(job.sig.kind, Kind::Image { .. })
        .then(|| image_bytes(&job.dir, &job.sig))
        .transpose()?;
    let out = place_with(
        &data,
        &job.sig,
        image.as_deref(),
        job.page,
        &job.geom,
        job.rect,
        job.password.as_ref().map(|p| p.as_str()),
    )?;
    if job.backup {
        make_backup(&job.file).map_err(|_| BACKUP_FAILED)?;
    }
    replace(&job.file, known, &out)
        .map(|_| ())
        .map_err(|e| match e {
            Fail::Changed => CHANGED_TEXT,
            Fail::Io => BROKEN_PLACE,
        })
}

// ---- 画面の状態 ----

/// 登録の画面。手書きと画像のどちらかで作る。
#[derive(Default)]
pub struct Register {
    pub pad: Pad,
    pub image_mode: bool,
    pub image: Option<PathBuf>,
    pub transparent: bool,
    pub name: LineInput,
    pub notice: Option<&'static str>,
}

impl Register {
    /// 登録する。失敗したら理由を `notice` に残して `None`。
    pub fn submit(&mut self, dir: Option<&Path>) -> Option<Registered> {
        let r = self.try_submit(dir);
        self.notice = r.as_ref().err().copied();
        r.ok()
    }

    fn try_submit(&self, dir: Option<&Path>) -> Result<Registered, &'static str> {
        let dir = dir.ok_or(NO_DIR)?;
        let name = self.name.committed();
        if self.image_mode {
            let src = self.image.as_deref().ok_or(IMAGE_BAD)?;
            register_image(dir, &name, src, self.transparent)
        } else {
            register_ink(dir, &name, self.pad.finish().ok_or(NO_INK)?)
        }
    }

    pub fn select_image(&mut self, p: PathBuf) {
        if is_image_path(&p) {
            self.image = Some(p);
            self.notice = None;
        } else {
            self.notice = Some(IMAGE_BAD);
        }
    }
}

/// クリックで置くときの大きさ。画像は縦横の比を保つ。
pub fn click_size(dir: Option<&Path>, r: &Registered) -> [f32; 2] {
    let image = matches!(r.kind, Kind::Image { .. })
        .then(|| image_bytes(dir?, r).ok().and_then(|b| image_size(&b)))
        .flatten();
    let Some((w, h)) = image else {
        return [CLICK_W, INK_CLICK_H];
    };
    let ratio = h as f32 / w as f32;
    if CLICK_W * ratio > CLICK_H_MAX {
        [CLICK_H_MAX / ratio, CLICK_H_MAX]
    } else {
        [CLICK_W, CLICK_W * ratio]
    }
}

/// クリックした点を中心に `size` の枠を置く。ページ（`page` は見た目の大きさ）からはみ出せば内へ寄せる。
pub fn click_rect(at: [f32; 2], size: [f32; 2], page: (f32, f32)) -> [f32; 4] {
    let x = (at[0] - size[0] / 2.0).min(page.0 - size[0]).max(0.0);
    let y = (at[1] - size[1] / 2.0).min(page.1 - size[1]).max(0.0);
    [x, y, x + size[0], y + size[1]]
}

/// 置く場所を決めている最中。
pub struct Placing {
    pub sig: Registered,
    pub drag: Option<Drag>,
    pub notice: Option<&'static str>,
}

impl Placing {
    pub fn new(sig: Registered) -> Self {
        Self {
            sig,
            drag: None,
            notice: None,
        }
    }

    pub fn press(&mut self, page: usize, p: [f32; 2]) {
        self.drag = Some(Drag {
            page,
            start: p,
            cur: p,
        });
        self.notice = None;
    }

    pub fn moved(&mut self, p: [f32; 2]) {
        if let Some(d) = &mut self.drag {
            d.cur = p;
        }
    }

    /// 離したとき。ほぼ動いていなければクリックで、幅と高さが 0 の範囲を返す（呼び出し側が
    /// [`click_rect`] で広げる）。片方だけ細いドラッグは知らせて `None`。範囲は表示の pt。
    pub fn release(&mut self) -> Option<(usize, [f32; 4])> {
        let d = self.drag.take()?;
        let r = d.rect();
        if r[2] - r[0] < MIN_DRAG && r[3] - r[1] < MIN_DRAG {
            let [x, y] = d.start;
            return Some((d.page, [x, y, x, y]));
        }
        if r[2] - r[0] < MIN_DRAG || r[3] - r[1] < MIN_DRAG {
            self.notice = Some(crate::sign_ui::TOO_SMALL_TEXT);
            return None;
        }
        Some((d.page, r))
    }
}

#[derive(Default)]
pub struct Ui {
    /// 登録した署名の一覧（開いている間だけ）。
    pub menu: Option<Vec<Registered>>,
    pub menu_notice: Option<&'static str>,
    pub register: Option<Register>,
    pub placing: Option<Placing>,
    /// 右の欄で選んでいる署名。
    pub selected: usize,
    /// 開いている「証明書を見る」。
    pub cert_view: Option<ppew_pdfcore::sign::SignerCert>,
    /// 「確かめ直す」の結果を待っている。
    pub recheck: bool,
    /// 手書き欄の窓での位置。
    pub pad_bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
}

#[cfg(test)]
mod tests;
pub mod verify;
mod view;
