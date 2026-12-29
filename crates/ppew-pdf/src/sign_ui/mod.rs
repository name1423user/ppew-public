//! 署名する操作の決まり（PD-M4-1b、AC-010・AC-012、SPEC:122, 158）。ウィンドウに依存しない。
//! 流れ: 設定（証明書・パスワード・名前・画像）→ 場所（署名欄のクリックか、ドラッグで矩形）→ 署名して保存。
//! 署名は追記保存。元ファイルは控えを作ってから、一時ファイル経由で差し替える。
//! パスワード・.p12 の中身は `Zeroizing` で持ち、ログ・文言・`Debug` に出さない。

use ppew_ui::files::Stamp;
use std::io::Read;
use std::path::{Path, PathBuf};

use ppew_pdfcore::form::SignatureFieldInfo;
use ppew_pdfcore::load::{Limits, OpenError};
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, SaveError, append_image_stamp, append_image_stamp_with_password,
};
use ppew_pdfcore::sign::{
    GRAPHIC_SHARE, MAX_INFO_CHARS, SignError, SignRequest, SignTime, read_cert_summary, sign_pdf,
    sign_pdf_with_password,
};
use ppew_ui::line_input::LineInput;
use zeroize::Zeroizing;

use crate::annotate_ui::PageGeom;
use crate::autosave::{CHANGED_TEXT, Fail, make_backup, replace};
use crate::sign_cert_ui::{CertDialog, CertSummary, Day, ENCRYPTED_TEXT, Submit};
use crate::signature_ui::{Kind, Pad, Registered};

pub const KEYCHAIN_DELETE_FAILED: &str = "キーチェーンの登録を消せませんでした";
pub const SIGNED_TEXT: &str = "署名しました";
pub const SAVE_FIRST_TEXT: &str = if cfg!(target_os = "macos") {
    "未保存の変更があります。先に保存（⌘S）してから署名してください"
} else {
    "未保存の変更があります。先に保存（Ctrl+S）してから署名してください"
};
pub const NO_PATH_TEXT: &str = "パスワード付きの PDF には、まだ署名できません";
pub const BUSY_TEXT: &str = "保存中は署名できません";
pub const NO_CERT_TEXT: &str = "証明書（.p12 / .pfx）を選んでください";
pub const BAD_IMAGE_TEXT: &str = "署名の画像は PNG か JPEG を選んでください";
pub const PLACE_HINT: &str =
    "署名する場所を、署名欄のクリックか、ページ上のドラッグで決めてください（Esc で中止）";
pub const TOO_SMALL_TEXT: &str = "範囲が小さすぎます。もう少し大きくドラッグしてください";
pub const READ_TEXT: &str = "ファイルを読めませんでした";
pub const IMAGE_TEXT: &str = "署名の画像を読めませんでした";
pub const WRITE_TEXT: &str = "署名を保存できませんでした。元のファイルは変わっていません";
pub const BACKUP_TEXT: &str = "元ファイルの控えを作れなかったので、署名しませんでした";
pub const NO_HAND_TEXT: &str = "手書きで署名を書くか、「名前だけ」を選んでください";
pub const NO_IMAGE_TEXT: &str = "署名の画像を選ぶか、「名前だけ」を選んでください";
pub const LONG_REASON_TEXT: &str = "署名する理由は256文字までです";
/// これ未満のドラッグは、範囲ではなくクリックとみなす（pt）。
pub const MIN_DRAG: f32 = 12.0;

/// 署名を始めてよいか。未保存の変更があると、署名の後に保存して署名を壊すので先に保存を促す。
pub fn can_start(unsaved: bool, saving: bool, has_path: bool) -> Result<(), &'static str> {
    if saving {
        Err(BUSY_TEXT)
    } else if !has_path {
        Err(NO_PATH_TEXT)
    } else if unsaved {
        Err(SAVE_FIRST_TEXT)
    } else {
        Ok(())
    }
}

pub fn is_image_path(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["png", "jpg", "jpeg"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    })
}

/// 既存の署名欄（用紙の座標）。
#[derive(Debug, Clone, PartialEq)]
pub struct SigField {
    pub name: String,
    pub page: usize,
    pub rect: [f32; 4],
}

/// 署名欄の一覧のうち、置き場所に選べる未署名の欄。
pub fn unsigned_fields(fields: Vec<SignatureFieldInfo>) -> Vec<SigField> {
    fields
        .into_iter()
        .filter(|f| !f.signed)
        .map(|f| SigField {
            name: f.name,
            page: f.page,
            rect: f.rect,
        })
        .collect()
}

/// 署名の置き場所。
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Field(SigField),
    Rect { page: usize, rect: [f32; 4] },
}

/// 用紙の座標の点に当たる署名欄の番号。
pub fn field_at(fields: &[SigField], page: usize, p: [f32; 2]) -> Option<usize> {
    fields.iter().position(|f| {
        f.page == page
            && p[0] >= f.rect[0].min(f.rect[2])
            && p[0] <= f.rect[0].max(f.rect[2])
            && p[1] >= f.rect[1].min(f.rect[3])
            && p[1] <= f.rect[1].max(f.rect[3])
    })
}

/// ドラッグの始点と終点（表示の pt）を、用紙の座標の矩形にする。小さすぎるときは `None`。
pub fn drag_rect(geom: &PageGeom, start: [f32; 2], cur: [f32; 2]) -> Option<[f32; 4]> {
    let r = [
        start[0].min(cur[0]),
        start[1].min(cur[1]),
        start[0].max(cur[0]),
        start[1].max(cur[1]),
    ];
    (r[2] - r[0] >= MIN_DRAG && r[3] - r[1] >= MIN_DRAG).then(|| geom.rect_to_user(r))
}

/// 画像を左、文字を右に並べるときの `(画像の矩形, 文字の矩形)`。
pub fn split_for_image(rect: [f32; 4]) -> ([f32; 4], [f32; 4]) {
    let (x0, x1) = (rect[0].min(rect[2]), rect[0].max(rect[2]));
    let (y0, y1) = (rect[1].min(rect[3]), rect[1].max(rect[3]));
    let mid = x0 + (x1 - x0) * GRAPHIC_SHARE;
    ([x0, y0, mid, y1], [mid, y0, x1, y1])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Setup,
    Place,
    Running,
}

/// 場所を決めるドラッグ（表示の pt）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    pub page: usize,
    pub start: [f32; 2],
    pub cur: [f32; 2],
}

impl Drag {
    /// 左上と右下にそろえた範囲（表示の pt）。
    pub fn rect(&self) -> [f32; 4] {
        [
            self.start[0].min(self.cur[0]),
            self.start[1].min(self.cur[1]),
            self.start[0].max(self.cur[0]),
            self.start[1].max(self.cur[1]),
        ]
    }
}

/// どの欄に打っているか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Password,
    Name,
    Reason,
}

impl Focus {
    /// Tab で次の欄。端を越えるときは `None`。
    pub fn step(self, back: bool) -> Option<Self> {
        match (self, back) {
            (Self::Password, false) | (Self::Reason, true) => Some(Self::Name),
            (Self::Name, false) => Some(Self::Reason),
            (Self::Name, true) => Some(Self::Password),
            _ => None,
        }
    }
}

/// 署名の見た目。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Look {
    /// 手書きの線と、名前・日時。
    Hand,
    #[default]
    Name,
    /// 画像と、名前・日時。
    Image,
}

pub struct SignFlow {
    pub stage: Stage,
    pub cert: CertDialog,
    pub name: LineInput,
    pub reason: LineInput,
    pub focus: Focus,
    pub look: Look,
    /// 手書きの見た目の線。
    pub pad: Pad,
    /// 登録してある手書きの署名（選ぶと `pad` に読み込む）。
    pub saved_ink: Vec<Registered>,
    pub image: Option<PathBuf>,
    pub drag: Option<Drag>,
    /// キーチェーンから読めたパスワード（あれば欄を省略する）。
    saved: Option<Zeroizing<String>>,
    notice: Option<&'static str>,
}

impl std::fmt::Debug for SignFlow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignFlow")
            .field("stage", &self.stage)
            .finish_non_exhaustive()
    }
}

impl Default for SignFlow {
    fn default() -> Self {
        Self::new()
    }
}

impl SignFlow {
    pub fn new() -> Self {
        Self {
            stage: Stage::Setup,
            cert: CertDialog::new(),
            name: LineInput::default(),
            reason: LineInput::default(),
            focus: Focus::Password,
            look: Look::default(),
            pad: Pad::default(),
            saved_ink: Vec::new(),
            image: None,
            drag: None,
            saved: None,
            notice: None,
        }
    }

    pub fn notice(&self) -> Option<&'static str> {
        self.notice.or_else(|| self.cert.notice())
    }

    pub fn has_saved_password(&self) -> bool {
        self.saved.is_some()
    }

    /// 打ち込める欄（設定の段階だけ）。
    pub fn input_mut(&mut self) -> Option<&mut LineInput> {
        if self.stage != Stage::Setup {
            return None;
        }
        match self.focus {
            Focus::Name => Some(&mut self.name),
            Focus::Reason => Some(&mut self.reason),
            Focus::Password if self.saved.is_none() => self.cert.input_mut(),
            Focus::Password => None,
        }
    }

    pub fn select_cert(&mut self, path: PathBuf) {
        if self.stage == Stage::Setup {
            self.saved = None;
            self.cert.select(path);
            self.notice = None;
        }
    }

    /// キーチェーンのパスワードを受ける。選んでいる証明書のものだけ。
    pub fn set_saved(&mut self, path: &Path, pw: Zeroizing<String>) {
        if self.cert.path() == Some(path) && self.stage == Stage::Setup {
            self.saved = Some(pw);
        }
    }

    /// キーチェーンの登録を消した結果を受ける。消せたら欄での入力に戻す。
    pub fn forgot_saved(&mut self, path: &Path, deleted: bool) {
        if self.cert.path() != Some(path) || self.stage != Stage::Setup {
            return;
        }
        if deleted {
            self.saved = None;
            self.cert.set_keychain(false);
            self.focus = Focus::Password;
            self.notice = None;
        } else {
            self.notice = Some(KEYCHAIN_DELETE_FAILED);
        }
    }

    /// 登録してある手書きの署名を受け取り、あれば最初のものを見た目にする。
    pub fn offer_ink(&mut self, registered: Vec<Registered>) {
        self.saved_ink = registered
            .into_iter()
            .filter(|r| matches!(r.kind, Kind::Ink(_)))
            .collect();
        if self.use_ink(0) {
            self.look = Look::Hand;
        }
    }

    /// `saved_ink` の `i` 番目を手書きの線にする。
    pub fn use_ink(&mut self, i: usize) -> bool {
        match self.saved_ink.get(i).map(|r| &r.kind) {
            Some(Kind::Ink(strokes)) => {
                self.pad.load(strokes.clone());
                true
            }
            _ => false,
        }
    }

    pub fn set_look(&mut self, look: Look) {
        self.look = look;
        self.notice = None;
    }

    pub fn select_image(&mut self, path: Option<PathBuf>) {
        match path {
            Some(p) if !is_image_path(&p) => self.notice = Some(BAD_IMAGE_TEXT),
            p => {
                self.image = p;
                self.notice = None;
            }
        }
    }

    /// 「場所を選ぶ」へ。証明書・パスワードが無いときは進まない。
    pub fn next(&mut self) -> bool {
        if self.stage != Stage::Setup {
            return false;
        }
        if self.cert.path().is_none() {
            self.notice = Some(NO_CERT_TEXT);
            return false;
        }
        if self.cert.expired_shown() {
            return false;
        }
        if self.saved.is_none() && self.cert.input().text().is_empty() {
            self.notice = Some(crate::sign_cert_ui::EMPTY_TEXT);
            return false;
        }
        let missing = match self.look {
            Look::Hand if self.pad.finish().is_none() => Some(NO_HAND_TEXT),
            Look::Image if self.image.is_none() => Some(NO_IMAGE_TEXT),
            _ => None,
        };
        let long = self.reason.committed().trim().chars().count() > MAX_INFO_CHARS;
        if let Some(t) = missing.or(long.then_some(LONG_REASON_TEXT)) {
            self.notice = Some(t);
            return false;
        }
        self.notice = None;
        self.stage = Stage::Place;
        true
    }

    /// 場所を選んだ後で失敗しないように、先にパスワードと期限を確かめる。通らなければ `false`。
    /// 証明書が読めない・パスワードが空のときは `true`（[`SignFlow::next`] か署名のときに断る）。
    pub fn precheck(&mut self, today: Day) -> bool {
        let limits = Limits::default();
        let password = match &self.saved {
            Some(p) => p.clone(),
            None => Zeroizing::new(self.cert.input().committed()),
        };
        let Some(path) = self.cert.path() else {
            return true;
        };
        if password.is_empty() {
            return true;
        }
        let Ok(p12) = read_limited(path, limits.max_p12_bytes) else {
            return true;
        };
        let r = read_cert_summary(&p12, &password, &limits).map(|s| CertSummary {
            subject: s.subject,
            not_after: Day {
                year: s.not_after.year,
                month: s.not_after.month,
                day: s.not_after.day,
            },
        });
        let ok = r.is_ok();
        if !ok {
            self.saved = None;
            self.focus = Focus::Password;
        }
        // 前の失敗の文言が残らないように消す。
        self.notice = None;
        self.cert.checked(r, today);
        ok && !self.cert.expired_shown()
    }

    pub fn back_to_setup(&mut self) {
        if self.stage == Stage::Place {
            self.stage = Stage::Setup;
            self.drag = None;
            self.notice = None;
        }
    }

    pub fn press(&mut self, page: usize, p: [f32; 2]) {
        if self.stage == Stage::Place {
            self.drag = Some(Drag {
                page,
                start: p,
                cur: p,
            });
            self.notice = None;
        }
    }

    pub fn moved(&mut self, p: [f32; 2]) {
        if let Some(d) = &mut self.drag {
            d.cur = p;
        }
    }

    /// 離したとき。小さい動きはクリック（署名欄に当たればその欄）、大きければ矩形。
    pub fn release(&mut self, geom: &PageGeom, fields: &[SigField]) -> Option<Target> {
        let d = self.drag.take()?;
        let dx = (d.cur[0] - d.start[0]).abs();
        let dy = (d.cur[1] - d.start[1]).abs();
        if dx < MIN_DRAG && dy < MIN_DRAG {
            let i = field_at(fields, d.page, geom.point_to_user(d.start));
            if i.is_none() {
                self.notice = Some(PLACE_HINT);
            }
            return i.map(|i| Target::Field(fields[i].clone()));
        }
        match drag_rect(geom, d.start, d.cur) {
            Some(rect) => Some(Target::Rect { page: d.page, rect }),
            None => {
                self.notice = Some(TOO_SMALL_TEXT);
                None
            }
        }
    }

    /// 場所が決まった。パスワードを欄（か保存済み）から取り出して、署名の仕事を作る。
    pub fn start(&mut self, target: Target, file: PathBuf, backup: bool) -> Option<Started> {
        if self.stage != Stage::Place {
            return None;
        }
        if self.cert.input().text().is_empty()
            && let Some(pw) = &self.saved
            && let Some(i) = self.cert.input_mut()
        {
            i.replace(Some(0..0), pw);
        }
        let Submit::Attempt {
            path,
            password,
            keychain,
        } = self.cert.submit()
        else {
            self.stage = Stage::Setup;
            return None;
        };
        self.stage = Stage::Running;
        let name = self.name.committed().trim().to_string();
        Some(Started {
            keychain,
            job: SignJob {
                path: file,
                backup,
                cert_path: path,
                password,
                name,
                reason: self.reason.committed().trim().to_string(),
                ink: (self.look == Look::Hand)
                    .then(|| self.pad.finish())
                    .flatten(),
                image: (self.look == Look::Image)
                    .then(|| self.image.clone())
                    .flatten(),
                target,
                time: sign_time_from_unix(unix_now()),
                today: day_of(sign_time_from_unix(unix_now())),
                pdf_password: None,
            },
        })
    }

    /// 署名の結果。失敗したら設定に戻る（パスワードは入れ直し）。成功なら `true`。
    pub fn finish(&mut self, r: &Result<(), JobError>) -> bool {
        match r {
            Ok(()) => {
                self.cert.finish(Ok(()));
                true
            }
            Err(JobError::Expired(s)) => {
                self.cert.reject_expired(s.clone());
                self.back();
                false
            }
            Err(JobError::Sign(e)) => {
                if *e == SignError::Certificate {
                    self.saved = None; // 保存してあったパスワードが違うなら、入れ直してもらう
                }
                self.cert.finish(Err(*e));
                self.back();
                false
            }
            Err(JobError::Io(t)) => {
                self.cert.finish(Err(SignError::Unsupported));
                self.notice = Some(t);
                self.back();
                false
            }
        }
    }

    fn back(&mut self) {
        self.stage = Stage::Setup;
        self.focus = Focus::Password;
        self.drag = None;
    }
}

/// 署名の実行に回すもの。
pub struct Started {
    pub keychain: bool,
    pub job: SignJob,
}

/// 署名の仕事。`Debug` は持たない（パスワードを出さないため）。
pub struct SignJob {
    pub path: PathBuf,
    pub backup: bool,
    pub cert_path: PathBuf,
    pub password: Zeroizing<String>,
    /// 空なら証明書の主体の名前。
    pub name: String,
    /// 空なら書かない。
    pub reason: String,
    /// 見た目の手書きの線。
    pub ink: Option<Vec<Vec<[f32; 2]>>>,
    pub image: Option<PathBuf>,
    pub target: Target,
    pub time: SignTime,
    pub today: Day,
    /// 暗号化した PDF の権限パスワード（証明書の `password` とは別）。
    pub pdf_password: Option<Zeroizing<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobError {
    Sign(SignError),
    Expired(CertSummary),
    Io(&'static str),
}

/// 署名して、元のファイルを差し替える。控えは `job.backup` のとき先に作る。
/// 追記の順は 画像 → 署名（署名の後に足すと署名が壊れるので、署名は最後）。
pub fn sign_and_write(job: SignJob) -> Result<(), JobError> {
    let limits = Limits::default();
    let known;
    let out = {
        let p12 = read_limited(&job.cert_path, limits.max_p12_bytes)?;
        let s = read_cert_summary(&p12, &job.password, &limits).map_err(JobError::Sign)?;
        let summary = CertSummary {
            subject: s.subject.clone(),
            not_after: Day {
                year: s.not_after.year,
                month: s.not_after.month,
                day: s.not_after.day,
            },
        };
        if summary.expired(job.today) {
            return Err(JobError::Expired(summary));
        }
        known = Stamp::read(&job.path);
        let mut data = std::fs::read(&job.path).map_err(|_| JobError::Io(READ_TEXT))?;
        let pdf_pw = job.pdf_password.as_ref().map(|p| p.as_str());
        let (page, rect, field) = match &job.target {
            Target::Field(f) => (f.page, f.rect, Some(f.name.as_str())),
            Target::Rect { page, rect } => (*page, *rect, None),
        };
        let mut sign_rect = rect;
        if let Some(img) = &job.image {
            let bytes = read_capped(img, limits.max_input_bytes)
                .ok()
                .flatten()
                .ok_or(JobError::Io(IMAGE_TEXT))?;
            let (ir, tr) = split_for_image(rect);
            let stamp = Annotation {
                kind: AnnotationKind::Stamp,
                page,
                rect: ir,
                ..Default::default()
            };
            data = match pdf_pw {
                Some(p) => {
                    append_image_stamp_with_password(&data, &stamp, &bytes, false, 0.0, p, &limits)
                }
                None => append_image_stamp(&data, &stamp, &bytes, false, 0.0, &limits),
            }
            .map_err(|e| match e {
                SaveError::Open(OpenError::Password) => JobError::Io(ENCRYPTED_TEXT),
                _ => JobError::Io(IMAGE_TEXT),
            })?;
            if field.is_none() {
                sign_rect = tr;
            }
        }
        let name = if job.name.is_empty() {
            &summary.subject
        } else {
            &job.name
        };
        // 既にある欄に画像を置くときは、文字を右に寄せて画像と重ねない。
        let ink: Option<&[Vec<[f32; 2]>]> = match (&job.ink, &job.image, field) {
            (Some(s), _, _) => Some(s),
            (None, Some(_), Some(_)) => Some(&[]),
            _ => None,
        };
        let request = SignRequest {
            p12: &p12,
            password: job.password,
            page,
            rect: sign_rect,
            field,
            signer_name: name,
            time: job.time,
            reason: (!job.reason.is_empty()).then(|| job.reason.clone()),
            location: None,
            contact: None,
            // shortcut: 同梱フォントに無い字（絵文字など）があると署名できない。代わりの字が要るなら pdfcore に足す。
            appearance_font: Some(crate::form_ui::FONT.to_vec()),
            ink,
        };
        match pdf_pw {
            Some(p) => sign_pdf_with_password(&data, request, p, &limits),
            None => sign_pdf(&data, request, &limits),
        }
        .map_err(JobError::Sign)?
    };
    if job.backup {
        make_backup(&job.path).map_err(|_| JobError::Io(BACKUP_TEXT))?;
    }
    replace(&job.path, known, ppew_ui::files::Existing::Opened, &out)
        .map(|_| ())
        .map_err(|e| {
            JobError::Io(match e {
                Fail::Changed => CHANGED_TEXT,
                Fail::Io => WRITE_TEXT,
                Fail::TooLarge => crate::autosave::ERR_TOO_LARGE,
            })
        })
}

/// 大きさを先に確かめてから読む（.p12 は鍵を含むので消える入れ物に入れる）。
fn read_limited(path: &Path, max: usize) -> Result<Zeroizing<Vec<u8>>, JobError> {
    read_capped(path, max)
        .map_err(|_| JobError::Io(READ_TEXT))?
        .ok_or(JobError::Sign(SignError::TooLarge(
            ppew_pdfcore::load::Limit::Input,
        )))
}

/// `max` バイトまで読む。超えたら `Ok(None)`。大きさの下見の後に伸びても `max + 1` で打ち切る。
pub fn read_capped(path: &Path, max: usize) -> std::io::Result<Option<Zeroizing<Vec<u8>>>> {
    let f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    if len > max as u64 {
        return Ok(None);
    }
    // 先に確保して、伸ばし直しで中身の写しが残らないようにする。
    let mut v = Zeroizing::new(Vec::with_capacity(len as usize + 1));
    f.take(max as u64 + 1).read_to_end(&mut v)?;
    Ok((v.len() <= max).then_some(v))
}

/// キーチェーンの項目の名前（証明書ごと。パスワード自体は含めない）。
pub fn keychain_url(cert: &Path) -> String {
    format!("ppew-pdf-cert:{}", cert.display())
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn day_of(t: SignTime) -> Day {
    Day {
        year: t.year,
        month: t.month,
        day: t.day,
    }
}

/// UNIX 秒を UTC の日時にする（グレゴリオ暦。Howard Hinnant の civil_from_days）。
pub fn sign_time_from_unix(secs: u64) -> SignTime {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    SignTime {
        year: u16::try_from(y).unwrap_or(0),
        month: m as u8,
        day: d as u8,
        hour: (rem / 3600) as u8,
        minute: (rem % 3600 / 60) as u8,
        second: (rem % 60) as u8,
    }
}

mod copy;
mod view;

pub(crate) use copy::ask_signed;

#[cfg(test)]
pub(crate) mod tests;
