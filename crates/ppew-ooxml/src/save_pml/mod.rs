//! 編集した資料の保存（M4-T01・AC-011。方針は D-008・D-013）。
//!
//! 開いた時の資料モデル `base` と今の資料モデル `pres` を比べ、違うスライド・図形・グラフの部品だけを
//! 書き直す。他の zip 項目は元の圧縮データのまま写す。書き直す部品も、元の XML の木（`raw::Doc`）を
//! 写して変えた要素・属性だけを置き換えるので、理解しない要素・属性・名前空間宣言・順序は残る。
//!
//! - 比べる相手はいつも開いた時のパッケージ。保存のたびに読み込み直さないので、`SourceRef` は
//!   開いている間ずっと有効で、元に戻す履歴も保存をまたいで使える（AC-021）。編集の記録
//!   （`edit::Change`）を受け取らないのは、前回の保存で受け取り済みの変更を取りこぼさないため。
//! - 新しいスライド（`source` が空）は新しい部品 `slideN.xml` として書く。図形は `source` の要素を写し、
//!   関係（画像・グラフ・リンク）は辿って新しい部品の関係として足す。グラフと中の Excel は部品ごと
//!   複製する（D-013）。レイアウトのプレースホルダは `p:ph` だけを写して位置は継承させる。
//! - ノート（`notesSlide`）は変えたスライドの分だけ書く。無いスライドに足すときは新しい部品として作り、
//!   ノートマスターも無ければ最小のものを作る（`notes.rs`、D-020 の TBD-010 = A）。
//! - 消したスライドから辿れなくなった部品（ノート・そのスライドだけの画像やグラフ）は消す。
//!   元から辿れなかった部品は理解しないものとして残す。

mod animation;
mod comments;
mod new;
mod new_chart;
mod notes;
pub(crate) use notes::minimal_notes_master;
mod resize;
mod shape;
mod text_align;
mod transition;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Seek, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use ppew_core::edit::{SlideFit, slide_fits};
use ppew_core::fsio::Existing;
use ppew_core::links::{self, Link};
use ppew_core::model::{
    AnimationStep, Chart, Effect, EffectStart, Image, Presentation, Shape, ShapeKind, Slide,
    SourceRef,
};
use ppew_core::package::{Package, normalize_part_name, part_key, resolve_target};

pub use new::{save_presentation_new, save_presentation_new_to_vec};

use crate::SaveError;
use crate::chart::chart_diff;
use crate::raw::{Doc, El, Kid};
use crate::save::{PartChanges, SharedParts, out_buf, write_atomically, write_zip};
use crate::xml::Budget;

pub(crate) const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub(crate) const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
pub(crate) const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL_CUSTOM_XML: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml";
const REL_SLIDE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";
const REL_LAYOUT: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
pub(crate) const REL_IMAGE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
pub(crate) const REL_HYPERLINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const CT_SLIDE: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const PROLOG: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";

const PRES_ORDER: &[&str] = &[
    "p:sldMasterIdLst",
    "p:notesMasterIdLst",
    "p:handoutMasterIdLst",
    "p:sldIdLst",
    "p:sldSz",
    "p:notesSz",
];
const CSLD_ORDER: &[&str] = &[
    "p:bg",
    "p:spTree",
    "p:custDataLst",
    "p:controls",
    "p:extLst",
];
const SLD_ORDER: &[&str] = &[
    "p:cSld",
    "p:clrMapOvr",
    "p:transition",
    "p:timing",
    "p:extLst",
];

/// 編集した資料 `pres` を `path` へ保存する。`pkg` と `base` は開いた時のパッケージと、そこから
/// `load_presentation` で作った資料モデル（編集前の写し）。一時ファイルに書いてから差し替える。
pub fn save_presentation(
    pkg: &Package,
    base: &Presentation,
    pres: &Presentation,
    path: impl AsRef<Path>,
    existing: Existing,
) -> Result<(), SaveError> {
    save_presentation_with(pkg, base, pres, path, existing, |_| Ok(()))
}

/// [`save_presentation`] と同じだが、書き切った一時ファイルのパスを受け取る `before_replace` を
/// 差し替えの直前に呼ぶ（外での変更をもう一度確かめる・書いた後の形を先に読むため）。
/// `before_replace` が `Err` を返すと差し替えず（元のファイルはそのまま）、その `Err` を返す。
/// 一時ファイルの更新時刻と大きさは差し替えの後も変わらない。
pub fn save_presentation_with(
    pkg: &Package,
    base: &Presentation,
    pres: &Presentation,
    path: impl AsRef<Path>,
    existing: Existing,
    before_replace: impl FnOnce(&Path) -> Result<(), SaveError>,
) -> Result<(), SaveError> {
    save_presentation_linked(pkg, base, pres, None, path, existing, before_replace)
}

/// [`save_presentation_with`] に、つながった数字の一覧（D-167）の書き込みを足したもの。
/// `links` が `None` なら元の部品のまま。
pub fn save_presentation_linked(
    pkg: &Package,
    base: &Presentation,
    pres: &Presentation,
    links: Option<&[Link]>,
    path: impl AsRef<Path>,
    existing: Existing,
    before_replace: impl FnOnce(&Path) -> Result<(), SaveError>,
) -> Result<(), SaveError> {
    let base = resize::resized_base(base, pres);
    let mut w = Writer::new(pkg, &base)?;
    w.run(pres)?;
    if let Some(links) = links {
        w.write_links(links)?;
    }
    write_atomically(
        path.as_ref(),
        existing,
        |f| w.finish(f).map(drop),
        before_replace,
    )
}

/// つながった数字の部品の名前。PowerPoint が名前を変えても中身の名前空間で見つける。
fn links_part(pkg: &Package) -> Option<String> {
    let name = pkg.part_names().find(|n| {
        let n = n.to_ascii_lowercase();
        n.trim_start_matches('/').starts_with("customxml/")
            && n.ends_with(".xml")
            && pkg
                .read_xml_part(n.as_str())
                .is_ok_and(|b| links::is_links_part(&b))
    })?;
    Some(if name.starts_with('/') {
        name.to_owned()
    } else {
        format!("/{name}")
    })
}

/// 資料に覚えてある、つながった数字（D-167）。無い・壊れているときは空。
pub fn load_links(pkg: &Package) -> Vec<Link> {
    links_part(pkg)
        .and_then(|n| pkg.read_xml_part(&n).ok())
        .and_then(|b| links::from_xml(&b).ok())
        .unwrap_or_default()
}

/// [`save_presentation`] の結果をバイト列で返す。何も変えていなければ全部品が元のバイト列のまま。
pub fn save_presentation_to_vec(
    pkg: &Package,
    base: &Presentation,
    pres: &Presentation,
) -> Result<Vec<u8>, SaveError> {
    let base = resize::resized_base(base, pres);
    let mut w = Writer::new(pkg, &base)?;
    w.run(pres)?;
    Ok(w.finish(out_buf(pkg))?.into_inner())
}

/// 部品の関係（`_rels/*.rels`）の木。
struct RelsDoc {
    /// 関係の元の部品（パッケージ自体は `/`）。
    part: String,
    doc: Doc,
    dirty: bool,
    /// Id → 関係（初めて引くときに作る。書き換えたら捨てる）。
    index: std::cell::RefCell<Option<HashMap<String, Rel>>>,
    /// `add` 用: （種類, 先, 外部か）→ 最初の Id と、使われている Id（初めて足すときに作る。書き換えたら捨てる）。
    add_index: Option<AddIndex>,
}

type AddIndex = (HashMap<(String, String, bool), String>, HashSet<String>);

#[derive(Clone)]
pub(crate) struct Rel {
    pub ty: String,
    /// 書かれたままの Target（エスケープを戻したもの）。
    pub target: String,
    pub external: bool,
}

impl RelsDoc {
    fn new(part: String, doc: Doc, dirty: bool) -> Self {
        Self {
            part,
            doc,
            dirty,
            index: std::cell::RefCell::new(None),
            add_index: None,
        }
    }

    fn rels(&self) -> impl Iterator<Item = &El> {
        self.doc.root.els().filter(|e| e.local() == "Relationship")
    }

    fn get(&self, id: &str) -> Option<Rel> {
        let mut index = self.index.borrow_mut();
        let map = index.get_or_insert_with(|| {
            let mut map = HashMap::new();
            for e in self.rels() {
                let rel = (|| {
                    Some((
                        e.attr("Id")?.to_owned(),
                        Rel {
                            ty: e.attr("Type")?.to_owned(),
                            target: unescape(e.attr("Target")?),
                            external: e.attr("TargetMode") == Some("External"),
                        },
                    ))
                })();
                // 同じ Id が複数あれば最初のもの
                if let Some((id, rel)) = rel {
                    map.entry(id).or_insert(rel);
                }
            }
            map
        });
        map.get(id).cloned()
    }

    /// 内部の関係先（解決した部品名）。パッケージの外を指すものは除く（AC-025）。
    fn internal_targets(&self) -> Vec<(String, String)> {
        self.internal_by("Id")
    }

    /// 内部の関係の（属性 `key` の値, 関係先）。
    fn internal_by(&self, key: &str) -> Vec<(String, String)> {
        self.rels()
            .filter(|e| e.attr("TargetMode") != Some("External"))
            .filter_map(|e| {
                let k = e.attr(key)?.to_owned();
                let t = resolve_target(&self.part, &unescape(e.attr("Target")?)).ok()?;
                Some((k, t))
            })
            .collect()
    }

    /// 同じ関係があればその Id、無ければ足して新しい Id。
    fn add(&mut self, rel: &Rel) -> String {
        if self.add_index.is_none() {
            let mut same = HashMap::new();
            let mut used = HashSet::new();
            for e in self.rels() {
                let Some(id) = e.attr("Id") else { continue };
                used.insert(id.to_owned());
                if let (Some(ty), Some(t)) = (e.attr("Type"), e.attr("Target")) {
                    let key = (
                        ty.to_owned(),
                        unescape(t),
                        e.attr("TargetMode") == Some("External"),
                    );
                    same.entry(key).or_insert_with(|| id.to_owned());
                }
            }
            self.add_index = Some((same, used));
        }
        let key = (rel.ty.clone(), rel.target.clone(), rel.external);
        let Some((same, used)) = self.add_index.as_mut() else {
            return String::new(); // 直前に作ったので起きない
        };
        if let Some(id) = same.get(&key) {
            return id.clone();
        }
        let mut n = used.len() + 1;
        while used.contains(&format!("rId{n}")) {
            n += 1;
        }
        let id = format!("rId{n}");
        used.insert(id.clone());
        same.insert(key, id.clone());
        let mut e = El::new("Relationship")
            .with("Id", &id)
            .with("Type", &rel.ty)
            .with("Target", &rel.target);
        if rel.external {
            e = e.with("TargetMode", "External");
        }
        self.doc.root.kids.push(Kid::El(e));
        self.dirty = true;
        *self.index.get_mut() = None;
        id
    }

    fn remove(&mut self, id: &str) {
        self.doc
            .root
            .kids
            .retain(|k| !matches!(k, Kid::El(e) if e.attr("Id") == Some(id)));
        self.add_index = None;
        self.dirty = true;
        *self.index.get_mut() = None;
    }

    /// 種類が `ty` の最初の関係の Target を置き換える（無ければ足す）。
    fn set_target(&mut self, ty: &str, target: &str) {
        let found = self.doc.root.els_mut().find(|e| e.attr("Type") == Some(ty));
        match found {
            Some(e) => {
                if e.attr("Target").map(unescape).as_deref() != Some(target) {
                    e.set("Target", Some(target.to_owned()));
                    self.add_index = None;
                    self.dirty = true;
                    *self.index.get_mut() = None;
                }
            }
            None => {
                self.add(&Rel {
                    ty: ty.to_owned(),
                    target: target.to_owned(),
                    external: false,
                });
            }
        }
    }
}

pub(crate) fn unescape(s: &str) -> String {
    quick_xml::escape::unescape(s)
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| s.to_owned())
}

/// 部品 `part` の関係の部品名。
fn rels_name(part: &str) -> String {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    format!("{dir}/_rels/{file}.rels")
}

/// 部品 `from` から `to` を指す相対の Target（`%` エンコードする）。
pub(crate) fn relative(from: &str, to: &str) -> String {
    let mut from_dir: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    from_dir.pop();
    let to: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
    let common = from_dir
        .iter()
        .zip(&to)
        .take(to.len().saturating_sub(1))
        .take_while(|(a, b)| a == b)
        .count();
    let mut out: Vec<String> = vec!["..".to_owned(); from_dir.len() - common];
    out.extend(to.iter().skip(common).map(|s| encode_segment(s)));
    out.join("/")
}

fn encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 子要素の番号の列で `names` を辿った位置（`SourceRef::path` の形）。
fn path_of(root: &El, names: &[&str]) -> Option<Vec<u32>> {
    let mut path = Vec::new();
    let mut e = root;
    for n in names {
        let (i, c) = e.els().enumerate().find(|(_, c)| c.name == *n)?;
        path.push(u32::try_from(i).ok()?);
        e = c;
    }
    Some(path)
}

/// 書き出すスライドの文脈。
pub(crate) struct Ctx {
    /// 書き出す部品。
    pub target: String,
    /// 書き出す部品のルートの名前空間宣言（写す要素に足す宣言を減らすため）。
    pub root_ns: Vec<(String, String)>,
}

pub(crate) struct Writer<'a> {
    /// このスライドで使ったグラフの部品（スライドの部品名, グラフの部品名）。
    charts_used: HashSet<(String, String)>,
    pkg: &'a Package,
    base: &'a Presentation,
    /// 開いてからのスライドの大きさの変更。`base` には掛け済みで、元の木には [`Writer::doc`] が掛ける。
    fits: Vec<SlideFit>,
    base_shapes: HashMap<&'a SourceRef, &'a Shape>,
    base_slides: HashMap<String, &'a Slide>,
    base_charts: HashMap<String, &'a Chart>,
    docs: HashMap<String, Rc<Doc>>,
    /// 書き直す・新しく足す部品の中身。
    out: PartChanges,
    /// 新しく足す画像の部品（資料モデルの中身を共有して写さない）。
    media: SharedParts,
    rels: HashMap<String, RelsDoc>,
    content_types: Option<(Doc, bool)>,
    /// 新しく足した部品（`part_key`）。
    new_parts: HashSet<String>,
    removed: HashSet<String>,
    orig_reachable: HashSet<String>,
    /// 元のパッケージに無い画像（部品名、名前が無ければ `Arc` の場所）→ 足した部品名。同じ画像は1つの部品にする。
    new_media: HashMap<String, String>,
    /// この保存で読む木（`docs`・`rels`・`content_types` と、その写し）の見積もりの合計（D-094）。
    pub(crate) budget: Budget,
    /// 作者の部品（コメントを足すときだけ読む）。
    authors: Option<comments::Authors>,
    /// 1つのスライドを書く間だけ持つ写し（`clone_root`）の額。書き終えたら `release` で戻す。
    lease: usize,
}

impl<'a> Writer<'a> {
    fn new(pkg: &'a Package, base: &'a Presentation) -> Result<Self, SaveError> {
        let mut base_shapes = HashMap::new();
        let mut base_charts = HashMap::new();
        fn index<'a>(
            shapes: &'a [Shape],
            map: &mut HashMap<&'a SourceRef, &'a Shape>,
            charts: &mut HashMap<String, &'a Chart>,
        ) {
            for s in shapes.iter().filter(|s| !s.inherited) {
                map.insert(&s.source, s);
                match &s.kind {
                    ShapeKind::Group { children, .. } => index(children, map, charts),
                    ShapeKind::Chart(c) => {
                        if let Some(ch) = &c.chart {
                            charts.insert(part_key(&c.part), ch);
                        }
                    }
                    _ => {}
                }
            }
        }
        for s in &base.slides {
            index(&s.shapes, &mut base_shapes, &mut base_charts);
        }
        for l in &base.layouts {
            for p in &l.placeholders {
                base_shapes.insert(&p.shape.source, &p.shape);
            }
        }
        let mut w = Writer {
            pkg,
            charts_used: HashSet::new(),
            base,
            fits: slide_fits(base),
            base_shapes,
            base_slides: base
                .slides
                .iter()
                .filter(|s| !s.source.part.is_empty())
                .map(|s| (part_key(&s.source.part), s))
                .collect(),
            base_charts,
            docs: HashMap::new(),
            out: PartChanges::new(),
            media: SharedParts::new(),
            rels: HashMap::new(),
            content_types: None,
            new_parts: HashSet::new(),
            removed: HashSet::new(),
            orig_reachable: HashSet::new(),
            new_media: HashMap::new(),
            budget: Budget::default(),
            authors: None,
            lease: 0,
        };
        w.orig_reachable = w.reachable()?;
        Ok(w)
    }

    // ===== 部品・関係・内容の種類 =====

    /// 元のパッケージの部品の木（読み取り用、使い回す）。スライドの大きさを変えていれば、中身を合わせた後の木。
    pub(crate) fn doc(&mut self, part: &str) -> Result<Rc<Doc>, SaveError> {
        let key = part_key(part);
        if let Some(d) = self.docs.get(&key) {
            return Ok(d.clone());
        }
        let bytes = self
            .pkg
            .read_xml_part(part)
            .map_err(|_| SaveError::Broken)?;
        let mut d = Doc::parse_in(&bytes, &self.budget)?;
        if !self.fits.is_empty() {
            let before = d.cost();
            resize::resize_part(&mut d.root, &self.fits)?;
            // `release` は今の額を戻すので、属性の長さの差を合わせておく
            self.budget.give(before);
            self.budget
                .take(d.cost())
                .map_err(|_| SaveError::Unsupported(crate::raw::TOO_LARGE))?;
        }
        let d = Rc::new(d);
        self.docs.insert(key, d.clone());
        Ok(d)
    }

    /// 木の写し。見積もりを保存の予算から引き、`release` まで持つ（写しの数を数えないと、元の木と写しで
    /// 予算の倍使う）。
    pub(crate) fn clone_root(&mut self, d: &Doc) -> Result<El, SaveError> {
        let n = d.cost();
        self.budget
            .take(n)
            .map_err(|_| SaveError::Unsupported(crate::raw::TOO_LARGE))?;
        self.lease = self.lease.saturating_add(n);
        Ok(d.root.clone())
    }

    /// スライド1枚を書き終えたとき: 写しの額を戻し、そのスライド・ノートの元の木のキャッシュを捨てて額を戻す。
    fn release(&mut self) {
        self.budget.give(std::mem::take(&mut self.lease));
        let drop_keys: Vec<String> = self
            .docs
            .keys()
            .filter(|k| k.starts_with("/ppt/slides/") || k.starts_with("/ppt/notesslides/"))
            .cloned()
            .collect();
        for k in drop_keys {
            if let Some(d) = self.docs.remove(&k) {
                self.budget.give(d.cost());
            }
        }
    }

    /// [`Writer::doc`] と同じだが、読めない部品は `None`（呼び手が資料モデルから書く）。保存の予算切れだけは
    /// `Err` で止める（黙って書き直すと元の知らない要素を落とすため。AC-011）。
    pub(crate) fn doc_or_none(&mut self, part: &str) -> Result<Option<Rc<Doc>>, SaveError> {
        match self.doc(part) {
            Ok(d) => Ok(Some(d)),
            Err(e @ SaveError::Unsupported(crate::raw::TOO_LARGE)) => Err(e),
            Err(_) => Ok(None),
        }
    }

    /// 部品の今の木（この保存で書き直していればその中身、無ければ元の部品）。
    fn current_doc(&mut self, part: &str) -> Result<Doc, SaveError> {
        match self.out.get(part) {
            Some(bytes) => Doc::parse_in(bytes, &self.budget),
            None => {
                let d = self.doc(part)?;
                // 写しも同じだけメモリを使う
                self.budget
                    .take(d.cost())
                    .map_err(|_| SaveError::Unsupported(crate::raw::TOO_LARGE))?;
                Ok((*d).clone())
            }
        }
    }

    fn rels_doc(&mut self, part: &str) -> Result<&mut RelsDoc, SaveError> {
        let key = part_key(part);
        if !self.rels.contains_key(&key) {
            let name = rels_name(part);
            let doc = if self.pkg.contains(&name) {
                let bytes = self
                    .pkg
                    .read_xml_part(&name)
                    .map_err(|_| SaveError::Broken)?;
                Doc::parse_in(&bytes, &self.budget)?
            } else {
                Doc {
                    prolog: PROLOG.to_vec(),
                    root: El::new("Relationships").with("xmlns", NS_RELS),
                }
            };
            self.rels
                .insert(key.clone(), RelsDoc::new(part.to_owned(), doc, false));
        }
        self.rels.get_mut(&key).ok_or(SaveError::Broken)
    }

    pub(crate) fn rel(&mut self, part: &str, id: &str) -> Result<Option<Rel>, SaveError> {
        Ok(self.rels_doc(part)?.get(id))
    }

    /// `part` の関係に `rel` を足して Id を返す（同じものがあればその Id）。
    pub(crate) fn add_rel(&mut self, part: &str, rel: &Rel) -> Result<String, SaveError> {
        Ok(self.rels_doc(part)?.add(rel))
    }

    /// `from` から部品 `to` への内部の関係を足す。
    pub(crate) fn add_internal_rel(
        &mut self,
        from: &str,
        ty: &str,
        to: &str,
    ) -> Result<String, SaveError> {
        let rel = Rel {
            ty: ty.to_owned(),
            target: relative(from, to),
            external: false,
        };
        self.add_rel(from, &rel)
    }

    fn content_types(&mut self) -> Result<&mut (Doc, bool), SaveError> {
        if self.content_types.is_none() {
            let bytes = self
                .pkg
                .read_xml_part("/[Content_Types].xml")
                .map_err(|_| SaveError::Broken)?;
            self.content_types = Some((Doc::parse_in(&bytes, &self.budget)?, false));
        }
        self.content_types.as_mut().ok_or(SaveError::Broken)
    }

    fn override_of(&mut self, part: &str) -> Result<Option<String>, SaveError> {
        let key = part_key(part);
        let (doc, _) = self.content_types()?;
        Ok(doc.root.els().find_map(|e| {
            let same = e.local() == "Override"
                && e.attr("PartName").map(|n| part_key(&unescape(n))) == Some(key.clone());
            same.then(|| e.attr("ContentType").map(unescape)).flatten()
        }))
    }

    /// 拡張子 `ext` の `Default` が無ければ足す。
    fn add_default(&mut self, ext: &str, ct: &str) -> Result<(), SaveError> {
        let (doc, dirty) = self.content_types()?;
        let has = doc.root.els().any(|e| {
            e.local() == "Default"
                && e.attr("Extension")
                    .is_some_and(|x| unescape(x).eq_ignore_ascii_case(ext))
        });
        if !has {
            doc.root.kids.push(Kid::El(
                El::new("Default")
                    .with("Extension", ext)
                    .with("ContentType", ct),
            ));
            *dirty = true;
        }
        Ok(())
    }

    fn add_override(&mut self, part: &str, ct: &str) -> Result<(), SaveError> {
        let (doc, dirty) = self.content_types()?;
        doc.root.kids.push(Kid::El(
            El::new("Override")
                .with("PartName", part)
                .with("ContentType", ct),
        ));
        *dirty = true;
        Ok(())
    }

    /// 使われていない部品名 `{dir}{stem}{n}{ext}`（n は 1 から）。
    fn new_part_name(&self, dir: &str, stem: &str, ext: &str) -> String {
        let mut n = 1usize;
        loop {
            let name = format!("{dir}{stem}{n}{ext}");
            let key = part_key(&name);
            if !self.pkg.contains(&name) && !self.new_parts.contains(&key) {
                return name;
            }
            n += 1;
        }
    }

    /// 新しい部品を足す。`like` の部品と同じ内容の種類にする（Override があれば写す）。
    fn add_part(&mut self, name: &str, bytes: Vec<u8>, ct: Option<&str>) -> Result<(), SaveError> {
        if let Some(ct) = ct {
            self.add_override(name, ct)?;
        }
        self.new_parts.insert(part_key(name));
        self.out.insert(name.to_owned(), bytes);
        Ok(())
    }

    /// 部品 `src` を写した新しい部品を足し、名前を返す（中身は `bytes`、無ければ元のまま）。
    fn copy_part(&mut self, src: &str, bytes: Option<Vec<u8>>) -> Result<String, SaveError> {
        let (dir, file) = src.rsplit_once('/').unwrap_or(("", src));
        let (stem, ext) = match file.rfind('.') {
            Some(i) => file.split_at(i),
            None => (file, ""),
        };
        let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        let name = self.new_part_name(&format!("{dir}/"), stem, ext);
        let bytes = match bytes {
            Some(b) => b,
            None => self.pkg.read_part(src).map_err(|_| SaveError::Broken)?,
        };
        let ct = self.override_of(src)?;
        self.add_part(&name, bytes, ct.as_deref())?;
        Ok(name)
    }

    /// 部品 `src` を写し、関係も写す（関係先は共有する）。
    fn copy_part_with_rels(&mut self, src: &str, bytes: Vec<u8>) -> Result<String, SaveError> {
        let name = self.copy_part(src, Some(bytes))?;
        let src_rels = self.rels_doc(src)?;
        let targets: HashMap<String, String> = src_rels.internal_targets().into_iter().collect();
        let mut doc = src_rels.doc.clone();
        for r in doc.root.els_mut() {
            if let Some(t) = r.attr("Id").and_then(|id| targets.get(id)) {
                let t = relative(&name, t);
                r.set("Target", Some(t));
            }
        }
        self.rels
            .insert(part_key(&name), RelsDoc::new(name.clone(), doc, true));
        Ok(name)
    }

    /// SmartArt のデータの部品は、描画済みの図形（`dsp:dataModelExt/@relId`）を「スライドの関係の Id」で
    /// 指す。その関係を書き出す部品にも足し、Id が変わるならデータの部品を Id を直した写しにする。
    fn diagram_data(&mut self, ctx: &Ctx, src: &str, data: &str) -> Result<String, SaveError> {
        let doc = self.doc(data)?;
        let mut old = None;
        doc.root.walk(&mut |e| {
            if old.is_none() && e.local() == "dataModelExt" {
                old = e.attr("relId").map(str::to_owned);
            }
        });
        let Some(old) = old else {
            return Ok(data.to_owned());
        };
        let Some(mut rel) = self.rel(src, &old)? else {
            return Ok(data.to_owned());
        };
        if !rel.external {
            let Ok(t) = resolve_target(src, &rel.target) else {
                return Ok(data.to_owned());
            };
            rel.target = relative(&ctx.target, &t);
        }
        let new = self.add_rel(&ctx.target, &rel)?;
        if new == old {
            return Ok(data.to_owned());
        }
        let mut root = self.clone_root(&doc)?;
        root.walk_mut(&mut |e| {
            if e.local() == "dataModelExt" {
                e.set("relId", Some(new.clone()));
            }
        });
        let bytes = Doc {
            prolog: doc.prolog.clone(),
            root,
        }
        .to_bytes();
        self.copy_part_with_rels(data, bytes)
    }

    /// グラフの部品を中の Excel・様式ごと複製する（D-013）。値は資料モデル `now` に合わせる。
    pub(crate) fn duplicate_chart(
        &mut self,
        src: &str,
        now: Option<&Chart>,
    ) -> Result<String, SaveError> {
        let mut scratch = PartChanges::new();
        if let (Some(b), Some(n)) = (self.base_charts.get(&part_key(src)).copied(), now) {
            chart_diff(self.pkg, src, b, n, &mut scratch)?;
        }
        let take = |scratch: &mut PartChanges, part: &str| {
            let key = part_key(part);
            let k = scratch.keys().find(|k| part_key(k) == key).cloned();
            k.and_then(|k| scratch.remove(&k))
        };
        let chart_bytes = take(&mut scratch, src);
        let name = self.copy_part(src, chart_bytes)?;
        let mut rels = Doc {
            prolog: PROLOG.to_vec(),
            root: El::new("Relationships").with("xmlns", NS_RELS),
        };
        let src_rels = self.rels_doc(src)?;
        let targets: HashMap<String, String> = src_rels.internal_targets().into_iter().collect();
        let originals: Vec<El> = src_rels.rels().cloned().collect();
        for mut r in originals {
            if let Some(t) = r.attr("Id").and_then(|id| targets.get(id)).cloned() {
                let bytes = take(&mut scratch, &t);
                let copy = self.copy_part(&t, bytes)?;
                r.set("Target", Some(relative(&name, &copy)));
            }
            rels.root.kids.push(Kid::El(r));
        }
        self.rels
            .insert(part_key(&name), RelsDoc::new(name.clone(), rels, true));
        Ok(name)
    }

    /// 画像の部品名。元のパッケージに無い画像（画面で足した画像）は新しい部品として書き出す。
    /// 部品名は画面が付けた名前（`/ppt/media/ppew-imageN.ext`）を使い、使えない名前（空・不正・
    /// 元の部品や足した部品と重なる）なら `/ppt/media/imageN.ext` にする。内容の種類は拡張子の
    /// `Default` を `[Content_Types].xml` に足す（無ければ）。
    pub(crate) fn image_part(&mut self, img: &Image) -> Result<String, SaveError> {
        // 部品名だけでなく大きさも見て、別の画像を同じ名前の元の部品と取り違えない
        if self.pkg.part_size(&img.part) == Some(img.data.len() as u64) {
            return Ok(img.part.clone());
        }
        let key = match img.part.is_empty() {
            true => format!("*{:p}", Arc::as_ptr(&img.data).cast::<u8>()),
            false => part_key(&img.part),
        };
        if let Some(name) = self.new_media.get(&key) {
            return Ok(name.clone());
        }
        let wanted = img
            .part
            .strip_prefix('/')
            .and_then(|p| normalize_part_name(p).ok());
        let wanted = wanted.filter(|n| {
            let ext = n.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
            *n == img.part
                && !self.pkg.contains(n)
                && !self.new_parts.contains(&part_key(n))
                && ext.is_some_and(|e| image_ext(&[], &format!("x.{e}")) == e)
        });
        let name = match wanted {
            Some(n) => n,
            None => {
                let ext = image_ext(&img.data, &img.part);
                self.new_part_name("/ppt/media/", "image", &format!(".{ext}"))
            }
        };
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_owned())
            .unwrap_or_default();
        self.add_default(&ext, image_content_type(&ext.to_ascii_lowercase()))?;
        self.new_parts.insert(part_key(&name));
        self.media.insert(name.clone(), img.data.clone());
        self.new_media.insert(key, name.clone());
        Ok(name)
    }

    pub(crate) fn base_chart(&self, part: &str) -> Option<&'a Chart> {
        self.base_charts.get(&part_key(part)).copied()
    }

    /// 元のグラフの部品に資料モデルの値を書く（グラフを持つスライドを書き直すとき）。
    pub(crate) fn write_chart_values(&mut self, part: &str, now: &Chart) -> Result<(), SaveError> {
        if let Some(b) = self.base_chart(part) {
            chart_diff(self.pkg, part, b, now, &mut self.out)?;
        }
        Ok(())
    }

    pub(crate) fn base_shape(&self, src: &SourceRef) -> Option<&'a Shape> {
        self.base_shapes.get(src).copied()
    }

    pub(crate) fn is_layout_part(&self, part: &str) -> bool {
        let key = part_key(part);
        self.base.layouts.iter().any(|l| part_key(&l.part) == key)
    }

    // ===== 全体の流れ =====

    fn run(&mut self, pres: &Presentation) -> Result<(), SaveError> {
        let mut order: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        let mut comment_base = Vec::new();
        for slide in &pres.slides {
            let key = part_key(&slide.source.part);
            match self.base_slides.get(&key).copied() {
                Some(b) if seen.insert(key.clone()) => {
                    comment_base.push(self.base.slides.iter().enumerate().find(|(_, s)| {
                        !s.source.part.is_empty() && part_key(&s.source.part) == key
                    }));
                    if slide != b {
                        let part = slide.source.part.clone();
                        self.write_slide(slide, &part, Some(b))?;
                    } else if !self.fits.is_empty() {
                        self.write_resized(&slide.source.part)?;
                    }
                    order.push(slide.source.part.clone());
                }
                _ => {
                    comment_base.push(None);
                    order.push(self.new_slide(slide)?);
                }
            }
            self.release();
        }
        let base_order: Vec<&str> = self
            .base
            .slides
            .iter()
            .map(|s| s.source.part.as_str())
            .collect();
        if order.iter().map(String::as_str).ne(base_order) {
            self.write_slide_list(&order)?;
        }
        if !self.fits.is_empty() {
            self.write_resized_shared(&order)?;
        }
        // コメントは並びの後（部品名と付け先に、並びで決まる `p:sldId` を使う）
        for ((slide, part), base) in pres.slides.iter().zip(&order).zip(comment_base) {
            self.write_comments(part, slide, base)?;
            self.release();
        }
        self.finish_authors();
        self.collect_garbage()
    }

    /// つながった数字の部品を書き直すか、無ければ資料の本体からの関係と一緒に足す。
    fn write_links(&mut self, links: &[Link]) -> Result<(), SaveError> {
        let xml = links::to_xml(links).into_bytes();
        match links_part(self.pkg) {
            Some(name) => {
                self.out.insert(name, xml);
            }
            None => {
                if links.is_empty() {
                    return Ok(());
                }
                let name = self.new_part_name("/customXml/", "ppewLinks", ".xml");
                self.add_default("xml", "application/xml")?;
                self.add_part(&name, xml, None)?;
                let main = self.main_part()?;
                self.add_internal_rel(&main, REL_CUSTOM_XML, &name)?;
            }
        }
        Ok(())
    }

    fn finish<W: Write + Seek>(mut self, out: W) -> Result<W, SaveError> {
        for r in self.rels.values().filter(|r| r.dirty) {
            if self.removed.contains(&part_key(&r.part)) {
                continue;
            }
            self.out.insert(rels_name(&r.part), r.doc.to_bytes());
        }
        if let Some((doc, true)) = &self.content_types {
            self.out
                .insert("/[Content_Types].xml".to_owned(), doc.to_bytes());
        }
        write_zip(self.pkg, &self.out, &self.media, &self.removed, true, out)
    }

    fn main_part(&mut self) -> Result<String, SaveError> {
        let root = self.rels_doc("/")?;
        root.rels()
            .find(|e| {
                e.attr("Type")
                    .is_some_and(|t| t.ends_with("/officeDocument"))
            })
            .and_then(|e| e.attr("Target"))
            .and_then(|t| resolve_target("/", &unescape(t)).ok())
            .ok_or(SaveError::Broken)
    }

    /// 部品 `part` の関係の内部の（種類, 関係先）。キャッシュに無い関係は読んで関係先だけ取り出し、木はすぐ捨てる
    /// （全部の `.rels` を保存の終わりまで持たない）。読めない関係は辿らない（その先の部品はそのまま残る）。
    /// 木が大きすぎるときは `Err`（届く部品を決められないまま消さないため）。
    /// 開いた時のスライド部品 `part` が使っていたレイアウト（`part_key`）。
    pub(super) fn base_layout(&self, part: &str) -> Option<String> {
        let slide = self.base_slides.get(&part_key(part))?;
        let layout = self.base.layouts.get(slide.layout?)?;
        Some(part_key(&layout.part))
    }

    /// スライド部品 `part` が今使うレイアウト（`part_key`）。
    pub(super) fn layout_of(&mut self, part: &str) -> Result<Option<String>, SaveError> {
        let rels = self.rel_targets(part)?;
        let layout = rels.into_iter().find(|(ty, _)| ty == REL_LAYOUT);
        Ok(layout.map(|(_, t)| part_key(&t)))
    }

    fn rel_targets(&mut self, part: &str) -> Result<Vec<(String, String)>, SaveError> {
        if let Some(r) = self.rels.get(&part_key(part)) {
            return Ok(r.internal_by("Type"));
        }
        let name = rels_name(part);
        if !self.pkg.contains(&name) {
            return Ok(Vec::new());
        }
        let Ok(bytes) = self.pkg.read_xml_part(&name) else {
            return Ok(Vec::new());
        };
        // 木は今だけの一時なので、残りの額と同じだけの別の予算で読む
        match Doc::parse_in(&bytes, &Budget::new(self.budget.left())) {
            Ok(doc) => {
                let r = RelsDoc::new(part.to_owned(), doc, false);
                Ok(r.internal_by("Type"))
            }
            Err(e @ SaveError::Unsupported(_)) => Err(e),
            Err(_) => Ok(Vec::new()),
        }
    }

    /// パッケージの根から関係を辿って届く部品（`part_key`）。
    fn reachable(&mut self) -> Result<HashSet<String>, SaveError> {
        let mut seen = HashSet::new();
        let mut queue = VecDeque::from([String::from("/")]);
        while let Some(part) = queue.pop_front() {
            let exists = part == "/"
                || self.pkg.contains(&part)
                || self.new_parts.contains(&part_key(&part));
            if !exists || self.removed.contains(&part_key(&part)) {
                continue;
            }
            for (_, t) in self.rel_targets(&part)? {
                if seen.insert(part_key(&t)) {
                    queue.push_back(t);
                }
            }
        }
        Ok(seen)
    }

    /// 元は辿れたのに辿れなくなった部品と、使われなかった新しい部品を消す。
    fn collect_garbage(&mut self) -> Result<(), SaveError> {
        let now = self.reachable()?;
        let gone: Vec<String> = self
            .orig_reachable
            .iter()
            .chain(self.new_parts.iter())
            .filter(|k| !now.contains(*k))
            .cloned()
            .collect();
        if gone.is_empty() {
            return Ok(());
        }
        for key in &gone {
            self.removed.insert(key.clone());
            self.removed.insert(part_key(&rels_name(key)));
            self.out.retain(|k, _| part_key(k) != *key);
            self.media.retain(|k, _| part_key(k) != *key);
        }
        let (doc, dirty) = self.content_types()?;
        doc.root.kids.retain(|k| {
            !matches!(k, Kid::El(e) if e.local() == "Override"
                && e.attr("PartName").is_some_and(|n| gone.contains(&part_key(&unescape(n)))))
        });
        *dirty = true;
        Ok(())
    }

    // ===== スライド =====

    /// 新しいスライドを部品として足し、部品名を返す（D-013）。
    fn new_slide(&mut self, slide: &Slide) -> Result<String, SaveError> {
        let name = self.new_part_name("/ppt/slides/", "slide", ".xml");
        self.add_override(&name, CT_SLIDE)?;
        self.new_parts.insert(part_key(&name));
        // 複製: 図形の写し元のスライドを、スライド全体（切り替え・アニメーション・色の対応）の写し元にする
        let tpl = slide
            .shapes
            .iter()
            .filter(|s| !s.inherited)
            .find_map(|s| self.base_slides.get(&part_key(&s.source.part)).copied());
        self.write_slide_from(slide, &name, None, tpl)?;
        Ok(name)
    }

    fn write_slide(
        &mut self,
        slide: &Slide,
        part: &str,
        base: Option<&'a Slide>,
    ) -> Result<(), SaveError> {
        self.write_slide_from(slide, part, base, base)
    }

    /// スライド `slide` を部品 `part` に書く。`base` は同じ部品の開いた時のスライド（新しいスライドは
    /// `None`）、`tpl` はルート要素を写す元のスライド。
    fn write_slide_from(
        &mut self,
        slide: &Slide,
        part: &str,
        base: Option<&'a Slide>,
        tpl: Option<&'a Slide>,
    ) -> Result<(), SaveError> {
        let tpl_part = tpl.map(|t| t.source.part.clone());
        let orig_doc = match &tpl_part {
            Some(p) => Some(self.doc(p)?),
            None => None,
        };
        let mut root = match &orig_doc {
            Some(d) => self.clone_root(d)?,
            None => minimal_slide(),
        };
        ensure_ns(&mut root)?;
        let cross = tpl_part
            .as_deref()
            .is_some_and(|p| part_key(p) != part_key(part));
        let tree_path = path_of(&root, &["p:cSld", "p:spTree"]);
        let orig_tree = root
            .path_mut(&["p:cSld", "p:spTree"])
            .map(|t| std::mem::take(&mut t.kids))
            .unwrap_or_default();
        let ctx = Ctx {
            target: part.to_owned(),
            root_ns: root
                .attrs
                .iter()
                .filter(|(k, _)| k.starts_with("xmlns"))
                .cloned()
                .collect(),
        };
        if cross && let Some(src) = &tpl_part {
            // 写し元のコメントの部品は指さない（コメントは `write_comments` が書く）
            comments::strip_comment_rel(&mut root);
            self.remap(&ctx, src, &mut root, None, &[])?;
        }
        // 発表しない印
        if tpl.is_none_or(|t| t.hidden != slide.hidden) {
            root.set("show", slide.hidden.then(|| "0".to_owned()));
        }
        transition::write_transition(
            &mut root,
            tpl.and_then(|t| t.transition.as_ref()),
            slide.transition.as_ref(),
        )?;
        // レイアウトとの関係
        let layout = slide
            .layout
            .and_then(|i| self.base.layouts.get(i))
            .or_else(|| self.base.layouts.first());
        if base.is_none_or(|b| b.layout != slide.layout) {
            let target = match (layout, tpl_part.as_deref()) {
                (Some(l), _) => relative(part, &l.part),
                // レイアウトの一覧が無い資料: 写し元のスライドと同じレイアウトを使う
                (None, Some(t)) => {
                    let rel = self
                        .rels_doc(t)?
                        .rels()
                        .find(|e| e.attr("Type") == Some(REL_LAYOUT))
                        .and_then(|e| e.attr("Target"))
                        .and_then(|t2| resolve_target(t, &unescape(t2)).ok())
                        .ok_or(SaveError::Broken)?;
                    relative(part, &rel)
                }
                (None, None) => return Err(SaveError::Unsupported("レイアウトの無い資料です")),
            };
            self.rels_doc(part)?.set_target(REL_LAYOUT, &target);
        }
        // 背景
        let inherited = layout.and_then(|l| l.background.clone());
        let keep_bg =
            tpl.is_some_and(|t| t.background == slide.background && t.layout == slide.layout);
        if !keep_bg {
            let bg = if slide.background == inherited {
                None
            } else {
                let fill = self.fill_el(&ctx, slide.background.as_ref())?;
                Some(
                    El::new("p:bg").child_el(
                        El::new("p:bgPr")
                            .child_el(fill)
                            .child_el(El::new("a:effectLst")),
                    ),
                )
            };
            root.ensure("p:cSld", SLD_ORDER)
                .put(&["p:bg"], bg, CSLD_ORDER);
        }
        // 図形の並び
        let orig_container = El {
            name: "p:spTree".into(),
            attrs: Vec::new(),
            kids: orig_tree,
        };
        let (container_part, container_path) = match (&tpl_part, tree_path) {
            (Some(p), Some(path)) => (p.clone(), path),
            _ => (part.to_owned(), Vec::new()),
        };
        let mut kids = self.rebuild_tree(
            &ctx,
            &orig_container,
            &container_part,
            &container_path,
            &slide.shapes,
        )?;
        if !kids
            .iter()
            .any(|k| matches!(k, Kid::El(e) if e.name == "p:nvGrpSpPr"))
        {
            let mut header = minimal_tree_header();
            header.append(&mut kids);
            kids = header;
        }
        let mut tree = El {
            name: "p:spTree".into(),
            attrs: Vec::new(),
            kids,
        };
        unique_ids(&mut tree);
        let ids = shape_ids(&tree);
        let csld = root.ensure("p:cSld", SLD_ORDER);
        match csld.child_mut("p:spTree") {
            Some(t) => t.kids = tree.kids,
            None => csld.put(&["p:spTree"], Some(tree), CSLD_ORDER),
        }
        animation::write_timing(
            &mut root,
            tpl.map_or(&[][..], |t| &t.animation[..]),
            &live_steps(&slide.animation, &ids),
        )?;
        fix_timing(&mut root, &ids);
        self.write_notes(part, slide.notes.as_ref(), base, tpl)?;
        // 元と同じ木なら書き直さない（部品のバイト列を保つ）
        if let (Some(d), false) = (&orig_doc, cross)
            && self.fits.is_empty()
            && same_els(&d.root, &root)
        {
            return Ok(());
        }
        let prolog = orig_doc
            .as_ref()
            .map_or_else(|| PROLOG.to_vec(), |d| d.prolog.clone());
        self.out
            .insert(part.to_owned(), Doc { prolog, root }.to_bytes());
        Ok(())
    }

    /// `presentation.xml` のスライドの並び（`p:sldIdLst`）を書き直す。消したスライドの関係を外し、
    /// 目的別スライドショーの参照とセクションも合わせる。
    fn write_slide_list(&mut self, order: &[String]) -> Result<(), SaveError> {
        let main = self.main_part()?;
        let mut doc = self.current_doc(&main)?;
        let cost = doc.cost();
        let mut root = std::mem::take(&mut doc.root);
        let rels = self.rels_doc(&main)?;
        // スライドの部品 → 関係の Id
        let by_part: HashMap<String, String> = rels
            .internal_targets()
            .into_iter()
            .filter(|(id, _)| rels.get(id).is_some_and(|r| r.ty == REL_SLIDE))
            .map(|(id, t)| (part_key(&t), id))
            .collect();
        let orig: Vec<El> = root
            .child("p:sldIdLst")
            .map(|l| l.els().cloned().collect())
            .unwrap_or_default();
        // r:id → 最初の項目（スライドの数の二乗にならないように）
        let mut orig_by_rid: HashMap<&str, &El> = HashMap::new();
        for e in &orig {
            if let Some(r) = e.attr("r:id") {
                orig_by_rid.entry(r).or_insert(e);
            }
        }
        let sld_id = |e: &El| e.attr("id").and_then(|v| v.parse::<u32>().ok());
        let mut next_id = orig.iter().filter_map(sld_id).max().unwrap_or(255).max(255);
        let mut used_rids = HashSet::new();
        let mut list = Vec::new();
        let mut final_ids = Vec::new();
        for part in order {
            let key = part_key(part);
            let existing = by_part.get(&key).and_then(|rid| {
                orig_by_rid
                    .get(rid.as_str())
                    .map(|e| (rid.clone(), (*e).clone()))
            });
            let (rid, el) = match existing {
                Some((rid, el)) if !self.new_parts.contains(&key) => (rid, el),
                _ => {
                    next_id = next_id.saturating_add(1);
                    let rid = self.add_internal_rel(&main, REL_SLIDE, part)?;
                    let el = El::new("p:sldId").with("id", next_id).with("r:id", &rid);
                    (rid, el)
                }
            };
            if let Some(id) = sld_id(&el) {
                final_ids.push(id);
            }
            used_rids.insert(rid);
            list.push(Kid::El(el));
        }
        if next_id >= 2_147_483_648 {
            return Err(SaveError::Unsupported("スライドの番号が上限を超えました"));
        }
        // 読めなかったスライド（外部を指すなど）の項目は、理解しないものとして後ろに残す
        let slide_rids: HashSet<&String> = by_part.values().collect();
        let mut removed_rids = HashSet::new();
        let mut first_seen = HashSet::new();
        for e in &orig {
            let dup = e.attr("r:id").is_some_and(|r| !first_seen.insert(r));
            match e.attr("r:id") {
                // 同じ r:id の2つ目以降（読み込みで飛ばした重複）は、スライドが残るなら項目も残す
                Some(rid) if dup && used_rids.contains(rid) => {
                    list.push(Kid::El(e.clone()));
                }
                Some(rid) if slide_rids.contains(&rid.to_owned()) => {
                    if !used_rids.contains(rid) {
                        removed_rids.insert(rid.to_owned());
                    }
                }
                _ => list.push(Kid::El(e.clone())),
            }
        }
        let rels = self.rels_doc(&main)?;
        for rid in &removed_rids {
            rels.remove(rid);
        }
        root.ensure("p:sldIdLst", PRES_ORDER).kids = list;
        if !removed_rids.is_empty() {
            root.remove_where(&|e: &El| {
                e.name != "p:sldId" && e.attr("r:id").is_some_and(|r| removed_rids.contains(r))
            });
        }
        fix_sections(&mut root, &final_ids);
        self.out.insert(
            main,
            Doc {
                prolog: doc.prolog.clone(),
                root,
            }
            .to_bytes(),
        );
        self.budget.give(cost);
        Ok(())
    }

    // ===== 写す要素の関係 =====

    /// 部品 `src` から写した要素 `el` の関係（`r:` の属性）を、書き出す部品の関係に付け替える。
    /// グラフは部品ごと複製する（値は `shapes` の中の同じグラフの資料モデルに合わせる）。
    /// 写し元の祖先の名前空間宣言も `el` に足す。`ancestors` は写し元の祖先の要素。
    pub(crate) fn remap(
        &mut self,
        ctx: &Ctx,
        src: &str,
        el: &mut El,
        shape: Option<&Shape>,
        ancestors: &[&El],
    ) -> Result<(), SaveError> {
        for a in ancestors {
            for (k, v) in a.attrs.iter().filter(|(k, _)| k.starts_with("xmlns")) {
                let declared =
                    el.attr(k).is_some() || ctx.root_ns.iter().any(|(rk, rv)| rk == k && rv == v);
                if !declared {
                    el.attrs.push((k.clone(), v.clone()));
                }
            }
        }
        let mut ids: Vec<String> = Vec::new();
        el.walk(&mut |e| {
            for (k, v) in &e.attrs {
                if k.starts_with("r:") && !v.is_empty() && !ids.contains(v) {
                    ids.push(v.clone());
                }
            }
        });
        let mut map: HashMap<String, String> = HashMap::new();
        for id in ids {
            let Some(rel) = self.rel(src, &id)? else {
                continue; // 関係の無い Id（壊れた参照）はそのまま
            };
            let new_id = if rel.external {
                self.add_rel(&ctx.target, &rel)?
            } else {
                let Ok(t) = resolve_target(src, &rel.target) else {
                    continue;
                };
                let t = if rel.ty.ends_with("/chart") {
                    let now = shape.and_then(|s| find_chart(s, &t));
                    self.duplicate_chart(&t, now)?
                } else if rel.ty.ends_with("/diagramData") {
                    self.diagram_data(ctx, src, &t)?
                } else {
                    t
                };
                self.add_internal_rel(&ctx.target, &rel.ty, &t)?
            };
            map.insert(id, new_id);
        }
        el.walk_mut(&mut |e| {
            for (k, v) in e.attrs.iter_mut() {
                if k.starts_with("r:")
                    && let Some(n) = map.get(v.as_str())
                {
                    *v = n.clone();
                }
            }
        });
        Ok(())
    }
}

/// 画像の拡張子。中身の先頭（PNG・JPEG・GIF）で決め、分からなければ部品名の拡張子（無ければ `bin`）。
pub(crate) fn image_ext(data: &[u8], part: &str) -> String {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "png".to_owned();
    }
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "jpeg".to_owned();
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return "gif".to_owned();
    }
    part.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| {
            !e.is_empty()
                && e.len() <= 5
                && e.bytes().all(|b| b.is_ascii_alphanumeric())
                && e != "xml"
                && e != "rels"
        })
        .unwrap_or_else(|| "bin".to_owned())
}

pub(crate) fn image_content_type(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" | "dib" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "emf" => "image/x-emf",
        "wmf" => "image/x-wmf",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// 図形（グループの中を含む）のうち、部品 `part` のグラフの資料モデル。
fn find_chart<'s>(s: &'s Shape, part: &str) -> Option<&'s Chart> {
    match &s.kind {
        ShapeKind::Chart(c) if part_key(&c.part) == part_key(part) => c.chart.as_ref(),
        ShapeKind::Group { children, .. } => children.iter().find_map(|c| find_chart(c, part)),
        _ => None,
    }
}

/// 元の木と同じか（子要素の間の空白などの生の文字は比べない）。
fn same_els(a: &El, b: &El) -> bool {
    a.name == b.name
        && a.attrs == b.attrs
        && a.els().count() == b.els().count()
        && a.els().zip(b.els()).all(|(x, y)| same_els(x, y))
        && raw_text(a) == raw_text(b)
}

fn raw_text(e: &El) -> Vec<&[u8]> {
    e.kids
        .iter()
        .filter_map(|k| match k {
            // `a:t` の中の空白は本文なので比べる（字下げの改行だけを無視する）
            Kid::Raw(r) if e.name == "a:t" || !r.iter().all(u8::is_ascii_whitespace) => {
                Some(r.as_slice())
            }
            _ => None,
        })
        .collect()
}

/// 書き出すスライドのルートに、生成する要素の接頭辞（`a:`・`p:`・`r:`）の宣言があることを確かめる。
fn ensure_ns(root: &mut El) -> Result<(), SaveError> {
    for (prefix, uri) in [("xmlns:a", NS_A), ("xmlns:p", NS_P), ("xmlns:r", NS_R)] {
        match root.attr(prefix) {
            Some(v) if v == uri => {}
            Some(_) => {
                return Err(SaveError::Unsupported(
                    "名前空間の接頭辞が標準と違う資料はまだ保存できません",
                ));
            }
            None => root.set(prefix, Some(uri.to_owned())),
        }
    }
    Ok(())
}

fn minimal_tree_header() -> Vec<Kid> {
    vec![
        Kid::El(
            El::new("p:nvGrpSpPr")
                .child_el(El::new("p:cNvPr").with("id", 1).with("name", ""))
                .child_el(El::new("p:cNvGrpSpPr"))
                .child_el(El::new("p:nvPr")),
        ),
        Kid::El(
            El::new("p:grpSpPr").child_el(
                El::new("a:xfrm")
                    .child_el(El::new("a:off").with("x", 0).with("y", 0))
                    .child_el(El::new("a:ext").with("cx", 0).with("cy", 0))
                    .child_el(El::new("a:chOff").with("x", 0).with("y", 0))
                    .child_el(El::new("a:chExt").with("cx", 0).with("cy", 0)),
            ),
        ),
    ]
}

fn minimal_slide() -> El {
    El::new("p:sld")
        .with("xmlns:a", NS_A)
        .with("xmlns:r", NS_R)
        .with("xmlns:p", NS_P)
        .child_el(El::new("p:cSld").child_el(El {
            name: "p:spTree".into(),
            attrs: Vec::new(),
            kids: minimal_tree_header(),
        }))
        .child_el(El::new("p:clrMapOvr").child_el(El::new("a:masterClrMapping")))
}

/// 図形の `p:cNvPr/@id` を重ならないようにする（後から足した図形の番号を振り直す）。
/// `mc:Fallback` の中は `mc:Choice` と同じ番号を持つ決まりなので数えない。
fn unique_ids(tree: &mut El) {
    let mut max = 0u32;
    tree.walk(&mut |e| {
        if e.name == "p:cNvPr"
            && let Some(id) = e.attr("id").and_then(|v| v.parse::<u32>().ok())
        {
            max = max.max(id);
        }
    });
    let mut used = HashSet::new();
    fn walk(e: &mut El, used: &mut HashSet<u32>, max: &mut u32) {
        if e.name == "mc:Fallback" {
            return;
        }
        if e.name == "p:cNvPr" {
            let id = e.attr("id").and_then(|v| v.parse::<u32>().ok());
            match id {
                Some(id) if id != 0 && used.insert(id) => {}
                _ => {
                    *max = max.saturating_add(1);
                    used.insert(*max);
                    e.set("id", Some(max.to_string()));
                }
            }
        }
        for k in e.els_mut() {
            walk(k, used, max);
        }
    }
    walk(tree, &mut used, &mut max);
}

/// 消した図形を指す動きを除いた手順。手順の先頭の効果が消えても、クリックで始まることは変えない。
fn live_steps<'s>(steps: &'s [AnimationStep], ids: &HashSet<String>) -> Cow<'s, [AnimationStep]> {
    let alive = |e: &Effect| ids.contains(&e.shape_id.to_string());
    if steps.iter().all(|s| s.effects.iter().all(alive)) {
        return Cow::Borrowed(steps);
    }
    let mut out = steps.to_vec();
    for step in &mut out {
        step.effects.retain(alive);
        if let (true, Some(first)) = (step.on_click, step.effects.first_mut()) {
            first.start = EffectStart::OnClick;
        }
    }
    out.retain(|s| !s.effects.is_empty());
    Cow::Owned(out)
}

fn shape_ids(tree: &El) -> HashSet<String> {
    let mut ids = HashSet::new();
    tree.walk(&mut |e| {
        if e.name == "p:cNvPr"
            && let Some(id) = e.attr("id")
        {
            ids.insert(id.to_owned());
        }
    });
    ids
}

/// アニメーション（`p:timing`）から、無くなった図形を指す効果と組み立ての指定を外す。
/// 空になった時間の入れ物も外し、主シーケンスが空になれば `p:timing` ごと外す（PowerPoint の修復を避ける）。
fn fix_timing(root: &mut El, ids: &HashSet<String>) {
    let Some(timing) = root.child_mut("p:timing") else {
        return;
    };
    let missing = |e: &El| {
        let mut bad = false;
        e.walk(&mut |x| {
            if x.local() == "spTgt" && x.attr("spid").is_some_and(|id| !ids.contains(id)) {
                bad = true;
            }
        });
        bad
    };
    let mut changed = false;
    fn prune(e: &mut El, missing: &dyn Fn(&El) -> bool, changed: &mut bool) {
        let before = e.els().count();
        e.kids.retain(|k| match k {
            Kid::El(x) => {
                let effect = x.name == "p:par"
                    && x.child("p:cTn")
                        .is_some_and(|c| c.attr("presetClass").is_some());
                !(effect && missing(x))
            }
            Kid::Raw(_) => true,
        });
        for k in e.els_mut() {
            prune(k, missing, changed);
        }
        // 子を失って空になった時間の入れ物（p:par / p:seq）を外す
        e.kids.retain(|k| match k {
            Kid::El(x) if matches!(x.name.as_str(), "p:par" | "p:seq") => x
                .child("p:cTn")
                .and_then(|c| c.child("p:childTnLst"))
                .is_none_or(|l| l.els().count() > 0),
            _ => true,
        });
        if e.els().count() != before {
            *changed = true;
        }
    }
    prune(timing, &missing, &mut changed);
    if !changed {
        return;
    }
    if let Some(bld) = timing.child_mut("p:bldLst") {
        bld.kids.retain(
            |k| !matches!(k, Kid::El(x) if x.attr("spid").is_some_and(|id| !ids.contains(id))),
        );
    }
    let empty = timing.child("p:tnLst").is_none_or(|l| l.els().count() == 0);
    if empty {
        root.put(&["p:timing"], None, SLD_ORDER);
    }
}

/// セクション（`p14:sectionLst`）の中のスライドの番号を、新しい並び `ids` に合わせる。
/// 動かしていないスライドは元のセクションに残し、動かしたスライドと新しいスライドは直前の
/// スライドのセクション（行き先）に入れる（PowerPoint と同じ）。
fn fix_sections(root: &mut El, ids: &[u32]) {
    let mut done = false;
    root.walk_mut(&mut |e| {
        if done || e.local() != "sectionLst" {
            return;
        }
        done = true;
        let sections: Vec<usize> = e
            .kids
            .iter()
            .enumerate()
            .filter(|(_, k)| matches!(k, Kid::El(x) if x.local() == "section"))
            .map(|(i, _)| i)
            .collect();
        if sections.is_empty() {
            return;
        }
        let mut member: HashMap<u32, usize> = HashMap::new();
        let mut id_name = String::from("p14:sldId");
        for (si, &ki) in sections.iter().enumerate() {
            if let Some(Kid::El(sec)) = e.kids.get(ki) {
                for l in sec.els().filter(|x| x.local() == "sldIdLst") {
                    for s in l.els() {
                        id_name = s.name.clone();
                        if let Some(id) = s.attr("id").and_then(|v| v.parse().ok()) {
                            member.insert(id, si);
                        }
                    }
                }
            }
        }
        let stayed = stayed(ids, &member);
        let mut prev = 0usize;
        let assigned: Vec<(u32, usize)> = ids
            .iter()
            .zip(stayed)
            .map(|(&id, s)| {
                prev = s.unwrap_or(prev);
                (id, prev)
            })
            .collect();
        for (si, &ki) in sections.iter().enumerate() {
            if let Some(Kid::El(sec)) = e.kids.get_mut(ki) {
                let list = sec.els_mut().find(|x| x.local() == "sldIdLst");
                if let Some(list) = list {
                    list.kids = assigned
                        .iter()
                        .filter(|(_, s)| *s == si)
                        .map(|(id, _)| Kid::El(El::new(&id_name).with("id", id)))
                        .collect();
                }
            }
        }
    });
}

/// 動かしていないとみなすスライドのセクション（それ以外は `None`）。並びに沿ってセクションが
/// 戻らない最も長い列。同じ長さなら前のセクションを残す列を選ぶ（前へ動かした枚が行き先に入る）。
fn stayed(ids: &[u32], member: &HashMap<u32, usize>) -> Vec<Option<usize>> {
    // tails[n]: 長さ n+1 の列の末尾の (セクション, 位置)。
    let mut tails: Vec<(usize, usize)> = Vec::new();
    let mut back = vec![None; ids.len()];
    for (i, id) in ids.iter().enumerate() {
        let Some(&s) = member.get(id) else {
            continue;
        };
        let n = tails.partition_point(|t| t.0 <= s);
        back[i] = n.checked_sub(1).map(|n| tails[n].1);
        match tails.get_mut(n) {
            Some(t) => *t = (s, i),
            None => tails.push((s, i)),
        }
    }
    let mut out = vec![None; ids.len()];
    let mut at = tails.last().map(|t| t.1);
    while let Some(i) = at {
        out[i] = member.get(&ids[i]).copied();
        at = back[i];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn save_budget_overflow_stops_the_save() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/basic.pptx"
        );
        let bytes = std::fs::read(path).unwrap(); // allow-compliance
        let pkg =
            ppew_core::package::open_package_bytes(bytes, &ppew_core::package::Limits::default())
                .unwrap(); // allow-compliance
        let base = crate::load_presentation(&pkg).unwrap(); // allow-compliance
        let part = base.slides[0].source.part.clone();
        fn too_large<T>(r: &Result<T, SaveError>) -> bool {
            matches!(r, Err(SaveError::Unsupported(m)) if *m == crate::raw::TOO_LARGE)
        }
        // 読めない部品は None、予算切れは Err（黙って資料モデルから書き直さない）
        let mut w = Writer::new(&pkg, &base).unwrap(); // allow-compliance
        assert!(matches!(w.doc_or_none("/ppt/none.xml"), Ok(None)));
        w.budget = Budget::new(0);
        assert!(too_large(&w.doc_or_none(&part)));
        let mut w = Writer::new(&pkg, &base).unwrap(); // allow-compliance
        assert!(matches!(w.doc_or_none(&part), Ok(Some(_))));
        // 変えた資料の保存は予算切れで失敗し、劣化した zip を返さない
        let mut pres = base.clone();
        let shape = pres.slides[0]
            .shapes
            .iter_mut()
            .find(|s| !s.inherited)
            .unwrap(); // allow-compliance
        shape.transform.rotation += 1;
        let mut w = Writer::new(&pkg, &base).unwrap(); // allow-compliance
        w.budget = Budget::new(0);
        assert!(too_large(&w.run(&pres)));
    }

    /// 5s28: スライドを書き終えると、元の木のキャッシュと写しの額は予算に戻る（残る額は関係の木だけ）。
    #[test]
    fn written_slide_trees_are_returned_to_the_budget() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/basic.pptx"
        );
        let bytes = std::fs::read(path).unwrap(); // allow-compliance
        let pkg =
            ppew_core::package::open_package_bytes(bytes, &ppew_core::package::Limits::default())
                .unwrap(); // allow-compliance
        let base = crate::load_presentation(&pkg).unwrap(); // allow-compliance
        let mut pres = base.clone();
        let shape = pres.slides[0]
            .shapes
            .iter_mut()
            .find(|s| !s.inherited)
            .unwrap(); // allow-compliance
        shape.transform.rotation += 1;
        let mut w = Writer::new(&pkg, &base).unwrap(); // allow-compliance
        let rels_cost = |w: &Writer<'_>| w.rels.values().map(|r| r.doc.cost()).sum::<usize>();
        let (left0, rels0) = (w.budget.left(), rels_cost(&w));
        w.run(&pres).unwrap(); // allow-compliance
        assert!(!w.out.is_empty());
        assert_eq!(w.lease, 0);
        assert!(w.docs.keys().all(|k| !k.starts_with("/ppt/slides/")));
        assert_eq!(left0 - w.budget.left(), rels_cost(&w) - rels0);
    }

    #[test]
    fn relative_targets() {
        assert_eq!(
            relative(
                "/ppt/slides/slide1.xml",
                "/ppt/slideLayouts/slideLayout2.xml"
            ),
            "../slideLayouts/slideLayout2.xml"
        );
        assert_eq!(
            relative("/ppt/presentation.xml", "/ppt/slides/slide 1.xml"),
            "slides/slide%201.xml"
        );
        assert_eq!(
            relative("/ppt/charts/chart1.xml", "/ppt/charts/style1.xml"),
            "style1.xml"
        );
        assert_eq!(
            relative("/", "/ppt/presentation.xml"),
            "ppt/presentation.xml"
        );
    }

    fn parse(s: &str) -> El {
        Doc::parse(s.as_bytes()).map(|d| d.root).unwrap_or_default()
    }

    #[test]
    fn sections_follow_new_order() {
        let xml = r#"<p:presentation xmlns:p="p" xmlns:p14="q"><p:extLst><p:ext><p14:sectionLst>
<p14:section name="A"><p14:sldIdLst><p14:sldId id="256"/><p14:sldId id="257"/></p14:sldIdLst></p14:section>
<p14:section name="B"><p14:sldIdLst><p14:sldId id="258"/><p14:sldId id="259"/></p14:sldIdLst></p14:section>
</p14:sectionLst></p:ext></p:extLst></p:presentation>"#;
        let lists = |ids: &[u32]| {
            let mut root = parse(xml);
            fix_sections(&mut root, ids);
            let mut lists = Vec::new();
            root.walk(&mut |e| {
                if e.local() == "sldIdLst" {
                    lists.push(attr_list(e, "id"));
                }
            });
            lists
        };
        // 257 を消し、258 を先頭へ動かし、新しい 300 を 256 の後ろに足す
        assert_eq!(
            lists(&[258, 256, 300, 259]),
            [vec!["258", "256", "300"], vec!["259"]]
        );
        // B の 1 枚を A の中へ。ほかの章は崩れない
        assert_eq!(
            lists(&[256, 259, 257, 258]),
            [vec!["256", "259", "257"], vec!["258"]]
        );
        // A の 1 枚を末尾（B の中）へ
        assert_eq!(
            lists(&[257, 258, 259, 256]),
            [vec!["257"], vec!["258", "259", "256"]]
        );
    }

    #[test]
    fn timing_drops_effects_of_deleted_shapes() {
        let mut root = parse(
            r#"<p:sld xmlns:p="p"><p:timing><p:tnLst><p:par><p:cTn id="1"><p:childTnLst><p:seq><p:cTn id="2" nodeType="mainSeq"><p:childTnLst>
<p:par><p:cTn id="3"><p:childTnLst><p:par><p:cTn id="4"><p:childTnLst>
<p:par><p:cTn id="5" presetClass="entr"><p:childTnLst><p:set><p:cBhvr><p:tgtEl><p:spTgt spid="7"/></p:tgtEl></p:cBhvr></p:set></p:childTnLst></p:cTn></p:par>
</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>
</p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst><p:bldP spid="7" grpId="0"/></p:bldLst></p:timing></p:sld>"#,
        );
        let keep = root.clone();
        fix_timing(&mut root, &HashSet::from(["7".to_owned()]));
        assert_eq!(root, keep);
        fix_timing(&mut root, &HashSet::new());
        assert!(root.child("p:timing").is_none());
    }

    #[test]
    fn image_ext_from_magic_or_name() {
        assert_eq!(image_ext(b"\x89PNG\r\n\x1a\nrest", "x.gif"), "png");
        assert_eq!(image_ext(&[0xFF, 0xD8, 0xFF, 0xE0], "x.png"), "jpeg");
        assert_eq!(image_ext(b"GIF87a..", "x.png"), "gif");
        assert_eq!(image_ext(b"GIF89a..", "x.png"), "gif");
        assert_eq!(image_ext(b"GIF88a..", "x.png"), "png");
        // 名前の拡張子: 英数字だけ・5文字まで・xml と rels は使わない
        for (part, ext) in [
            ("/ppt/media/a.EMF", "emf"),
            ("x.abcde", "abcde"),
            ("x.abcdef", "bin"),
            ("x.p-g", "bin"),
            ("x.", "bin"),
            ("x.xml", "bin"),
            ("x.rels", "bin"),
            ("noext", "bin"),
        ] {
            assert_eq!(image_ext(b"", part), ext, "{part}");
        }
    }

    #[test]
    fn image_content_types() {
        for (ext, ct) in [
            ("png", "image/png"),
            ("jpg", "image/jpeg"),
            ("jpeg", "image/jpeg"),
            ("jpe", "image/jpeg"),
            ("gif", "image/gif"),
            ("bmp", "image/bmp"),
            ("dib", "image/bmp"),
            ("tif", "image/tiff"),
            ("tiff", "image/tiff"),
            ("emf", "image/x-emf"),
            ("wmf", "image/x-wmf"),
            ("svg", "image/svg+xml"),
            ("bin", "application/octet-stream"),
            ("PNG", "application/octet-stream"),
        ] {
            assert_eq!(image_content_type(ext), ct, "{ext}");
        }
    }

    #[test]
    fn unique_ids_renumbers_later_duplicates() {
        let mut tree = parse(
            r#"<p:spTree xmlns:p="p" xmlns:mc="m"><p:cNvPr id="1"/><p:cNvPr id="3"/><p:cNvPr id="3"/><mc:AlternateContent><mc:Choice><p:cNvPr id="9"/></mc:Choice><mc:Fallback><p:cNvPr id="9"/></mc:Fallback></mc:AlternateContent></p:spTree>"#,
        );
        unique_ids(&mut tree);
        let ids: Vec<String> = {
            let mut v = Vec::new();
            tree.walk(&mut |e| v.extend(e.attr("id").map(str::to_owned)));
            v
        };
        assert_eq!(ids, ["1", "3", "10", "9", "9"]);
    }

    // ===== SH-M5-1m-k: missed の変異を値で捕まえる =====

    const BASIC: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/basic.pptx"
    );

    type Edit<'e> = (&'e str, &'e dyn Fn(&str) -> String);

    /// basic.pptx の部品を `edits` で書き換えたパッケージ。
    fn patched(edits: &[Edit<'_>]) -> Package {
        use std::io::Read;
        let src = std::fs::read(BASIC).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(src)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if let Some((_, edit)) = edits.iter().find(|(n, _)| *n == name) {
                let edited = edit(std::str::from_utf8(&data).unwrap());
                assert_ne!(edited.as_bytes(), &data[..], "{name} が変わっていない");
                data = edited.into_bytes();
            }
            out.start_file(name, opts).unwrap();
            out.write_all(&data).unwrap();
        }
        let bytes = out.finish().unwrap().into_inner();
        ppew_core::package::open_package_bytes(bytes, &ppew_core::package::Limits::default())
            .unwrap()
    }

    fn basic() -> (Package, Presentation) {
        let pkg = patched(&[]);
        let base = crate::load_presentation(&pkg).unwrap();
        (pkg, base)
    }

    fn rels_of(part: &str, items: &[(&str, &str, &str, bool)]) -> RelsDoc {
        let mut s = format!(r#"<Relationships xmlns="{NS_RELS}">"#);
        for (id, ty, t, ext) in items {
            let mode = if *ext {
                r#" TargetMode="External""#
            } else {
                ""
            };
            s += &format!(r#"<Relationship Id="{id}" Type="{ty}" Target="{t}"{mode}/>"#);
        }
        s += "</Relationships>";
        RelsDoc::new(part.to_owned(), Doc::parse(s.as_bytes()).unwrap(), false)
    }

    fn attr_list(e: &El, name: &str) -> Vec<String> {
        let mut v = Vec::new();
        e.walk(&mut |x| v.extend(x.attr(name).map(str::to_owned)));
        v
    }

    /// 同じ関係（外部かどうかも含めて）は同じ Id、新しい関係は使われていない最小の `rId{件数+1}` 以上。
    #[test]
    fn rels_add_reuses_same_and_skips_used_ids() {
        let mut r = rels_of(
            "/ppt/slides/slide1.xml",
            &[
                ("rId1", REL_HYPERLINK, "https://a.example.com/", true),
                ("rId3", REL_IMAGE, "../media/x.png", false),
            ],
        );
        let rel = |ty: &str, target: &str, external: bool| Rel {
            ty: ty.into(),
            target: target.into(),
            external,
        };
        assert_eq!(
            r.add(&rel(REL_HYPERLINK, "https://a.example.com/", true)),
            "rId1"
        );
        assert_eq!(r.add(&rel(REL_IMAGE, "../media/x.png", false)), "rId3");
        assert!(!r.dirty);
        // 2件使われているので rId3 から探し、rId3 は使われているので rId4
        assert_eq!(r.add(&rel(REL_IMAGE, "../media/y.png", false)), "rId4");
        assert_eq!(r.add(&rel(REL_HYPERLINK, "../media/x.png", false)), "rId5");
        assert!(r.dirty);
        assert_eq!(
            attr_list(&r.doc.root, "Id"),
            ["rId1", "rId3", "rId4", "rId5"]
        );
        assert_eq!(
            r.get("rId4").map(|g| g.target),
            Some("../media/y.png".to_owned())
        );
    }

    #[test]
    fn path_of_follows_named_children() {
        let root = El::new("r")
            .child_el(El::new("x"))
            .child_el(El::new("b"))
            .child_el(El::new("c").child_el(El::new("y")).child_el(El::new("d")));
        assert_eq!(path_of(&root, &["c", "d"]), Some(vec![2, 1]));
        assert_eq!(path_of(&root, &["b"]), Some(vec![1]));
        assert_eq!(path_of(&root, &[]), Some(vec![]));
        assert_eq!(path_of(&root, &["c", "z"]), None);
    }

    /// 内容の種類: Override は部品名（大文字小文字を区別しない）で引き、Default は無い拡張子だけ足す。
    #[test]
    fn content_types_override_and_default() {
        let (pkg, base) = basic();
        let mut w = Writer::new(&pkg, &base).unwrap();
        let ct = br#"<Types xmlns="t"><Default Extension="PNG" ContentType="image/png"/><Override PartName="/ppt/A.xml" ContentType="ca"/><Override PartName="/ppt/b.xml" ContentType="cb"/></Types>"#;
        w.content_types = Some((Doc::parse(ct).unwrap(), false));
        assert_eq!(w.override_of("/ppt/a.xml").unwrap().as_deref(), Some("ca"));
        assert_eq!(w.override_of("/PPT/B.xml").unwrap().as_deref(), Some("cb"));
        assert_eq!(w.override_of("/ppt/c.xml").unwrap(), None);
        w.add_default("png", "image/x").unwrap();
        let defaults = |w: &Writer<'_>| {
            w.content_types
                .as_ref()
                .map(|(d, dirty)| (attr_list(&d.root, "Extension"), *dirty))
        };
        assert_eq!(defaults(&w), Some((vec!["PNG".to_owned()], false)));
        w.add_default("gif", "image/gif").unwrap();
        assert_eq!(
            defaults(&w),
            Some((vec!["PNG".to_owned(), "gif".to_owned()], true))
        );
        let ct = w
            .content_types
            .as_ref()
            .map(|(d, _)| d.root.clone())
            .unwrap();
        assert_eq!(attr_list(&ct, "ContentType")[3], "image/gif");
    }

    /// SmartArt のデータ: 最初の dataModelExt の関係を書き出す部品に足し（内部は相対を付け替える）、
    /// Id が変わるときだけ dataModelExt の relId を直した写しにする。
    #[test]
    fn diagram_data_copies_with_the_new_rel_id() {
        let (pkg, base) = basic();
        let mut w = Writer::new(&pkg, &base).unwrap();
        let (src, data) = ("/ppt/slides/slide9.xml", "/ppt/diagrams/data9.xml");
        w.rels.insert(
            part_key(src),
            rels_of(
                src,
                &[
                    (
                        "rId1",
                        "t/diagramDrawing",
                        "../diagrams/drawing9.xml",
                        false,
                    ),
                    ("rId2", "t/other", "../diagrams/other.xml", false),
                ],
            ),
        );
        let xml = br#"<dgm:dataModel xmlns:dgm="d" xmlns:dsp="s"><dgm:extLst><dsp:dataModelExt relId="rId1"/><dsp:dataModelExt relId="rId2"/></dgm:extLst><dgm:x relId="rId1"/></dgm:dataModel>"#;
        w.docs
            .insert(part_key(data), Rc::new(Doc::parse(xml).unwrap()));
        // 書き出す部品の rId1 は別の関係なので、足した関係は rId2 になる
        let target = "/ppt/a/b/slide10.xml";
        w.rels.insert(
            part_key(target),
            rels_of(target, &[("rId1", "t/y", "z.xml", false)]),
        );
        let ctx = |t: &str| Ctx {
            target: t.to_owned(),
            root_ns: Vec::new(),
        };
        let name = w.diagram_data(&ctx(target), src, data).unwrap();
        assert_eq!(name, "/ppt/diagrams/data1.xml");
        let added = w.rels[&part_key(target)].get("rId2").unwrap();
        assert_eq!(
            (added.ty.as_str(), added.target.as_str()),
            ("t/diagramDrawing", "../../diagrams/drawing9.xml")
        );
        let copy = Doc::parse(&w.out[&name]).unwrap();
        assert_eq!(attr_list(&copy.root, "relId"), ["rId2", "rId2", "rId1"]);
        // 同じ Id になるときは元のデータの部品をそのまま使う
        let other = "/ppt/c/slide11.xml";
        assert_eq!(w.diagram_data(&ctx(other), src, data).unwrap(), data);
        assert_eq!(
            w.rels[&part_key(other)].get("rId1").map(|r| r.target),
            Some("../diagrams/drawing9.xml".to_owned())
        );
    }

    /// 消した部品の先は辿らない。
    #[test]
    fn reachable_does_not_follow_removed_parts() {
        let (pkg, base) = basic();
        let mut w = Writer::new(&pkg, &base).unwrap();
        let (main, slide) = ("/ppt/presentation.xml", "/ppt/slides/slide1.xml");
        assert!(w.orig_reachable.contains(&part_key(slide)));
        w.removed.insert(part_key(main));
        let now = w.reachable().unwrap();
        assert!(now.contains(&part_key(main)));
        assert!(!now.contains(&part_key(slide)));
    }

    /// 使われなかった新しい画像の部品は消し、他の画像は残す。
    #[test]
    fn garbage_drops_only_unused_new_media() {
        let (pkg, base) = basic();
        let mut w = Writer::new(&pkg, &base).unwrap();
        let unused = "/ppt/media/new1.png";
        let kept = "/ppt/media/image1.png";
        w.media.insert(unused.into(), Arc::from(&b"x"[..]));
        w.media.insert(kept.into(), Arc::from(&b"y"[..]));
        w.new_parts.insert(part_key(unused));
        w.collect_garbage().unwrap();
        assert_eq!(w.media.keys().collect::<Vec<_>>(), [kept]);
        assert!(w.removed.contains(&part_key(unused)));
    }

    fn saved_part(pkg: &Package, base: &Presentation, pres: &Presentation, part: &str) -> String {
        let out = save_presentation_to_vec(pkg, base, pres).unwrap();
        let out =
            ppew_core::package::open_package_bytes(out, &ppew_core::package::Limits::default())
                .unwrap();
        String::from_utf8(out.read_part(part).unwrap()).unwrap()
    }

    #[test]
    fn hiding_a_slide_writes_show_0() {
        let (pkg, base) = basic();
        let mut pres = base.clone();
        pres.slides[1].hidden = true;
        assert!(saved_part(&pkg, &base, &pres, "/ppt/slides/slide2.xml").contains(r#"show="0""#));
    }

    /// レイアウトの一覧が無い資料の新しいスライドは、写し元のスライドと同じレイアウトを指す。
    #[test]
    fn new_slide_without_layouts_uses_the_template_layout() {
        let (pkg, base) = basic();
        let mut bare = base.clone();
        bare.layouts.clear();
        let mut w = Writer::new(&pkg, &bare).unwrap();
        let name = w.new_slide(&base.slides[0]).unwrap();
        assert_eq!(name, "/ppt/slides/slide6.xml");
        let layout = w.rels[&part_key(&name)]
            .rels()
            .find(|e| e.attr("Type") == Some(REL_LAYOUT))
            .and_then(|e| e.attr("Target"))
            .map(str::to_owned);
        assert_eq!(layout.as_deref(), Some("../slideLayouts/slideLayout1.xml"));
    }

    /// 図形を変えて書き直すスライドでも、変えていない背景（理解しない bgRef）と、図形の間の
    /// 理解しない要素の位置はそのまま。
    #[test]
    fn rewritten_slide_keeps_background_and_unknown_element_in_place() {
        let edit = |s: &str| {
            s.replace(
                "<p:cSld><p:spTree>",
                r#"<p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg2"/></p:bgRef></p:bg><p:spTree>"#,
            )
            .replace("</p:sp><p:sp>", r#"</p:sp><x:k xmlns:x="urn:x"/><p:sp>"#)
        };
        let pkg = patched(&[("ppt/slides/slide1.xml", &edit)]);
        let base = crate::load_presentation(&pkg).unwrap();
        let mut pres = base.clone();
        let shape = pres.slides[0]
            .shapes
            .iter_mut()
            .find(|s| !s.inherited)
            .unwrap();
        shape.transform.rotation += 1;
        let xml = saved_part(&pkg, &base, &pres, "/ppt/slides/slide1.xml");
        assert!(xml.contains(r#"<p:bgRef idx="1001">"#) && xml.contains(r#"val="bg2""#));
        assert!(!xml.contains("p:bgPr"));
        let at = |s: &str| xml.find(s).unwrap();
        assert!(at("Title 1") < at("<x:k") && at("<x:k") < at("Subtitle 2"));
    }

    /// スライドの並び: 残るスライドは元の項目、新しいスライドは新しい番号、読めない項目は後ろに残し、
    /// 消したスライドの関係と目的別スライドショーの参照を外す。
    #[test]
    fn slide_list_keeps_entries_and_drops_removed_references() {
        let pres_edit = |s: &str| {
            s.replace(
                "</p:sldIdLst>",
                r#"<p:sldId id="300" r:id="rId20"/><p:sldId id="400" r:id="rId99"/></p:sldIdLst>"#,
            )
            .replace(
                "<p:defaultTextStyle>",
                r#"<p:custShowLst><p:custShow name="c" id="0"><p:sldLst><p:sld r:id="rId9"/><p:sld r:id="rId8"/></p:sldLst></p:custShow></p:custShowLst><p:defaultTextStyle>"#,
            )
        };
        // 部品の無いスライドへの関係（新しいスライドの名前と重なる）
        let rels_edit = |s: &str| {
            s.replace(
                "</Relationships>",
                &format!(r#"<Relationship Id="rId20" Type="{REL_SLIDE}" Target="slides/slide6.xml"/></Relationships>"#),
            )
        };
        let pkg = patched(&[
            ("ppt/presentation.xml", &pres_edit),
            ("ppt/_rels/presentation.xml.rels", &rels_edit),
        ]);
        let base = basic().1;
        let mut w = Writer::new(&pkg, &base).unwrap();
        let new = w.new_part_name("/ppt/slides/", "slide", ".xml");
        assert_eq!(new, "/ppt/slides/slide6.xml");
        w.new_parts.insert(part_key(&new));
        let order: Vec<String> = [2, 1, 4, 5]
            .iter()
            .map(|n| format!("/ppt/slides/slide{n}.xml"))
            .chain([new])
            .collect();
        w.write_slide_list(&order).unwrap();
        let main = "/ppt/presentation.xml";
        let root = Doc::parse(&w.out[main]).unwrap().root;
        let list: Vec<(String, String)> = root
            .child("p:sldIdLst")
            .unwrap()
            .els()
            .map(|e| {
                (
                    e.attr("id").unwrap_or_default().to_owned(),
                    e.attr("r:id").unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let want = [
            ("257", "rId8"),
            ("256", "rId7"),
            ("259", "rId10"),
            ("260", "rId11"),
            ("401", "rId20"),
            ("400", "rId99"),
        ]
        .map(|(a, b)| (a.to_owned(), b.to_owned()));
        assert_eq!(list, want);
        let shows = root.child("p:custShowLst").unwrap();
        assert_eq!(attr_list(shows, "r:id"), ["rId8"]);
        let rels = &w.rels[&part_key(main)];
        assert!(rels.get("rId9").is_none());
        assert!(rels.get("rId8").is_some());
    }

    /// 写す要素: 祖先の名前空間宣言は、要素にも書き出す部品のルートにも同じ宣言が無いときだけ足す。
    /// 関係の Id として付け替えるのは `r:` の属性だけ。
    #[test]
    fn remap_declares_missing_namespaces_and_only_follows_r_attrs() {
        let (pkg, base) = basic();
        let mut w = Writer::new(&pkg, &base).unwrap();
        let (src, target) = ("/ppt/slides/slide8.xml", "/ppt/slides/slide9.xml");
        w.rels.insert(
            part_key(src),
            rels_of(
                src,
                &[
                    ("rId1", REL_IMAGE, "../media/a.png", false),
                    ("rId2", REL_IMAGE, "../media/b.png", false),
                ],
            ),
        );
        let anc = El::new("p:sld")
            .with("xmlns:x", "urn:x")
            .with("xmlns:a", NS_A)
            .with("xmlns:y", "urn:y")
            .with("xmlns:q", "urn:q");
        let ctx = Ctx {
            target: target.into(),
            root_ns: vec![
                ("xmlns:a".into(), NS_A.into()),
                ("xmlns:y".into(), "urn:other".into()),
            ],
        };
        let mut el = El::new("x:a")
            .with("xmlns:q", "urn:q2")
            .with("name", "rId1")
            .child_el(El::new("x:b").with("r:embed", "rId2"));
        w.remap(&ctx, src, &mut el, None, &[&anc]).unwrap();
        let attrs: Vec<(&str, &str)> = el
            .attrs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            attrs,
            [
                ("xmlns:q", "urn:q2"),
                ("name", "rId1"),
                ("xmlns:x", "urn:x"),
                ("xmlns:y", "urn:y")
            ]
        );
        let rels = &w.rels[&part_key(target)];
        assert_eq!(rels.rels().count(), 1);
        let id = el.child("x:b").and_then(|b| b.attr("r:embed")).unwrap();
        assert_eq!(
            rels.get(id).map(|r| r.target),
            Some("../media/b.png".to_owned())
        );
    }

    #[test]
    fn find_chart_matches_the_part_inside_groups() {
        let (_, base) = basic();
        let chart = |part: &str, title: &str| {
            let mut s = base.slides[0].shapes[0].clone();
            s.kind = ShapeKind::Chart(ppew_core::model::ChartRef {
                part: part.into(),
                chart: Some(Chart {
                    title: Some(title.into()),
                    ..Chart::default()
                }),
            });
            s
        };
        let one = chart("/ppt/charts/chart1.xml", "one");
        let mut group = base.slides[0].shapes[0].clone();
        group.kind = ShapeKind::Group {
            child_rect: ppew_core::model::Rect::default(),
            children: vec![one.clone(), chart("/ppt/charts/chart2.xml", "two")],
        };
        let title = |s: &Shape, p: &str| find_chart(s, p).and_then(|c| c.title.clone());
        assert_eq!(
            title(&group, "/PPT/charts/chart2.xml").as_deref(),
            Some("two")
        );
        assert_eq!(
            title(&one, "/ppt/charts/chart1.xml").as_deref(),
            Some("one")
        );
        assert_eq!(title(&one, "/ppt/charts/chart2.xml"), None);
    }

    #[test]
    fn same_els_ignores_only_whitespace_text() {
        let a = El::new("a")
            .with("x", 1)
            .child_el(El::new("b").child_el(El::new("c")))
            .child_el(El::new("d"));
        assert!(same_els(&a, &a.clone()));
        let changed = |f: &dyn Fn(&mut El)| {
            let mut b = a.clone();
            f(&mut b);
            same_els(&a, &b)
        };
        assert!(!changed(&|b| b.name = "z".into()));
        assert!(!changed(&|b| b.set("x", Some("2".into()))));
        assert!(!changed(&|b| b.kids.push(Kid::El(El::new("e")))));
        assert!(!changed(&|b| {
            if let Some(Kid::El(c)) = b.kids.first_mut() {
                c.name = "q".into();
            }
        }));
        assert!(changed(&|b| b.kids.push(Kid::Raw(b" \r\n\t".to_vec()))));
        assert!(!changed(&|b| b.kids.push(Kid::Raw(b"t".to_vec()))));
    }

    #[test]
    fn ensure_ns_adds_standard_prefixes_and_rejects_others() {
        let mut root = El::new("p:sld").with("xmlns:p", NS_P);
        ensure_ns(&mut root).unwrap();
        assert_eq!(root.attr("xmlns:a"), Some(NS_A));
        assert_eq!(root.attr("xmlns:p"), Some(NS_P));
        assert_eq!(root.attr("xmlns:r"), Some(NS_R));
        let mut other = El::new("p:sld").with("xmlns:a", "urn:other");
        assert!(matches!(
            ensure_ns(&mut other),
            Err(SaveError::Unsupported(_))
        ));
    }

    #[test]
    fn minimal_slide_has_the_tree_header() {
        let names = |kids: &[Kid]| -> Vec<String> {
            kids.iter()
                .filter_map(|k| match k {
                    Kid::El(e) => Some(e.name.clone()),
                    Kid::Raw(_) => None,
                })
                .collect()
        };
        let header = minimal_tree_header();
        assert_eq!(names(&header), ["p:nvGrpSpPr", "p:grpSpPr"]);
        let Some(Kid::El(nv)) = header.first() else {
            panic!("p:nvGrpSpPr が無い");
        };
        assert_eq!(nv.child("p:cNvPr").and_then(|c| c.attr("id")), Some("1"));
        let Some(Kid::El(gr)) = header.get(1) else {
            panic!("p:grpSpPr が無い");
        };
        let xfrm = gr.child("a:xfrm").unwrap();
        assert_eq!(names(&xfrm.kids), ["a:off", "a:ext", "a:chOff", "a:chExt"]);
        let slide = minimal_slide();
        assert_eq!(slide.name, "p:sld");
        assert_eq!(
            (
                slide.attr("xmlns:a"),
                slide.attr("xmlns:p"),
                slide.attr("xmlns:r")
            ),
            (Some(NS_A), Some(NS_P), Some(NS_R))
        );
        let tree = slide
            .child("p:cSld")
            .and_then(|c| c.child("p:spTree"))
            .unwrap();
        assert_eq!(tree.kids, header);
        assert!(
            slide
                .child("p:clrMapOvr")
                .and_then(|c| c.child("a:masterClrMapping"))
                .is_some()
        );
    }

    /// 同じクリックの効果のうち無くなった図形の分だけ外し、効果でない入れ物（p:excl）と残る図形の
    /// 組み立ての指定は残す。何も外さないときは組み立ての指定にも触らない。
    #[test]
    fn timing_drops_only_missing_effects() {
        let effect = |id: u32, spid: u32| {
            format!(
                r#"<p:par><p:cTn id="{id}" presetClass="entr"><p:childTnLst><p:set><p:cBhvr><p:tgtEl><p:spTgt spid="{spid}"/></p:tgtEl></p:cBhvr></p:set></p:childTnLst></p:cTn></p:par>"#
            )
        };
        let xml = format!(
            r#"<p:sld xmlns:p="p"><p:timing><p:tnLst><p:par><p:cTn id="1"><p:childTnLst><p:seq><p:cTn id="2" nodeType="mainSeq"><p:childTnLst><p:par><p:cTn id="3"><p:childTnLst><p:par><p:cTn id="4"><p:childTnLst>{}{}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:seq><p:excl><p:cTn id="20"><p:childTnLst/></p:cTn></p:excl></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst><p:bldP spid="7" grpId="0"/><p:bldP spid="8" grpId="0"/><p:bldP spid="9" grpId="0"/></p:bldLst></p:timing></p:sld>"#,
            effect(5, 7),
            effect(6, 8)
        );
        let ids = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<HashSet<_>>();
        let mut root = parse(&xml);
        let keep = root.clone();
        fix_timing(&mut root, &ids(&["7", "8"]));
        assert_eq!(root, keep);
        fix_timing(&mut root, &ids(&["8", "9"]));
        let timing = root.child("p:timing").unwrap();
        assert_eq!(attr_list(timing.child("p:tnLst").unwrap(), "spid"), ["8"]);
        assert_eq!(
            attr_list(timing.child("p:bldLst").unwrap(), "spid"),
            ["8", "9"]
        );
        let mut excl = 0;
        timing.walk(&mut |e| excl += usize::from(e.name == "p:excl"));
        assert_eq!(excl, 1);
    }

    #[test]
    fn sections_change_only_the_first_section_list() {
        let list = r#"<p14:sectionLst><p14:section name="A"><p14:sldIdLst><p14:sldId id="256"/><p14:sldId id="257"/></p14:sldIdLst></p14:section></p14:sectionLst>"#;
        let mut root = parse(&format!(
            r#"<p:presentation xmlns:p="p" xmlns:p14="q"><p:extLst><p:ext>{list}</p:ext><p:ext>{list}</p:ext></p:extLst></p:presentation>"#
        ));
        fix_sections(&mut root, &[257]);
        let mut lists = Vec::new();
        root.walk(&mut |e| {
            if e.local() == "sldIdLst" {
                lists.push(attr_list(e, "id"));
            }
        });
        assert_eq!(lists, [vec!["257"], vec!["256", "257"]]);
    }
}
