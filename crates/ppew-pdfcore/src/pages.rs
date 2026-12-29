//! ページ操作（PD-M4-3a、AC-014）: 並べ替え・回転・削除・空白ページの挿入・他の PDF のページの挿入・抽出。
//!
//! 作りが変わる操作なので**書き直し保存**（追記保存ではない）。lopdf の文書を組み直して全体を書く。
//! 署名のある PDF は書き直すと署名が無効になる。画面は [`PageDoc::invalidates_signatures`] で先に警告する。
//!
//! ページの木は開くときに平らにし、継承属性（/Resources /MediaBox /CropBox /Rotate）を各ページへ展開する。
//! 残ったページを指すしおり・リンク・名前つき移動先はそのまま生き、消えたページを指すものは落とす:
//! リンクの注釈は取り除き、しおりの項目も外す（生きた子を持つ親は、最初の子の行き先で残す）。
//!
//! ページ番号の付け方（/PageLabels）は区切りごとに保ち、区切りの中は並びの順に番号を振り直す。足したページは
//! 前のページの区切りに入る。
//!
//! 限界（shortcut）: ページを消すと構造木（/StructTreeRoot）は捨てる。他の PDF のページを全部挿入するときは
//! 欄（/AcroForm）と添付も持ち込むが、一部だけなら持ち込まない。他の PDF のしおり・移動先の名前・ページ番号の
//! 付け方は持ち込まない。暗号化した PDF は [`PageDoc::open_with_password`] だけが開く。

use std::collections::{BTreeMap, HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::load::{self, Limit, Limits, OpenError};
use crate::outline::MAX_OUTLINE_ITEMS;

/// ページ操作の失敗。文言に資料の中身を入れない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageError {
    /// 読めない・上限を超えた・暗号化（`OpenError::Password`）。
    Open(OpenError),
    /// ページ番号（0 始まり）や挿入位置が範囲の外。
    OutOfRange,
    /// 同じページを2回指定した。
    Duplicate,
    /// 回転が90度単位でない・用紙の大きさが正の有限値でない。
    BadArgument,
    /// 操作の結果、ページが0枚になる。
    NoPages,
}

impl From<OpenError> for PageError {
    fn from(e: OpenError) -> Self {
        Self::Open(e)
    }
}

impl std::fmt::Display for PageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open(e) => e.fmt(f),
            Self::OutOfRange => f.write_str("ページの指定が範囲の外です"),
            Self::Duplicate => f.write_str("同じページを2回指定しています"),
            Self::BadArgument => f.write_str("指定の値が正しくありません"),
            Self::NoPages => f.write_str("ページが1枚も残りません"),
        }
    }
}

impl std::error::Error for PageError {}

/// 継承できるページの属性。
const INHERIT: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
/// 空白ページの一辺の上限（pt。PDF の実装限界 14400）。
const MAX_SIDE: f32 = 14_400.0;
/// 名前つき移動先の木で調べる節の数の上限。
const MAX_NAME_NODES: usize = 100_000;

/// ページを編集中の PDF。操作は何回でも重ねられ、[`PageDoc::into_bytes`] で書き直して保存する。
#[derive(Clone)]
pub struct PageDoc {
    pub(crate) doc: Document,
    root: ObjectId,
    /// いまの並び。
    pub(crate) pages: Vec<ObjectId>,
    /// 開いたときの並び（並びが変わったかの判定）。
    original: Vec<ObjectId>,
    /// 消えた（または取り込まなかった）ページ。
    dead: HashSet<ObjectId>,
    pub(crate) signed: bool,
    pub(crate) limits: Limits,
    /// 開いた PDF のバイト数（結合・分割の上限の見積もり）。
    pub(crate) input_bytes: usize,
    /// ページ番号の付け方の区切りと、各ページが入る区切り。
    label_ranges: Vec<Dictionary>,
    label_of: HashMap<ObjectId, usize>,
}

impl PageDoc {
    /// `data` を上限つきで読む。暗号化・壊れたページの木（循環・欠けた /Kids）・ページ数超過は Err。
    pub fn open(data: &[u8], limits: &Limits) -> Result<Self, PageError> {
        load::open_for_edit(data, limits)?; // 暗号化なら Password
        let doc = load::open_lopdf(data, "", limits)?;
        Self::build(data, doc, None, limits)
    }

    /// [`PageDoc::open`] の暗号化した PDF 版（[`load::open_for_save_with_password`]）。
    /// [`PageDoc::into_bytes`] は同じ鍵で暗号化して書く。結合・分割は断る。
    pub fn open_with_password(
        data: &[u8],
        password: &str,
        limits: &Limits,
    ) -> Result<Self, PageError> {
        let doc =
            load::open_for_save_with_password(data, password, limits).map_err(load::save_error)?;
        Self::build(data, doc, Some(password), limits)
    }

    fn build(
        data: &[u8],
        mut doc: Document,
        password: Option<&str>,
        limits: &Limits,
    ) -> Result<Self, PageError> {
        let signed = match password {
            None => crate::sign::verify_signatures(data, limits),
            Some(p) => crate::sign::verify_signatures_with_password(data, p, limits),
        };
        let signed = !signed.map_err(|_| OpenError::Invalid)?.is_empty();
        let (root, pages) = flatten(&mut doc, limits)?;
        let (label_ranges, label_of) = page_labels(&doc, &pages);
        Ok(Self {
            label_ranges,
            label_of,
            doc,
            root,
            original: pages.clone(),
            pages,
            dead: HashSet::new(),
            signed,
            limits: limits.clone(),
            input_bytes: data.len(),
        })
    }

    /// 開いた PDF のバイト数。
    pub fn input_bytes(&self) -> usize {
        self.input_bytes
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// 元の PDF に署名があるか。ある PDF を書き直すと署名は無効になるので、画面は保存の前に警告する。
    pub fn invalidates_signatures(&self) -> bool {
        self.signed
    }

    /// 並べ替え。`order[i]` は新しい i 番目に置く現在のページ（0 始まり）。全ページの並べ替え（順列）であること。
    pub fn reorder(&mut self, order: &[usize]) -> Result<(), PageError> {
        if order.len() != self.pages.len() {
            return Err(PageError::OutOfRange);
        }
        self.check(order)?;
        self.pages = order.iter().map(|&i| self.pages[i]).collect();
        Ok(())
    }

    /// `pages` を時計回りに `degrees`（90 の倍数。負は反時計回り）回す。/Rotate は 0..360 に直す。
    pub fn rotate(&mut self, pages: &[usize], degrees: i32) -> Result<(), PageError> {
        if degrees % 90 != 0 {
            return Err(PageError::BadArgument);
        }
        self.check(pages)?;
        for &i in pages {
            let id = self.pages[i];
            let dict = self
                .doc
                .get_dictionary_mut(id)
                .map_err(|_| OpenError::Invalid)?;
            let cur = match dict.get(b"Rotate") {
                Ok(Object::Integer(n)) => *n,
                Ok(Object::Real(r)) => *r as i64,
                _ => 0,
            };
            dict.set("Rotate", (cur + i64::from(degrees)).rem_euclid(360));
        }
        Ok(())
    }

    /// `pages` を消す。全部消すと `NoPages`。
    pub fn delete(&mut self, pages: &[usize]) -> Result<(), PageError> {
        self.check(pages)?;
        if pages.len() == self.pages.len() {
            return Err(PageError::NoPages);
        }
        let gone: HashSet<usize> = pages.iter().copied().collect();
        let mut i = 0;
        self.pages.retain(|id| {
            let drop = gone.contains(&i);
            i += 1;
            if drop {
                self.dead.insert(*id);
            }
            !drop
        });
        Ok(())
    }

    /// `at`（0 始まり。ページ数ちょうどなら末尾）に、`width`×`height`（pt）の空白ページを入れる。
    pub fn insert_blank(&mut self, at: usize, width: f32, height: f32) -> Result<(), PageError> {
        if at > self.pages.len() {
            return Err(PageError::OutOfRange);
        }
        let ok = |v: f32| v.is_finite() && v > 0.0 && v <= MAX_SIDE;
        if !ok(width) || !ok(height) {
            return Err(PageError::BadArgument);
        }
        self.room(1)?;
        let mut page = Dictionary::new();
        page.set("Type", "Page");
        page.set(
            "MediaBox",
            vec![
                0.into(),
                0.into(),
                Object::Real(width.into()),
                Object::Real(height.into()),
            ],
        );
        page.set("Resources", Dictionary::new());
        let id = self.doc.add_object(page);
        self.pages.insert(at, id);
        Ok(())
    }

    /// `other` の `pages`（その並びのまま）を `at` に入れる。`other` はこの文書とは別の、同じ上限で開いた PDF。
    pub fn insert_from(
        &mut self,
        at: usize,
        other: &PageDoc,
        pages: &[usize],
    ) -> Result<(), PageError> {
        self.insert_counting(at, other, pages).map(drop)
    }

    /// [`PageDoc::insert_from`]。名前が重なって変えた欄の数を返す。
    pub(crate) fn insert_counting(
        &mut self,
        at: usize,
        other: &PageDoc,
        pages: &[usize],
    ) -> Result<usize, PageError> {
        if at > self.pages.len() {
            return Err(PageError::OutOfRange);
        }
        other.refuse_encrypted()?; // 相手の中身が平文で出ないように
        other.check(pages)?;
        self.room(pages.len())?;
        let base = self.next_base();
        let other_max = other.next_base();
        let new_max = base.checked_add(other_max).ok_or(OpenError::Invalid)?;
        for (&(n, g), obj) in &other.doc.objects {
            let mut o = obj.clone();
            shift(&mut o, base);
            self.doc.objects.insert((n + base, g), o);
        }
        self.doc.max_id = new_max;
        let picked: HashSet<usize> = pages.iter().copied().collect();
        for (i, id) in other.pages.iter().enumerate() {
            if !picked.contains(&i) {
                self.dead.insert((id.0 + base, id.1));
            }
        }
        self.dead
            .extend(other.dead.iter().map(|id| (id.0 + base, id.1)));
        let new: Vec<ObjectId> = pages
            .iter()
            .map(|&i| (other.pages[i].0 + base, other.pages[i].1))
            .collect();
        self.pages.splice(at..at, new);
        self.signed |= other.signed;
        if pages.len() != other.pages.len() {
            return Ok(0);
        }
        crate::merge_split::carry_over(self, &other.doc, base)
    }

    /// 暗号化した PDF は結合・分割しない（D-137）。
    pub(crate) fn refuse_encrypted(&self) -> Result<(), PageError> {
        if self.doc.encryption_state.is_some() {
            return Err(OpenError::Password.into());
        }
        Ok(())
    }

    /// `pages`（その並びのまま）だけを持つ新しい文書を作る。この文書は変わらない。
    pub fn extract(&self, pages: &[usize]) -> Result<PageDoc, PageError> {
        self.check(pages)?;
        if pages.is_empty() {
            return Err(PageError::NoPages);
        }
        let mut out = self.clone();
        out.pages = pages.iter().map(|&i| self.pages[i]).collect();
        out.dead.extend(self.pages.iter().copied());
        Ok(out)
    }

    /// 組み直して PDF のバイト列にする（書き直し保存）。
    pub fn into_bytes(mut self) -> Result<Vec<u8>, PageError> {
        let kept: HashSet<ObjectId> = self.pages.iter().copied().collect();
        let dead: HashSet<ObjectId> = self.dead.difference(&kept).copied().collect();
        if !dead.is_empty() {
            self.scrub(&dead)?;
        }
        let kids: Vec<Object> = self.pages.iter().map(|&p| Object::Reference(p)).collect();
        for &p in &self.pages {
            let d = self
                .doc
                .get_dictionary_mut(p)
                .map_err(|_| OpenError::Invalid)?;
            d.set("Parent", Object::Reference(self.root));
        }
        let count = i64::try_from(kids.len()).map_err(|_| OpenError::Invalid)?;
        let root = self
            .doc
            .get_dictionary_mut(self.root)
            .map_err(|_| OpenError::Invalid)?;
        root.set("Type", "Pages");
        root.set("Kids", Object::Array(kids));
        root.set("Count", count);
        let labels = (self.pages != self.original).then(|| self.relabel());
        if let Ok(cat) = self.doc.catalog_mut() {
            match labels {
                Some(Some(tree)) => cat.set("PageLabels", tree),
                Some(None) => {
                    cat.remove(b"PageLabels");
                }
                None => {}
            }
            if !dead.is_empty() {
                cat.remove(b"StructTreeRoot");
            }
        }
        let mut trailer = Dictionary::new();
        for k in [&b"Root"[..], b"Info", b"ID"] {
            if let Ok(v) = self.doc.trailer.get(k) {
                trailer.set(k.to_vec(), v.clone());
            }
        }
        self.doc.trailer = trailer;
        self.doc.prune_objects();
        // lopdf は `/Size` を max_id から書く。消した分を引かないと、他の閲覧ソフトが「壊れている」と扱う。
        self.doc.max_id = self.doc.objects.keys().map(|k| k.0).max().unwrap_or(0);
        // 開いたときと同じ鍵で暗号化し直す（/O /U /P と /ID は変わらない）。
        if let Some(state) = self.doc.encryption_state.take() {
            self.doc.encrypt(&state).map_err(|_| OpenError::Invalid)?;
        }
        let mut out = Vec::new();
        self.doc.save_to(&mut out).map_err(|_| OpenError::Invalid)?;
        Ok(out)
    }

    /// いまの並びに合わせた /PageLabels の番号の木。付け方が無ければ None。
    fn relabel(&self) -> Option<Dictionary> {
        let first = self.pages.iter().find_map(|p| self.label_of.get(p))?;
        let mut cur = *first;
        let mut prev = None;
        let mut used = vec![0i64; self.label_ranges.len()];
        let mut nums = Vec::new();
        for (i, p) in self.pages.iter().enumerate() {
            cur = self.label_of.get(p).copied().unwrap_or(cur);
            if prev != Some(cur) {
                let mut d = self.label_ranges[cur].clone();
                let start = d.get(b"St").and_then(Object::as_i64).unwrap_or(1);
                d.set("St", start.saturating_add(used[cur]));
                nums.push(Object::Integer(i64::try_from(i).ok()?));
                nums.push(Object::Dictionary(d));
                prev = Some(cur);
            }
            used[cur] += 1;
        }
        let mut tree = Dictionary::new();
        tree.set("Nums", nums);
        Some(tree)
    }

    /// 他の PDF の物を取り込むときの、番号のずらし幅（いまの最大の番号）。
    pub(crate) fn next_base(&self) -> u32 {
        let top = self.doc.objects.keys().map(|k| k.0).max().unwrap_or(0);
        top.max(self.doc.max_id)
    }

    fn check(&self, idx: &[usize]) -> Result<(), PageError> {
        let mut seen = HashSet::new();
        for &i in idx {
            if i >= self.pages.len() {
                return Err(PageError::OutOfRange);
            }
            if !seen.insert(i) {
                return Err(PageError::Duplicate);
            }
        }
        Ok(())
    }

    /// あと `n` ページ足せるか（ページ数の上限）。
    fn room(&self, n: usize) -> Result<(), PageError> {
        if self.pages.len().saturating_add(n) > self.limits.max_pages {
            return Err(OpenError::TooLarge(Limit::Pages).into());
        }
        Ok(())
    }

    /// 消えたページを指すリンク・しおり・開く動作を落とし、残る参照は Null にする（中身が残らないように）。
    fn scrub(&mut self, dead: &HashSet<ObjectId>) -> Result<(), PageError> {
        let names = dead_names(&self.doc, dead);
        // 開くときの移動先。
        let open_dead = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"OpenAction").ok())
            .is_some_and(|v| dest_dead(&self.doc, v, dead, &names));
        if open_dead && let Ok(cat) = self.doc.catalog_mut() {
            cat.remove(b"OpenAction");
        }
        // リンク（残るページの注釈）。
        for &p in &self.pages {
            let Some(arr) = self.annots(p) else { continue };
            let keep: Vec<Object> = arr
                .iter()
                .filter(|a| {
                    self.doc
                        .dereference(a)
                        .ok()
                        .and_then(|(_, o)| o.as_dict().ok())
                        .is_none_or(|d| !item_dead(&self.doc, d, dead, &names))
                })
                .cloned()
                .collect();
            if keep.len() != arr.len()
                && let Ok(d) = self.doc.get_dictionary_mut(p)
            {
                d.set("Annots", Object::Array(keep));
            }
        }
        // しおり。
        self.scrub_outline(dead, &names)?;
        // 残りの参照（名前つき移動先・/P など）。
        for (id, obj) in self.doc.objects.iter_mut() {
            if !dead.contains(id) {
                null_refs(obj, dead);
            }
        }
        Ok(())
    }

    /// 消えたページを指すしおりの項目を外す。生きた子を持つ親は、最初の子の行き先を引き継いで残す。
    /// もともと行き先の無い項目は触らない。
    fn scrub_outline(
        &mut self,
        dead: &HashSet<ObjectId>,
        names: &HashSet<Vec<u8>>,
    ) -> Result<(), PageError> {
        let ids = self.outline_ids()?;
        let gone: HashSet<ObjectId> = ids
            .iter()
            .copied()
            .filter(|&id| {
                self.doc
                    .get_dictionary(id)
                    .is_ok_and(|d| item_dead(&self.doc, d, dead, names))
            })
            .collect();
        if gone.is_empty() {
            return Ok(());
        }
        let mut removed = HashSet::new();
        // `outline_ids` は親が子より先なので、逆順なら子が先に決まる。
        for &id in ids.iter().rev() {
            let Ok(mut item) = self.doc.get_dictionary(id).cloned() else {
                continue;
            };
            let kids = self.relink(id, &mut item, &removed);
            if gone.contains(&id) {
                item.remove(b"Dest");
                item.remove(b"A");
                if kids.is_empty() {
                    removed.insert(id);
                } else if let Some((key, v)) = kids.iter().find_map(|&k| {
                    let d = self.doc.get_dictionary(k).ok()?;
                    [&b"Dest"[..], b"A"]
                        .into_iter()
                        .find_map(|key| Some((key, d.get(key).ok()?.clone())))
                }) {
                    item.set(key.to_vec(), v);
                }
            }
            self.doc.objects.insert(id, item.into());
        }
        let Ok(root) = self.doc.catalog().and_then(|c| c.get(b"Outlines").cloned()) else {
            return Ok(());
        };
        let root_id = root.as_reference().ok();
        let Ok(mut dict) = self
            .doc
            .dereference(&root)
            .and_then(|(_, o)| o.as_dict().cloned())
        else {
            return Ok(());
        };
        let empty = self
            .relink(root_id.unwrap_or_default(), &mut dict, &removed)
            .is_empty();
        match root_id {
            Some(id) if !empty => {
                self.doc.objects.insert(id, dict.into());
            }
            _ => {
                let cat = self.doc.catalog_mut().map_err(|_| OpenError::Invalid)?;
                if empty {
                    cat.remove(b"Outlines");
                } else {
                    cat.set("Outlines", dict);
                }
            }
        }
        Ok(())
    }

    /// `parent` の子の並びから `removed` を抜き、/First /Last /Prev /Next /Count を張り直して、残る子を返す。
    fn relink(
        &mut self,
        parent_id: ObjectId,
        parent: &mut Dictionary,
        removed: &HashSet<ObjectId>,
    ) -> Vec<ObjectId> {
        let next = |d: &Dictionary, k: &[u8]| d.get(k).ok().and_then(|o| o.as_reference().ok());
        let mut kids = Vec::new();
        // 循環と数の上限は `outline_ids` が先に断っている。
        let mut cur = next(parent, b"First");
        while let Some(id) = cur {
            cur = self
                .doc
                .get_dictionary(id)
                .ok()
                .and_then(|d| next(d, b"Next"));
            if !removed.contains(&id) && id != parent_id {
                kids.push(id);
            }
        }
        let (Some(&first), Some(&last)) = (kids.first(), kids.last()) else {
            for k in [&b"First"[..], b"Last", b"Count"] {
                parent.remove(k);
            }
            return kids;
        };
        parent.set("First", first);
        parent.set("Last", last);
        let mut visible = 0i64;
        for (i, &id) in kids.iter().enumerate() {
            let Ok(d) = self.doc.get_dictionary_mut(id) else {
                continue;
            };
            d.remove(b"Prev");
            d.remove(b"Next");
            if i > 0 {
                d.set("Prev", kids[i - 1]);
            }
            if let Some(&n) = kids.get(i + 1) {
                d.set("Next", n);
            }
            let open = d.get(b"Count").and_then(Object::as_i64).unwrap_or(0).max(0);
            visible = visible.saturating_add(open).saturating_add(1);
        }
        // /Count が負の項目は閉じたまま。
        let closed = parent.get(b"Count").and_then(Object::as_i64).unwrap_or(0) < 0;
        parent.set("Count", if closed { -visible } else { visible });
        kids
    }

    pub(crate) fn annots(&self, page: ObjectId) -> Option<Vec<Object>> {
        let v = self.doc.get_dictionary(page).ok()?.get(b"Annots").ok()?;
        Some(self.doc.dereference(v).ok()?.1.as_array().ok()?.clone())
    }

    /// しおりの項目すべて。循環は Invalid、数の上限超えは TooLarge。
    pub(crate) fn outline_ids(&self) -> Result<Vec<ObjectId>, PageError> {
        let first = |d: &Dictionary, k: &[u8]| d.get(k).ok().and_then(|o| o.as_reference().ok());
        let Some(root) = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"Outlines").ok())
            .and_then(|o| self.doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
        else {
            return Ok(Vec::new());
        };
        let mut stack: Vec<ObjectId> = first(root, b"First").into_iter().collect();
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                return Err(OpenError::Invalid.into());
            }
            if ids.len() >= MAX_OUTLINE_ITEMS {
                return Err(OpenError::TooLarge(Limit::OutlineItems).into());
            }
            ids.push(id);
            if let Ok(d) = self.doc.get_dictionary(id) {
                stack.extend(first(d, b"Next"));
                stack.extend(first(d, b"First"));
            }
        }
        Ok(ids)
    }
}

/// /PageLabels（番号の木）を読み、(区切りの辞書, ページ → 区切り) を返す。読めなければ空。
fn page_labels(doc: &Document, pages: &[ObjectId]) -> (Vec<Dictionary>, HashMap<ObjectId, usize>) {
    let get = |d: &Dictionary, k: &[u8]| Some(doc.dereference(d.get(k).ok()?).ok()?.1.clone());
    let mut starts = BTreeMap::new();
    let mut stack: Vec<Object> = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"PageLabels").ok().cloned())
        .into_iter()
        .collect();
    let mut seen = HashSet::new();
    let mut nodes = 0;
    while let Some(node) = stack.pop() {
        nodes += 1;
        if node.as_reference().is_ok_and(|id| !seen.insert(id)) || nodes > MAX_NAME_NODES {
            continue;
        }
        let Some(d) = doc
            .dereference(&node)
            .ok()
            .and_then(|(_, o)| o.as_dict().ok())
        else {
            continue;
        };
        if let Some(Object::Array(nums)) = get(d, b"Nums") {
            for kv in nums.chunks(2) {
                let [at, v] = kv else { continue };
                let at = at.as_i64().ok().and_then(|n| usize::try_from(n).ok());
                let range = doc.dereference(v).ok().and_then(|(_, o)| o.as_dict().ok());
                if let (Some(at), Some(r)) = (at, range) {
                    let mut own = Dictionary::new();
                    for k in [&b"S"[..], b"P", b"St"] {
                        if let Some(v) = get(r, k) {
                            own.set(k.to_vec(), v);
                        }
                    }
                    starts.insert(at, own);
                }
            }
        }
        if let Some(Object::Array(kids)) = get(d, b"Kids") {
            stack.extend(kids);
        }
    }
    let mut of = HashMap::new();
    let mut ranges = Vec::new();
    for (i, p) in pages.iter().enumerate() {
        if let Some(r) = starts.remove(&i) {
            ranges.push(r);
        }
        if let Some(last) = ranges.len().checked_sub(1) {
            of.insert(*p, last);
        }
    }
    (ranges, of)
}

/// ページの木を平らにし、継承属性を各ページへ展開して (木の根, ページの並び) を返す。
fn flatten(doc: &mut Document, limits: &Limits) -> Result<(ObjectId, Vec<ObjectId>), OpenError> {
    let root = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Pages").ok())
        .and_then(|o| o.as_reference().ok())
        .ok_or(OpenError::Invalid)?;
    let mut pages = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![(root, Dictionary::new(), 0usize)];
    while let Some((id, mut inherited, depth)) = stack.pop() {
        if depth > limits.max_nesting_depth {
            return Err(OpenError::TooLarge(Limit::Nesting));
        }
        let mut id = id;
        if !seen.insert(id) {
            // 同じページを2回指す木は写しを分ける（表示の D-188 と同じ）。節の繰り返しは断る。
            let d = doc.get_dictionary(id).map_err(|_| OpenError::Invalid)?;
            if d.has(b"Kids") || pages.len() >= limits.max_pages {
                return Err(OpenError::Invalid);
            }
            id = doc.add_object(d.clone());
        }
        let dict = doc.get_dictionary(id).map_err(|_| OpenError::Invalid)?;
        for k in INHERIT {
            if let Ok(v) = dict.get(k) {
                inherited.set(k.to_vec(), v.clone());
            }
        }
        let is_pages = matches!(dict.get(b"Type").and_then(Object::as_name), Ok(b"Pages"));
        match dict.get(b"Kids") {
            Ok(kids) => {
                let kids = doc
                    .dereference(kids)
                    .ok()
                    .and_then(|(_, o)| o.as_array().ok())
                    .ok_or(OpenError::Invalid)?;
                for k in kids.iter().rev() {
                    let kid = k.as_reference().map_err(|_| OpenError::Invalid)?;
                    // mutants: equivalent — 同じ深さの上限を手前の `open_lopdf` の下見が先に断る
                    stack.push((kid, inherited.clone(), depth + 1));
                }
            }
            Err(_) if is_pages => return Err(OpenError::Invalid),
            Err(_) => {
                if pages.len() >= limits.max_pages {
                    return Err(OpenError::TooLarge(Limit::Pages));
                }
                let d = doc.get_dictionary_mut(id).map_err(|_| OpenError::Invalid)?;
                for k in INHERIT {
                    if !d.has(k)
                        && let Ok(v) = inherited.get(k)
                    {
                        d.set(k.to_vec(), v.clone());
                    }
                }
                pages.push(id);
            }
        }
    }
    if pages.is_empty() {
        return Err(OpenError::Invalid);
    }
    // 展開したので、根の継承属性は外す（別の文書のページが入ったときに混ざらないように）。
    let r = doc
        .get_dictionary_mut(root)
        .map_err(|_| OpenError::Invalid)?;
    for k in INHERIT {
        r.remove(k);
    }
    Ok((root, pages))
}

/// 参照の番号を `base` だけずらす（他の PDF の物を取り込むとき）。
pub(crate) fn shift(o: &mut Object, base: u32) {
    match o {
        Object::Reference(id) => id.0 += base,
        Object::Array(a) => a.iter_mut().for_each(|x| shift(x, base)),
        Object::Dictionary(d) => d.iter_mut().for_each(|(_, x)| shift(x, base)),
        Object::Stream(s) => s.dict.iter_mut().for_each(|(_, x)| shift(x, base)),
        _ => {}
    }
}

/// `dead` を指す参照を Null にする。
fn null_refs(o: &mut Object, dead: &HashSet<ObjectId>) {
    match o {
        Object::Reference(id) if dead.contains(id) => *o = Object::Null,
        Object::Array(a) => a.iter_mut().for_each(|x| null_refs(x, dead)),
        Object::Dictionary(d) => d.iter_mut().for_each(|(_, x)| null_refs(x, dead)),
        Object::Stream(s) => s.dict.iter_mut().for_each(|(_, x)| null_refs(x, dead)),
        _ => {}
    }
}

/// 移動先の配列（または /D に配列を持つ辞書）の先頭が、消えたページか。
fn array_dead(doc: &Document, v: &Object, dead: &HashSet<ObjectId>) -> bool {
    let Ok((_, v)) = doc.dereference(v) else {
        return false;
    };
    let arr = match v {
        Object::Dictionary(d) => d
            .get(b"D")
            .ok()
            .and_then(|d| doc.dereference(d).ok())
            .and_then(|(_, o)| o.as_array().ok()),
        o => o.as_array().ok(),
    };
    arr.and_then(|a| a.first())
        .and_then(|p| p.as_reference().ok())
        .is_some_and(|p| dead.contains(&p))
}

/// 名前（バイト列）のうち、消えたページを指すもの。
fn dead_names(doc: &Document, dead: &HashSet<ObjectId>) -> HashSet<Vec<u8>> {
    named_dests(doc)
        .into_iter()
        .filter(|(_, v)| array_dead(doc, v, dead))
        .map(|(k, _)| k)
        .collect()
}

/// 名前つき移動先の (名前, 値)。/Dests の辞書と /Names の /Dests の木を調べる（値は配列か /D を持つ辞書）。
pub(crate) fn named_dests(doc: &Document) -> Vec<(Vec<u8>, Object)> {
    let mut out = Vec::new();
    let Ok(cat) = doc.catalog() else { return out };
    fn dict_of<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
        doc.dereference(o).ok()?.1.as_dict().ok()
    }
    if let Some(d) = cat.get(b"Dests").ok().and_then(|o| dict_of(doc, o)) {
        for (k, v) in d.iter() {
            out.push((k.clone(), v.clone()));
        }
    }
    if let Some(tree) = cat
        .get(b"Names")
        .ok()
        .and_then(|o| dict_of(doc, o))
        .and_then(|n| n.get(b"Dests").ok())
    {
        out.extend(name_tree(doc, tree));
    }
    out
}

/// 名前の木の (名前, 値)。
pub(crate) fn name_tree(doc: &Document, tree: &Object) -> Vec<(Vec<u8>, Object)> {
    let mut out = Vec::new();
    let mut stack = vec![tree.clone()];
    let mut seen = HashSet::new();
    while let Some(node) = stack.pop() {
        if let Ok(id) = node.as_reference()
            && !seen.insert(id)
        {
            continue;
        }
        if seen.len() >= MAX_NAME_NODES {
            break;
        }
        let Some(d) = doc
            .dereference(&node)
            .ok()
            .and_then(|(_, o)| o.as_dict().ok())
        else {
            continue;
        };
        if let Some(Ok((_, o))) = d.get(b"Names").ok().map(|n| doc.dereference(n))
            && let Ok(pairs) = o.as_array()
        {
            for kv in pairs.chunks(2) {
                if let [Object::String(k, _), v] = kv {
                    out.push((k.clone(), v.clone()));
                }
            }
        }
        if let Some(Ok((_, o))) = d.get(b"Kids").ok().map(|n| doc.dereference(n))
            && let Ok(kids) = o.as_array()
        {
            stack.extend(kids.iter().cloned());
        }
    }
    out
}

/// 移動先の指定（配列・名前・文字列・辞書）が、消えたページを指すか。
fn dest_dead(
    doc: &Document,
    v: &Object,
    dead: &HashSet<ObjectId>,
    names: &HashSet<Vec<u8>>,
) -> bool {
    match doc.dereference(v) {
        Ok((_, Object::Name(n) | Object::String(n, _))) => names.contains(n),
        Ok(_) => array_dead(doc, v, dead),
        Err(_) => false,
    }
}

/// 注釈・しおりの項目の /Dest、または /A（GoTo）の /D が、消えたページを指すか。
fn item_dead(
    doc: &Document,
    d: &Dictionary,
    dead: &HashSet<ObjectId>,
    names: &HashSet<Vec<u8>>,
) -> bool {
    if let Ok(v) = d.get(b"Dest") {
        return dest_dead(doc, v, dead, names);
    }
    let Some(a) = d
        .get(b"A")
        .ok()
        .and_then(|a| doc.dereference(a).ok())
        .and_then(|(_, a)| a.as_dict().ok())
    else {
        return false;
    };
    matches!(a.get(b"S").and_then(Object::as_name), Ok(b"GoTo"))
        && a.get(b"D").is_ok_and(|v| dest_dead(doc, v, dead, names))
}
