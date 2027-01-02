//! PowerPoint 97-2003（.ppt）を資料モデルにする（M2-T05、AC-004、D-011）。
//!
//! - 文字の書式・画像のバイト列は office_oxide（`PptDocument`）で読む。
//! - スライドの大きさ・図形の位置と大きさ・形・塗り・線は、`office_oxide::cfb::CfbReader` で取り出した
//!   「PowerPoint Document」ストリームのレコードを自前で読む（office_oxide の公開 API に無いため）。
//! - 表は .ppt では図形のグループなので、セルの四角形のグループとして表示する。
//! - 読み込みだけ。保存は .pptx への別名保存（UI が求める）。マクロは解釈も実行もしない。

mod records;
mod text;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::Arc;

use office_oxide::cfb::CfbReader;
use office_oxide::ppt::{PptDocument, PptError, PptImage, TextRun};
use ppew_core::model::{
    Color, Emu, Fill, Geometry, Image, Line, Picture, Presentation, Rect, Shape, ShapeKind, Slide,
    SourceRef, Transform,
};

use crate::LoadError;
use records::{Budget, MAX_DEPTH, MAX_RECORDS, Rec, u32_at};

// レコードの種類（[MS-PPT] 2.13.24、[MS-ODRAW] 2.2）
const RT_DOCUMENT: u16 = 0x03E8;
const RT_DOCUMENT_ATOM: u16 = 0x03E9;
const RT_SLIDE: u16 = 0x03EE;
const RT_SLIDE_ATOM: u16 = 0x03EF;
const RT_SLIDE_PERSIST_ATOM: u16 = 0x03F3;
const RT_MAIN_MASTER: u16 = 0x03F8;
const RT_SLIDE_SHOW_INFO: u16 = 0x03F9;
const RT_PP_DRAWING: u16 = 0x040C;
const RT_COLOR_SCHEME: u16 = 0x07F0;
const RT_PLACEHOLDER: u16 = 0x0BC3;
const RT_OUTLINE_TEXT_REF: u16 = 0x0F9E;
const RT_TEXT_HEADER: u16 = 0x0F9F;
const RT_TEXT_CHARS: u16 = 0x0FA0;
const RT_TEXT_BYTES: u16 = 0x0FA8;
const RT_SLIDE_LIST_WITH_TEXT: u16 = 0x0FF0;
const RT_USER_EDIT: u16 = 0x0FF5;
const RT_PERSIST_DIRECTORY: u16 = 0x1772;
const RT_DG_CONTAINER: u16 = 0xF002;
const RT_SPGR_CONTAINER: u16 = 0xF003;
const RT_SP_CONTAINER: u16 = 0xF004;
const RT_FSPGR: u16 = 0xF009;
const RT_FSP: u16 = 0xF00A;
const RT_FOPT: u16 = 0xF00B;
const RT_CLIENT_TEXTBOX: u16 = 0xF00D;
const RT_CHILD_ANCHOR: u16 = 0xF00F;
const RT_CLIENT_ANCHOR: u16 = 0xF010;
const RT_CLIENT_DATA: u16 = 0xF011;

// 図形の旗（OfficeArtFSP）
const FSP_GROUP: u32 = 0x1;
const FSP_PATRIARCH: u32 = 0x4;
const FSP_DELETED: u32 = 0x8;
const FSP_FLIP_H: u32 = 0x40;
const FSP_FLIP_V: u32 = 0x80;
const FSP_BACKGROUND: u32 = 0x400;

/// 永続 ID の表の項目数の上限。
const MAX_PERSIST: usize = 1 << 20;
/// 辿る UserEditAtom の数の上限（循環の対策）。
const MAX_EDITS: usize = 4096;
/// 1つの資料の図形の数の上限。
const MAX_SHAPES: usize = 200_000;

/// 既定のスライドの大きさ（4:3、10インチ × 7.5インチ）。
const DEFAULT_SIZE: (i64, i64) = (5760, 4320);

/// .ppt のバイト列から資料モデルを作る。壊れた・暗号化された・形式の違うファイルは `Err`。
pub fn load_ppt(bytes: &[u8]) -> Result<Presentation, LoadError> {
    let doc = PptDocument::from_reader(Cursor::new(bytes)).map_err(|e| match e {
        // mutants: untested — 暗号化 .ppt の見本が無い
        PptError::Encrypted => LoadError::Legacy("パスワードで保護されています"),
        _ => LoadError::Legacy("PowerPoint 97-2003 の形式として読めません"),
    })?;
    let mut cfb = CfbReader::new(Cursor::new(bytes))
        .map_err(|_| LoadError::Legacy("PowerPoint 97-2003 の形式として読めません"))?;
    // PowerPoint 95 との二重保存のファイルは、97 形式の側を読む（office_oxide と同じ）
    let (stream, current_user) =
        match cfb.open_stream_by_path("PP97_DUALSTORAGE/PowerPoint Document") {
            Ok(s) => (
                s,
                cfb.open_stream_by_path("PP97_DUALSTORAGE/Current User")
                    .ok(),
            ),
            Err(_) => (
                cfb.open_stream("PowerPoint Document")
                    .map_err(|_| LoadError::Legacy("スライドのデータがありません"))?,
                cfb.open_stream("Current User").ok(),
            ),
        };
    build(&stream, current_user.as_deref(), Some(&doc))
}

/// ストリームから資料モデルを作る。`doc` が無いときは文字を書式なしで入れ、画像は入れない。
fn build(
    stream: &[u8],
    current_user: Option<&[u8]>,
    doc: Option<&PptDocument>,
) -> Result<Presentation, LoadError> {
    let budget = Budget::new(MAX_RECORDS);
    let persist = persist_directory(stream, current_user, &budget)?;
    let at = |id: u32, tys: &[u16]| {
        persist
            .get(&id)
            .and_then(|&off| Rec::at(stream, off))
            .filter(|r| tys.contains(&r.ty))
    };
    let document = persist_doc_ref(stream, current_user, &budget)
        .and_then(|id| at(id, &[RT_DOCUMENT]))
        .ok_or(LoadError::Missing("DocumentContainer"))?;

    let (w, h) = document
        .child(RT_DOCUMENT_ATOM, &budget)
        .and_then(|a| Some((a.i32(0)?, a.i32(4)?)))
        .filter(|&(w, h)| w > 0 && h > 0)
        .map_or(DEFAULT_SIZE, |(w, h)| (i64::from(w), i64::from(h)));

    let entries = slide_list(&document, &budget);
    let images = doc.map_or(&[][..], |d| d.images());
    let loader = Loader {
        budget: &budget,
        images,
        image_cache: RefCell::default(),
        fonts: RefCell::default(),
        shape_count: RefCell::new(0),
    };

    let mut slides = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let Some(slide_rec) = at(entry.persist_ref, &[RT_SLIDE]) else {
            continue; // 指す先が壊れたスライドは飛ばす
        };
        let info = SlideInfo::read(&slide_rec, &budget);
        let master = info
            .master_ref
            .and_then(|id| at(id, &[RT_MAIN_MASTER, RT_SLIDE]))
            .map(|m| SlideInfo::read(&m, &budget));
        let scheme = match (&master, info.follows_master_scheme || info.scheme.is_none()) {
            (Some(m), true) => m.scheme.or(info.scheme),
            _ => info.scheme,
        }
        .unwrap_or(DEFAULT_SCHEME);

        // office_oxide の文字（書式つき）を、図形の文字と突き合わせて使う
        let mut pool: Vec<&TextRun> = Vec::new();
        if let Some(st) = doc.and_then(|d| d.slides.get(i)) {
            pool.extend(&st.text_runs);
            pool.extend(
                st.tables
                    .iter()
                    .flat_map(|t| t.rows.iter().flatten().flatten()),
            );
        }
        let mut ctx = SlideCtx {
            scheme,
            outline: &entry.texts,
            pool,
        };

        let mut shapes = Vec::new();
        let mut background = None;
        if let Some(m) = &master {
            let mut mctx = SlideCtx {
                scheme,
                outline: &[],
                pool: doc
                    .map(|d| d.master_text.iter().collect())
                    .unwrap_or_default(),
            };
            let (mbg, mshapes) = loader.drawing(m.drawing.as_ref(), &mut mctx, true);
            if info.follows_master_background {
                background = mbg;
            }
            if info.follows_master_objects {
                shapes = mshapes;
            }
        }
        let (bg, own) = loader.drawing(info.drawing.as_ref(), &mut ctx, false);
        if !info.follows_master_background || background.is_none() {
            background = bg.or(background);
        }
        shapes.extend(own);
        if budget.exhausted() {
            return Err(LoadError::Legacy("中のデータが多すぎます"));
        }
        slides.push(Slide {
            background: Some(background.unwrap_or(Fill::Solid(Color::WHITE))),
            shapes,
            hidden: info.hidden,
            // mutants: equivalent — `..Slide::default()` があるので欄を消しても同じ
            source: SourceRef::default(),
            ..Slide::default()
        });
    }
    if budget.exhausted() {
        return Err(LoadError::Legacy("中のデータが多すぎます"));
    }
    Ok(Presentation {
        slide_size: (master_to_emu(w), master_to_emu(h)),
        prev_sizes: Vec::new(),
        slides,
        fonts_used: loader.fonts.into_inner(),
        // .ppt はレイアウトを読まない（スライドの `layout` も `None`）
        layouts: Vec::new(),
        ..Presentation::default()
    })
}

/// マスター単位（1インチ = 576）を EMU（1インチ = 914400）にする。比は 1587.5 なので四捨五入する。
fn master_to_emu(v: i64) -> Emu {
    let x = v.saturating_mul(12_700);
    Emu(if x >= 0 {
        x.saturating_add(4) / 8
    } else {
        x.saturating_sub(4) / 8
    })
}

/// 色の組（背景・文字・影・タイトル・塗り・強調1〜3）が無いときの既定。
const DEFAULT_SCHEME: [Color; 8] = [
    Color::WHITE,
    Color::BLACK,
    Color::rgb(0x80, 0x80, 0x80),
    Color::BLACK,
    Color::rgb(0xBB, 0xE0, 0xE3),
    Color::rgb(0x33, 0x33, 0x99),
    Color::rgb(0x00, 0x99, 0x99),
    Color::rgb(0x99, 0xCC, 0x00),
];

/// 永続 ID → ストリーム内の位置。新しい編集の値を優先する（[MS-PPT] 2.1.2）。
fn persist_directory(
    stream: &[u8],
    current_user: Option<&[u8]>,
    budget: &Budget,
) -> Result<HashMap<u32, usize>, LoadError> {
    let mut map = HashMap::new();
    let mut off =
        first_user_edit(stream, current_user, budget).ok_or(LoadError::Missing("UserEditAtom"))?;
    let mut seen = HashSet::new();
    while seen.len() < MAX_EDITS && seen.insert(off) {
        let Some(edit) = Rec::at(stream, off).filter(|r| r.ty == RT_USER_EDIT) else {
            break;
        };
        let dir = edit
            .u32(12)
            .and_then(|o| Rec::at(stream, o as usize))
            .filter(|r| r.ty == RT_PERSIST_DIRECTORY);
        if let Some(dir) = dir {
            let mut pos = 0;
            while let Some(head) = u32_at(dir.data, pos) {
                let (start, count) = (head & 0x000F_FFFF, (head >> 20) as usize);
                pos += 4;
                for k in 0..count {
                    let Some(o) = u32_at(dir.data, pos) else {
                        break;
                    };
                    pos += 4;
                    if map.len() >= MAX_PERSIST {
                        return Err(LoadError::Legacy("中のデータが多すぎます"));
                    }
                    map.entry(start.saturating_add(k as u32))
                        .or_insert(o as usize);
                }
            }
        }
        match edit.u32(8) {
            Some(prev) if prev != 0 => off = prev as usize,
            _ => break,
        }
    }
    Ok(map)
}

/// 最新の UserEditAtom の位置。Current User が壊れていたら、ストリームの最後の UserEditAtom を使う。
fn first_user_edit(stream: &[u8], current_user: Option<&[u8]>, budget: &Budget) -> Option<usize> {
    let from_user = current_user
        .and_then(|c| u32_at(c, 16))
        .map(|o| o as usize)
        .filter(|&o| Rec::at(stream, o).is_some_and(|r| r.ty == RT_USER_EDIT));
    from_user.or_else(|| {
        let top = Rec {
            inst: 0,
            ty: 0,
            data: stream,
        };
        let mut pos = 0;
        let mut last = None;
        for r in top.children(budget) {
            if r.ty == RT_USER_EDIT {
                last = Some(pos);
            }
            pos += 8 + r.data.len();
        }
        last
    })
}

fn persist_doc_ref(stream: &[u8], current_user: Option<&[u8]>, budget: &Budget) -> Option<u32> {
    let off = first_user_edit(stream, current_user, budget)?;
    Rec::at(stream, off)?.u32(16)
}

/// スライドの一覧の1項目（SlidePersistAtom と、その後に続く文字の列）。
struct SlideEntry {
    persist_ref: u32,
    /// OutlineTextRefAtom が指す文字（種類と文字列）。
    texts: Vec<(u32, String)>,
}

fn slide_list(document: &Rec<'_>, budget: &Budget) -> Vec<SlideEntry> {
    let mut out: Vec<SlideEntry> = Vec::new();
    let Some(list) = document
        .children(budget)
        .find(|r| r.ty == RT_SLIDE_LIST_WITH_TEXT && r.inst == 0)
    else {
        return out;
    };
    for r in list.children(budget) {
        match r.ty {
            RT_SLIDE_PERSIST_ATOM => {
                if let Some(id) = r.u32(0) {
                    out.push(SlideEntry {
                        persist_ref: id,
                        texts: Vec::new(),
                    });
                }
            }
            RT_TEXT_HEADER => {
                if let Some(e) = out.last_mut() {
                    e.texts.push((r.u32(0).unwrap_or(4), String::new()));
                }
            }
            RT_TEXT_CHARS | RT_TEXT_BYTES => {
                if let Some(t) = out.last_mut().and_then(|e| e.texts.last_mut()) {
                    t.1 = text::decode(r.ty == RT_TEXT_CHARS, r.data);
                }
            }
            _ => {}
        }
    }
    out
}

/// スライド・マスターの容器から読む情報。
struct SlideInfo<'a> {
    master_ref: Option<u32>,
    follows_master_objects: bool,
    follows_master_scheme: bool,
    follows_master_background: bool,
    hidden: bool,
    scheme: Option<[Color; 8]>,
    drawing: Option<Rec<'a>>,
}

impl<'a> SlideInfo<'a> {
    fn read(rec: &Rec<'a>, budget: &Budget) -> Self {
        let mut info = SlideInfo {
            master_ref: None,
            follows_master_objects: false,
            follows_master_scheme: false,
            follows_master_background: false,
            hidden: false,
            scheme: None,
            drawing: None,
        };
        for r in rec.children(budget) {
            match r.ty {
                RT_SLIDE_ATOM if rec.ty == RT_SLIDE => {
                    info.master_ref = r.u32(12).filter(|&id| id != 0);
                    let flags = r.u16(20).unwrap_or(0);
                    info.follows_master_objects = flags & 1 != 0;
                    info.follows_master_scheme = flags & 2 != 0;
                    info.follows_master_background = flags & 4 != 0;
                }
                RT_SLIDE_SHOW_INFO => info.hidden = r.u16(10).is_some_and(|f| f & 4 != 0),
                RT_COLOR_SCHEME if r.inst == 1 => {
                    let mut s = DEFAULT_SCHEME;
                    for (i, c) in s.iter_mut().enumerate() {
                        if let Some(v) = r.u32(i * 4) {
                            *c = Color::rgb(v as u8, (v >> 8) as u8, (v >> 16) as u8);
                        }
                    }
                    info.scheme = Some(s);
                }
                RT_PP_DRAWING => info.drawing = r.child(RT_DG_CONTAINER, budget),
                _ => {}
            }
        }
        info
    }
}

struct SlideCtx<'a> {
    scheme: [Color; 8],
    outline: &'a [(u32, String)],
    /// まだ図形に割り当てていない office_oxide の文字。
    pool: Vec<&'a TextRun>,
}

struct Loader<'a> {
    budget: &'a Budget,
    images: &'a [PptImage],
    image_cache: RefCell<HashMap<usize, Arc<[u8]>>>,
    fonts: RefCell<Vec<String>>,
    shape_count: RefCell<usize>,
}

/// 図形1つ分のレコードの中身。
#[derive(Default)]
struct RawShape {
    spt: u16,
    id: u32,
    flags: u32,
    props: HashMap<u16, u32>,
    /// 左・上・右・下（マスター単位、グループの子はグループの座標）。
    anchor: Option<[i32; 4]>,
    child_rect: Option<[i32; 4]>,
    placeholder: bool,
    text: Option<(u32, String)>,
}

impl Loader<'_> {
    /// 描画（OfficeArtDgContainer）から背景と図形。`master` のときは配置枠（プレースホルダー）を描かない。
    fn drawing(
        &self,
        dg: Option<&Rec<'_>>,
        ctx: &mut SlideCtx<'_>,
        master: bool,
    ) -> (Option<Fill>, Vec<Shape>) {
        let Some(dg) = dg else {
            return (None, Vec::new());
        };
        let mut background = None;
        let mut shapes = Vec::new();
        for r in dg.children(self.budget) {
            match r.ty {
                RT_SPGR_CONTAINER => shapes = self.group_children(&r, ctx, master, 0),
                RT_SP_CONTAINER => {
                    let raw = self.raw_shape(&r, ctx);
                    if raw.flags & FSP_BACKGROUND != 0 {
                        background = fill(&raw, &ctx.scheme, true);
                    }
                }
                _ => {}
            }
        }
        (background, shapes)
    }

    /// グループ（OfficeArtSpgrContainer）の子。最初の子はグループ自身なので飛ばす。
    fn group_children(
        &self,
        group: &Rec<'_>,
        ctx: &mut SlideCtx<'_>,
        master: bool,
        depth: usize,
    ) -> Vec<Shape> {
        let mut out = Vec::new();
        if depth > MAX_DEPTH {
            return out;
        }
        for r in group.children(self.budget).skip(1) {
            let shape = match r.ty {
                RT_SP_CONTAINER => {
                    let raw = self.raw_shape(&r, ctx);
                    self.shape(raw, ctx, master)
                }
                RT_SPGR_CONTAINER => self.group(&r, ctx, master, depth + 1),
                _ => None,
            };
            if let Some(s) = shape {
                let mut n = self.shape_count.borrow_mut();
                *n += 1;
                if *n > MAX_SHAPES {
                    break;
                }
                out.push(s);
            }
        }
        out
    }

    fn group(
        &self,
        rec: &Rec<'_>,
        ctx: &mut SlideCtx<'_>,
        master: bool,
        depth: usize,
    ) -> Option<Shape> {
        let first = rec.child(RT_SP_CONTAINER, self.budget)?;
        let head = self.raw_shape(&first, ctx);
        let children = self.group_children(rec, ctx, master, depth);
        if children.is_empty() {
            return None;
        }
        let [l, t, r, b] = head.child_rect.unwrap_or([0, 0, 1, 1]);
        Some(Shape {
            id: head.id,
            name: String::new(),
            transform: transform(&head)?,
            kind: ShapeKind::Group {
                child_rect: rect(l, t, r, b),
                children,
            },
            source: SourceRef::default(),
            inherited: master,
            hyperlink: None,
            placeholder: None,
        })
    }

    fn raw_shape(&self, rec: &Rec<'_>, ctx: &SlideCtx<'_>) -> RawShape {
        let mut raw = RawShape::default();
        for r in rec.children(self.budget) {
            match r.ty {
                RT_FSP => {
                    raw.spt = r.inst;
                    raw.id = r.u32(0).unwrap_or(0);
                    raw.flags = r.u32(4).unwrap_or(0);
                }
                RT_FSPGR => raw.child_rect = rect4(&r, [0, 4, 8, 12]),
                RT_FOPT => {
                    // 固定長の部分（6バイト × 個数）。複雑な値（頂点の列など）は読まない
                    for k in 0..usize::from(r.inst) {
                        let (Some(id), Some(v)) = (r.u16(k * 6), r.u32(k * 6 + 2)) else {
                            break;
                        };
                        if id & 0x8000 == 0 {
                            raw.props.insert(id & 0x3FFF, v);
                        }
                    }
                }
                RT_CHILD_ANCHOR => raw.anchor = rect4(&r, [0, 4, 8, 12]),
                RT_CLIENT_ANCHOR => {
                    // 8バイトは上・左・右・下の i16、16バイトは同じ順の i32
                    raw.anchor = if r.data.len() >= 16 {
                        rect4(&r, [4, 0, 8, 12])
                    } else {
                        let g = |o| r.u16(o).map(|v| i32::from(v as i16));
                        (|| Some([g(2)?, g(0)?, g(4)?, g(6)?]))()
                    }
                    .or(raw.anchor);
                }
                RT_CLIENT_DATA => {
                    raw.placeholder = r.child(RT_PLACEHOLDER, self.budget).is_some();
                }
                RT_CLIENT_TEXTBOX => raw.text = self.textbox(&r, ctx),
                _ => {}
            }
        }
        raw
    }

    fn textbox(&self, rec: &Rec<'_>, ctx: &SlideCtx<'_>) -> Option<(u32, String)> {
        let mut ty = 4;
        let mut out = None;
        for r in rec.children(self.budget) {
            match r.ty {
                RT_TEXT_HEADER => ty = r.u32(0).unwrap_or(4),
                RT_TEXT_CHARS | RT_TEXT_BYTES => {
                    out = Some((ty, text::decode(r.ty == RT_TEXT_CHARS, r.data)));
                }
                RT_OUTLINE_TEXT_REF => {
                    out = r
                        .u32(0)
                        .and_then(|i| ctx.outline.get(i as usize))
                        .cloned()
                        .or(out);
                }
                _ => {}
            }
        }
        out
    }

    fn shape(&self, raw: RawShape, ctx: &mut SlideCtx<'_>, master: bool) -> Option<Shape> {
        // mutants: equivalent — 旗のビットが重ならないので `|` と `^` は同じ
        if raw.flags & (FSP_DELETED | FSP_BACKGROUND | FSP_PATRIARCH | FSP_GROUP) != 0 {
            return None;
        }
        // マスターの配置枠は入力の案内（「タイトルを入力」など）なので描かない
        if master && raw.placeholder {
            return None;
        }
        let transform = transform(&raw)?;
        let kind = match raw.props.get(&0x0104).and_then(|&pib| self.image(pib)) {
            Some(image) => {
                let c = |id| {
                    let v = raw.props.get(&id).copied().unwrap_or(0) as i32;
                    (i64::from(v) * 100_000 / 65_536) as i32
                };
                ShapeKind::Picture(Picture {
                    shown: None,
                    line: None,
                    descr: String::new(),
                    image,
                    crop: [c(0x0102), c(0x0100), c(0x0103), c(0x0101)],
                    shadow: None,
                    media: None,
                })
            }
            None => {
                let plain = raw.placeholder || raw.spt == 202;
                let is_line = matches!(raw.spt, 20 | 32);
                let body = raw.text.as_ref().and_then(|(ty, s)| {
                    let run = take_run(&mut ctx.pool, s);
                    text::body(*ty, s, run, &raw.props, &ctx.scheme, &self.fonts)
                });
                if raw.spt == 0 && body.is_none() && !raw.props.contains_key(&0x0181) {
                    return None; // 中身の無い自由形状（頂点は読まないので描けない）
                }
                ShapeKind::Geometry(Geometry {
                    // shortcut: 自由形状と未対応の形は四角形で代用。見本で崩れが目立てば対応表を足す
                    preset: Some(preset(raw.spt).to_owned()),
                    fill: if is_line {
                        None
                    } else {
                        fill(&raw, &ctx.scheme, !plain)
                    },
                    line: line(&raw, &ctx.scheme, !plain),
                    text: body,
                    ..Geometry::default()
                })
            }
        };
        Some(Shape {
            id: raw.id,
            name: String::new(),
            transform,
            kind,
            source: SourceRef::default(),
            inherited: master,
            hyperlink: None,
            placeholder: None,
        })
    }

    /// `pib` は BStore の1始まりの番号。office_oxide の `index` は0始まり。
    fn image(&self, pib: u32) -> Option<Image> {
        let index = (pib as usize).checked_sub(1)?;
        let img = self.images.iter().find(|i| i.index == index)?;
        let data = self
            .image_cache
            .borrow_mut()
            .entry(index)
            .or_insert_with(|| Arc::from(img.data.as_slice()))
            .clone();
        Some(Image {
            part: format!("/ppt/media/image{}.{}", pib, img.format.extension()),
            data,
        })
    }
}

/// 図形の文字と同じ文字の office_oxide のランを取り出す（1回だけ使う）。
fn take_run<'a>(pool: &mut Vec<&'a TextRun>, text: &str) -> Option<&'a TextRun> {
    let i = pool.iter().position(|r| r.text == text)?;
    Some(pool.remove(i))
}

fn rect4(r: &Rec<'_>, offs: [usize; 4]) -> Option<[i32; 4]> {
    Some([
        r.i32(offs[0])?,
        r.i32(offs[1])?,
        r.i32(offs[2])?,
        r.i32(offs[3])?,
    ])
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect {
    let (l, t, r, b) = (i64::from(l), i64::from(t), i64::from(r), i64::from(b));
    Rect {
        x: master_to_emu(l),
        y: master_to_emu(t),
        width: master_to_emu((r - l).max(0)),
        height: master_to_emu((b - t).max(0)),
    }
}

fn transform(raw: &RawShape) -> Option<Transform> {
    let [l, t, r, b] = raw.anchor?;
    let mut rc = rect(l, t, r, b);
    // 回転（16.16 の度）を 1/60000 度に
    let rot = raw.props.get(&0x0004).map_or(0, |&v| {
        (i64::from(v as i32) * 60_000 / 65_536).rem_euclid(21_600_000) as i32
    });
    // 45〜135度・225〜315度のとき、枠は縦横を入れ替えて保存されている（[MS-ODRAW] 2.3.18.5）
    let deg = rot / 60_000;
    if (45..135).contains(&deg) || (225..315).contains(&deg) {
        let (cx, cy) = (rc.x.0 + rc.width.0 / 2, rc.y.0 + rc.height.0 / 2);
        rc = Rect {
            x: Emu(cx - rc.height.0 / 2),
            y: Emu(cy - rc.width.0 / 2),
            width: rc.height,
            height: rc.width,
        };
    }
    Some(Transform {
        rect: rc,
        rotation: rot,
        flip_h: raw.flags & FSP_FLIP_H != 0,
        flip_v: raw.flags & FSP_FLIP_V != 0,
    })
}

/// OfficeArtCOLORREF を色にする。システム色など解決できないものは `None`。
fn color(v: u32, scheme: &[Color; 8]) -> Option<Color> {
    let flags = v >> 24;
    if flags & 0x08 != 0 {
        return scheme.get((v & 0xFF) as usize).copied();
    }
    if flags & 0x10 != 0 {
        return None;
    }
    Some(Color::rgb(v as u8, (v >> 8) as u8, (v >> 16) as u8))
}

/// 真偽の組の値（`use` の旗が立っているときだけ有効）。
fn flag(raw: &RawShape, prop: u16, bit: u32) -> Option<bool> {
    let v = *raw.props.get(&prop)?;
    (v & (bit << 16) != 0).then_some(v & bit != 0)
}

/// 塗り。`default_on` は塗りの有無の指定が無いときに塗るか（[MS-ODRAW] の既定は塗る・白）。
fn fill(raw: &RawShape, scheme: &[Color; 8], default_on: bool) -> Option<Fill> {
    if !flag(raw, 0x01BF, 0x10).unwrap_or(default_on) {
        return None;
    }
    let mut c = raw
        .props
        .get(&0x0181)
        .map_or(Some(Color::WHITE), |&v| color(v, scheme))?;
    if let Some(&o) = raw.props.get(&0x0182) {
        c.a = (u64::from(o).min(65_536) * 255 / 65_536) as u8;
    }
    // shortcut: グラデーション・模様・画像の塗りは塗りの色の単色で代用
    Some(Fill::Solid(c))
}

fn line(raw: &RawShape, scheme: &[Color; 8], default_on: bool) -> Option<Line> {
    if !flag(raw, 0x01FF, 0x08).unwrap_or(default_on) {
        return None;
    }
    let c = raw
        .props
        .get(&0x01C0)
        .map_or(Some(Color::BLACK), |&v| color(v, scheme))?;
    let width = raw.props.get(&0x01CB).map_or(9525, |&v| i64::from(v));
    Some(Line {
        dash: Default::default(),
        color: c,
        width: Emu(width),
    })
}

/// MSOSPT（[MS-ODRAW] 2.4.24）を OOXML のプリセット名にする。
fn preset(spt: u16) -> &'static str {
    match spt {
        2 => "roundRect",
        3 => "ellipse",
        4 => "diamond",
        5 => "triangle",
        6 => "rtTriangle",
        7 => "parallelogram",
        8 => "trapezoid",
        9 => "hexagon",
        10 => "octagon",
        11 => "plus",
        12 => "star5",
        13 => "rightArrow",
        15 => "homePlate",
        16 => "cube",
        20 | 32 => "line",
        56 => "pentagon",
        66 => "leftArrow",
        67 => "downArrow",
        68 => "upArrow",
        _ => "rect",
    }
}

#[cfg(test)]
mod tests;
