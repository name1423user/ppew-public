//! lopdf の読み込み中の、オブジェクトストリームの展開の累計・オブジェクト数・値の数の上限（D-114・D-119）。
//!
//! lopdf の口は `filter`（関数ポインタ）だけなので、数はスレッドごとの置き場に持つ（lopdf の rayon の
//! feature は切ってあり、呼んだスレッドで動く）。超えた後は何も受け取らず、残りを展開させない。

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

use lopdf::xref::XrefRecovery;
use lopdf::{
    DecompressError, Document, LoadOptions, Object, ObjectId, ObjectStream, Stream, dictionary,
};

use super::scan::tokens;
use super::{Limit, Limits, OpenError};

#[derive(Default)]
struct Count {
    limits: Limits,
    total: usize,
    values: usize,
    ids: HashSet<ObjectId>,
    /// オブジェクトストリームの目次にあった番号。
    members: HashSet<u32>,
    over: Option<OpenError>,
    keep: Keep,
}

/// 読んだ物のどれを持ち続けるか。値の数の上限は、持ち続ける量にかける。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Keep {
    #[default]
    All,
    /// 編集用の読み込み: 値の数は1つの物ごとに数え、ページの木と目次の中身の他は読んだ端から捨てる。
    Tree,
    /// 欄と注釈の読み込み: タグ（構造の木）とストリームの中身を読んだ端から捨て、残る物の値の合計を数える。
    Fields,
}

thread_local!(static COUNT: RefCell<Count> = RefCell::default());

/// `object` の中の値の数（自分を含む。辞書の鍵は数えない）。深さは lopdf の解析の上限（100）まで。
fn values(object: &Object) -> usize {
    let dict = |d: &lopdf::Dictionary| d.iter().map(|(_, v)| values(v)).sum::<usize>();
    1 + match object {
        Object::Array(a) => a.iter().map(values).sum(),
        Object::Dictionary(d) => dict(d),
        Object::Stream(s) => dict(&s.dict),
        _ => 0,
    }
}

/// 空白とコメントだけか。
fn blank(data: &[u8]) -> bool {
    let mut comment = false;
    data.iter().all(|&b| {
        comment = (comment || b == b'%') && !matches!(b, b'\r' | b'\n');
        comment || matches!(b, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ')
    })
}

/// lopdf がこの中身のオブジェクトストリームから作る値の数と、その番号。`max` を超えたら断る。
///
/// 目次は同じ位置を何度でも指せて、lopdf はそのたびに写しを作る。目次の読み方は lopdf の
/// `ObjectStream::new_with_limit` と同じ。値が次の位置をまたぐ物は数えられないので開かない。
pub(super) fn members(
    plain: &[u8],
    first: i64,
    max: usize,
) -> Result<(usize, Vec<u32>), OpenError> {
    let over = Err(OpenError::TooLarge(Limit::Values));
    let first = usize::try_from(first).unwrap_or(usize::MAX);
    let index = plain.get(..first).and_then(|i| std::str::from_utf8(i).ok());
    let Some(index) = index else {
        return Ok((0, Vec::new()));
    };
    // 下で1つずつ解析する前に、その量を抑える。目次はどこでも指せるので、本体に見える所も飛ばさない
    if tokens(plain, false) > max {
        return over;
    }
    let numbers: Vec<Option<u32>> = index
        .split(['\r', '\n'])
        .flat_map(|line| {
            line.split('%')
                .next()
                .unwrap_or_default()
                .split_whitespace()
        })
        .map(|n| n.parse().ok())
        .collect();
    let mut ids = Vec::new();
    let mut offsets = BTreeMap::new();
    for pair in numbers.as_chunks::<2>().0 {
        if let [Some(id), Some(offset)] = *pair {
            let at = first.saturating_add(offset as usize);
            if at < plain.len() {
                ids.push(id);
                *offsets.entry(at).or_insert(0usize) += 1;
            }
        }
    }
    let (mut count, mut carried) = (0usize, 0usize);
    let mut offsets = offsets.into_iter().peekable();
    while let Some((at, times)) = offsets.next() {
        let end = offsets.peek().map_or(plain.len(), |&(next, _)| next);
        let slice = plain.get(at..end).unwrap_or_default();
        let times = times.saturating_add(carried);
        let one = Stream::new(
            dictionary! { "N" => 1, "First" => 4 },
            [b"1 0 ", slice].concat(),
        );
        let parsed = ObjectStream::new(&one).ok();
        match parsed.as_ref().and_then(|s| s.objects.values().next()) {
            Some(object) => {
                count = count.saturating_add(values(object).saturating_mul(times));
                carried = 0;
            }
            // 空白だけなら、lopdf は次の値を読む
            None if blank(slice) => carried = times,
            None => return Err(OpenError::Invalid),
        }
        if count > max {
            return over;
        }
    }
    Ok((count, ids))
}

/// 戻り値が使われるのはオブジェクトストリームの中身だけで、一番上の物は `None` かどうかしか見ない。
/// 中身の番号でなければ写しを返さない（大きな配列の写しでメモリが倍になる）。`object` は変えない。
fn count(id: ObjectId, object: &mut Object) -> Option<(ObjectId, Object)> {
    COUNT.with_borrow_mut(|c| {
        if c.over.is_some() {
            return None;
        }
        if c.keep == Keep::Fields {
            drop_unused(object);
        }
        if let Err(e) = c.add(id, object) {
            c.over = Some(e);
            return None;
        }
        if c.keep == Keep::Tree {
            keep_structure(object);
        }
        let copy = match object {
            Object::Stream(_) => Object::Null,
            other if c.members.contains(&id.0) => other.clone(),
            _ => Object::Null,
        };
        Some((id, copy))
    })
}

impl Count {
    fn add(&mut self, id: ObjectId, object: &Object) -> Result<(), OpenError> {
        self.ids.insert(id);
        if self.ids.len() > self.limits.max_objects {
            return Err(OpenError::TooLarge(Limit::Objects));
        }
        // xref は同じ物の少し手前を何度でも指せるので、読めた値の数も足す。
        // 編集用は、残さない物の累計で大きな文書を断らないよう1つずつ数える（残る量は `keep_structure`）。
        if self.keep == Keep::Tree {
            self.values = 0;
        }
        // 捨てた物（`Null`）は、欄と注釈の読み込みでは数えない（件数は `max_objects` が抑える）。
        if !(self.keep == Keep::Fields && matches!(object, Object::Null)) {
            self.values = self.values.saturating_add(values(object));
        }
        if self.values > self.limits.max_values {
            return Err(OpenError::TooLarge(Limit::Values));
        }
        // lopdf がこの後で展開して解析する物。同じ量をここで先に数える。暗号化した文書の経路は
        // /Type を見ないので、/First で見分ける。
        // 展開の失敗（1本の上限を含む）は lopdf の側でも起きるので、そちらに任せる。
        if let Object::Stream(stream) = object
            && let Ok(first) = stream.dict.get(b"First").and_then(Object::as_i64)
            && let Ok(plain) = stream.get_plain_content_with_limit(self.limits.max_stream_bytes)
        {
            self.total = self.total.saturating_add(plain.len());
            if self.total > self.limits.max_objstm_bytes {
                return Err(OpenError::TooLarge(Limit::Total));
            }
            let left = self.limits.max_values.saturating_sub(self.values);
            self.members.extend(members(&plain, first, left)?.1);
        }
        Ok(())
    }
}

/// 編集用の読み込みで残す物（目録・ページの木・ページ・目次・参照だけの配列）以外を、読んだ端から空にする。
/// 目次（`/Type /ObjStm`）は lopdf がこの後で開くので、そのまま残す。
fn keep_structure(object: &mut Object) {
    let keep = match object {
        // 間接参照の `/Annots`。数の配列（文字幅など）は大きいので残さない
        Object::Array(a) => a.iter().all(|o| matches!(o, Object::Reference(_))),
        // /Encrypt の辞書（権限を読む `permissions` が使う。編集用の読み込みは暗号化を断るので害はない）
        Object::Dictionary(d) => structural(d) || (d.has(b"Filter") && d.has(b"O") && d.has(b"U")),
        Object::Stream(s) => s.dict.has_type(b"ObjStm"),
        _ => false,
    };
    if !keep {
        *object = Object::Null;
    }
}

/// 欄と注釈を読み書きするのに要らない物を捨てる: 構造の木（タグ付き PDF の値の大半）と、ストリームの中身。
/// フォーム XObject は、注釈の透明度を重ねるとき（`save::existing`）に読む鍵だけを残す。
fn drop_unused(object: &mut Object) {
    let unused = match object {
        Object::Stream(s) if s.dict.has_type(b"ObjStm") => false,
        Object::Stream(s) if s.dict.has(b"BBox") => {
            let mut dict = lopdf::Dictionary::new();
            for key in [&b"BBox"[..], b"Matrix", crate::save::FADE_INNER.as_bytes()] {
                if let Ok(v) = s.dict.get(key) {
                    dict.set(key, v.clone());
                }
            }
            s.dict = dict;
            s.content = Vec::new();
            false
        }
        Object::Stream(_) => true,
        Object::Dictionary(d) => tagging(d),
        _ => false,
    };
    if unused {
        *object = Object::Null;
    }
}

/// 構造の木の節・属性と、番号の木の節。
fn tagging(d: &lopdf::Dictionary) -> bool {
    [&b"StructElem"[..], b"StructTreeRoot", b"MCR", b"OBJR"]
        .iter()
        .any(|t| d.has_type(t))
        || d.has(b"Nums")
        // 属性の持ち主は名前（暗号の辞書の /O は文字列）。
        || matches!(d.get(b"O"), Ok(Object::Name(_)))
        // /Type を省いた節。
        || (d.has(b"S")
            && d.has(b"P")
            && ![&b"Type"[..], b"Rect", b"FT", b"T"]
                .iter()
                .any(|k| d.has(k)))
}

fn structural(d: &lopdf::Dictionary) -> bool {
    [&b"Catalog"[..], b"Pages", b"Page"]
        .iter()
        .any(|t| d.has_type(t))
        || d.has(b"Kids")
        || d.has(b"MediaBox")
        || d.has(b"Contents")
}

fn attempt(
    data: &[u8],
    password: &str,
    limits: &Limits,
    force_reconstruct: bool,
    keep: Keep,
) -> Result<Document, OpenError> {
    COUNT.set(Count {
        limits: limits.clone(),
        keep,
        ..Count::default()
    });
    let options = LoadOptions {
        // shortcut: lopdf が写しを持ち消せない（SPEC:173）。口ができたら借用にする
        password: (!password.is_empty()).then(|| password.to_owned()),
        filter: Some(count),
        max_decompressed_size: Some(limits.max_stream_bytes),
        force_reconstruct,
        ..Default::default()
    };
    let loaded = Document::load_mem_with_options(data, options);
    if let Some(error) = COUNT.take().over {
        return Err(error);
    }
    loaded.map_err(|e| match e {
        lopdf::Error::InvalidPassword => OpenError::Password,
        lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. }) => {
            OpenError::TooLarge(Limit::Stream)
        }
        _ => OpenError::Invalid,
    })
}

fn has_page_tree(doc: &Document) -> bool {
    doc.catalog()
        .and_then(|c| c.get(b"Pages"))
        .and_then(Object::as_reference)
        .and_then(|root| doc.get_dictionary(root))
        .and_then(|root| root.get_deref(b"Kids", doc))
        .and_then(Object::as_array)
        .is_ok()
}

/// 編集用: ページの木と目次の中身だけを持つ文書（他は `Null`）。暗号化した物は `Encrypt` が残る。
pub(super) fn load_for_edit(data: &[u8], limits: &Limits) -> Result<Document, OpenError> {
    attempt(data, "", limits, false, Keep::Tree)
}

/// 欄と注釈を読むための文書（[`drop_unused`]）。壊れた索引の作り直しはしない。
pub(super) fn load_fields(
    data: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<Document, OpenError> {
    attempt(data, password, limits, false, Keep::Fields)
}

pub(super) fn load(data: &[u8], password: &str, limits: &Limits) -> Result<Document, OpenError> {
    let doc = attempt(data, password, limits, false, Keep::All)?;
    // lopdf は filter があると、ページの木が読めないときの作り直しをしない（reader.rs の `read`）。
    // 同じ条件でここで作り直す。`/Encrypt` が残るのはパスワード待ちで、壊れではない。
    if doc.xref_recovery == Some(XrefRecovery::Reconstructed)
        // mutants: equivalent — 元と変異で結果が同じ。`Reconstructed` だけが真なら、強制の作り直しは lopdf の自動の作り直しと同じ関数なので同じ文書になる。`Encrypt` だけが真（パスワード待ち）なら、lopdf は復号できない物を読み飛ばすので（reader.rs の `should_rebuild`「has no objects to load yet」）作り直しても木は得られず、作り直しの失敗は `_` で捨てて最後に同じ読み直しを返す。数えた値もエラーも持ち越さない（`attempt` ごとに `COUNT` を作り直す）。前提は `a_locked_file_has_nothing_to_rebuild` で固定
        || doc.trailer.has(b"Encrypt")
        || has_page_tree(&doc)
    {
        return Ok(doc);
    }
    // 2つの文書を同時に持たない（作り直せないときは読み直す）。
    drop(doc);
    match attempt(data, password, limits, true, Keep::All) {
        Ok(rebuilt)
            if rebuilt.xref_recovery == Some(XrefRecovery::Reconstructed)
                && has_page_tree(&rebuilt) =>
        {
            Ok(rebuilt)
        }
        _ => attempt(data, password, limits, false, Keep::All),
    }
}

/// 下見（`scan::document`）を通さず、読み込み中の数え方だけを確かめる。
#[cfg(test)]
mod load_security {
    use super::*;
    use lopdf::dictionary;

    /// 目録・ページの木・ページ・内容を、オブジェクトストリームに詰めた文書。
    fn packed() -> Vec<u8> {
        let mut doc = Document::with_version("1.7");
        let pages = doc.new_object_id();
        let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages });
        doc.objects.insert(
            pages,
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        for _ in 0..200 {
            doc.add_object(Object::string_literal("x".repeat(100)));
        }
        let mut data = Vec::new();
        doc.save_modern(&mut data).unwrap();
        data
    }

    /// 目次は見出しなしで本体に見える所を指せる。解析する前の数え方は何も飛ばさない。
    #[test]
    fn object_stream_gate_skips_nothing() {
        let plain = format!(
            "10 18 1 0 obj<<>>stream\n[{}]endstream",
            "0 ".repeat(10_000)
        );
        assert!(tokens(plain.as_bytes(), false) >= 10_000);
        assert!(
            tokens(plain.as_bytes(), true) < 100,
            "本体の形になっていない"
        );
        assert_eq!(
            members(plain.as_bytes(), 6, 5000),
            Err(OpenError::TooLarge(Limit::Values))
        );
        assert!(members(plain.as_bytes(), 6, 20_000).is_ok_and(|(n, _)| n > 10_000));
    }

    #[test]
    fn object_stream_total_has_its_own_limit() {
        let data = packed();
        let loaded = load(&data, "", &Limits::default()).unwrap();
        let total: usize = loaded
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok())
            .filter(|s| s.dict.has_type(b"ObjStm"))
            .map(|s| s.get_plain_content().unwrap().len())
            .sum();
        assert!(total > 20_000, "詰められていない");

        let mut limits = Limits {
            max_objstm_bytes: total,
            max_objects: loaded.objects.len(),
            ..Limits::default()
        };
        assert!(load(&data, "", &limits).is_ok(), "ちょうど");
        limits.max_objstm_bytes -= 1;
        assert_eq!(
            load(&data, "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Total))
        );
        limits.max_objstm_bytes += 1;
        limits.max_objects -= 1;
        assert_eq!(
            load(&data, "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Objects))
        );
    }

    #[test]
    fn value_counts() {
        let dict = dictionary! { "A" => 1, "B" => vec![Object::Integer(1), Object::Integer(2)] };
        assert_eq!(values(&Object::Integer(1)), 1);
        assert_eq!(values(&Object::Array(vec![1.into(), 2.into()])), 3);
        assert_eq!(values(&Object::Dictionary(dict.clone())), 5);
        // Stream::new は /Length を足す
        assert_eq!(values(&Object::Stream(Stream::new(dict, Vec::new()))), 6);
    }

    #[test]
    fn blank_means_whitespace_and_comments() {
        for yes in [&b""[..], b" \t\r\n\x0c\0", b"%c", b"% c\n ", b"%c\r\n%d"] {
            assert!(blank(yes), "{yes:?}");
        }
        for no in [&b"x"[..], b"% c\nx", b" 1", b"%c\rx"] {
            assert!(!blank(no), "{no:?}");
        }
    }

    #[test]
    fn members_gate_is_exact() {
        // 目次だけで、どこも指さない。数えるのは目次の6語
        let plain = b"1 99 2 99 3 99 ";
        let over = Err(OpenError::TooLarge(Limit::Values));
        assert_eq!(tokens(plain, false), 6);
        assert_eq!(members(plain, 15, 6), Ok((0, Vec::new())));
        assert_eq!(members(plain, 15, 5), over);
    }

    #[test]
    fn members_only_list_offsets_inside_the_data() {
        assert_eq!(members(b"1 0 ", 4, 100), Ok((0, Vec::new())));
        assert_eq!(members(b"1 0 [1 2]", 4, 100), Ok((3, vec![1])));
    }

    #[test]
    fn members_carry_a_blank_slice_to_the_next_value() {
        // 1番は空白だけ、2番は 42。1番は2番と同じ値になる
        let plain = b"1 0 2 2   42";
        assert_eq!(members(plain, 8, 100), Ok((2, vec![1, 2])));
        // 値でも空白でもなければ開かない
        assert_eq!(members(b"1 0 2 2 ]x42", 8, 100), Err(OpenError::Invalid));
    }

    /// 同じ位置を10回指すと、値の数は語の数を超える（先の関門では止まらない）。
    #[test]
    fn members_repeat_count_is_exact() {
        let index: String = (1..=10).map(|i| format!("{i} 0 ")).collect();
        let plain = format!("{index}[1 2 3]");
        assert_eq!(tokens(plain.as_bytes(), false), 24);
        let ids: Vec<u32> = (1..=10).collect();
        assert_eq!(
            members(plain.as_bytes(), index.len() as i64, 40),
            Ok((40, ids))
        );
        assert_eq!(
            members(plain.as_bytes(), index.len() as i64, 39),
            Err(OpenError::TooLarge(Limit::Values))
        );
    }

    #[test]
    fn count_copies_only_object_stream_members() {
        COUNT.set(Count {
            members: [5].into(),
            ..Count::default()
        });
        let mut one = Object::Integer(7);
        assert_eq!(count((5, 0), &mut one), Some(((5, 0), Object::Integer(7))));
        assert_eq!(count((6, 0), &mut one), Some(((6, 0), Object::Null)));
        let mut stream = Object::Stream(Stream::new(dictionary! {}, Vec::new()));
        assert_eq!(count((5, 0), &mut stream), Some(((5, 0), Object::Null)));
        assert!(matches!(stream, Object::Stream(_)), "元の物は変えない");
    }

    #[test]
    fn value_limit_is_exact() {
        let array = Object::Array(vec![1.into(), 2.into()]);
        let add = |max_values| {
            let limits = Limits {
                max_values,
                ..Limits::default()
            };
            Count {
                limits,
                ..Count::default()
            }
            .add((1, 0), &array)
        };
        assert_eq!(add(3), Ok(()));
        assert_eq!(add(2), Err(OpenError::TooLarge(Limit::Values)));
    }

    #[test]
    fn object_stream_over_the_stream_limit_is_refused() {
        let limits = Limits {
            max_stream_bytes: 1000,
            ..Limits::default()
        };
        assert_eq!(
            load(&packed(), "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Stream))
        );
    }

    #[test]
    fn a_readable_file_is_not_rebuilt() {
        let doc = load(&packed(), "", &Limits::default()).unwrap();
        assert_ne!(doc.xref_recovery, Some(XrefRecovery::Reconstructed));
        assert!(has_page_tree(&doc));
    }

    /// 相互参照表は読めるが、/Pages の先に /Kids が無い。作り直しても木は得られないので、読み直す。
    #[test]
    fn a_rebuild_without_a_page_tree_is_not_used() {
        let mut doc = Document::with_version("1.5");
        let page = doc.add_object(dictionary! { "Type" => "Page" });
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => page });
        doc.trailer.set("Root", catalog);
        let mut data = Vec::new();
        doc.save_to(&mut data).unwrap();
        let loaded = load(&data, "", &Limits::default()).unwrap();
        assert!(!has_page_tree(&loaded));
        assert_ne!(loaded.xref_recovery, Some(XrefRecovery::Reconstructed));
    }

    /// パスワード待ち（`/Encrypt` が残る）の文書は、作り直しても読めない物のまま。
    #[test]
    fn a_locked_file_has_nothing_to_rebuild() {
        let mut data = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for body in [
            "<< /Type /Catalog /Pages 99 0 R >>",
            "<< /Filter /Unknown >>",
        ] {
            offsets.push(data.len());
            data.extend(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).bytes());
        }
        // 相互参照表に載せない（作り直せば見つかる）
        data.extend(b"99 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
        let xref = data.len();
        data.extend(b"xref\n0 3\n0000000000 65535 f \n");
        for o in offsets {
            data.extend(format!("{o:010} 00000 n \n").bytes());
        }
        data.extend(
            format!(
                "trailer\n<< /Size 3 /Root 1 0 R /Encrypt 2 0 R >>\nstartxref\n{xref}\n%%EOF\n"
            )
            .bytes(),
        );
        let limits = Limits::default();
        let rebuilt = attempt(&data, "", &limits, true, Keep::All).unwrap();
        assert_eq!(rebuilt.xref_recovery, Some(XrefRecovery::Reconstructed));
        assert!(rebuilt.trailer.has(b"Encrypt"));
        assert!(!has_page_tree(&rebuilt));
        assert_eq!(rebuilt.objects.len(), 1, "Encrypt の辞書だけ");
        let loaded = load(&data, "", &limits).unwrap();
        assert!(loaded.trailer.has(b"Encrypt") && !has_page_tree(&loaded));
        assert_ne!(loaded.xref_recovery, Some(XrefRecovery::Reconstructed));
    }

    /// 編集用の読み込みで残る物と空になる物を、1つずつ確かめる。
    #[test]
    fn edit_load_keeps_only_the_structure() {
        let mut doc = Document::with_version("1.7");
        let mut add = |o: Object| doc.add_object(o);
        let kept = [
            add(dictionary! { "Type" => "Catalog" }.into()),
            add(dictionary! { "Type" => "Pages" }.into()),
            add(dictionary! { "Type" => "Page" }.into()),
            add(dictionary! { "Kids" => Vec::<Object>::new() }.into()),
            add(dictionary! { "MediaBox" => vec![0.into(), 0.into(), 9.into(), 9.into()] }.into()),
            add(dictionary! { "Contents" => (1, 0) }.into()),
            add(Object::Array(vec![Object::Reference((1, 0))])),
            add(Object::Array(Vec::new())),
        ];
        let dropped = [
            add(dictionary! { "Type" => "Font", "BaseFont" => "Helvetica" }.into()),
            add(dictionary! { "Subtype" => "Link" }.into()),
            add(Object::Array(vec![1.into(), 2.into()])),
            add(Object::Array(vec![Object::Reference((1, 0)), 2.into()])),
            add(Object::string_literal("text")),
            add(Object::Integer(7)),
            add(Stream::new(dictionary! { "Type" => "XObject" }, b"abc".to_vec()).into()),
        ];
        let mut data = Vec::new();
        doc.save_to(&mut data).unwrap();
        let loaded = load_for_edit(&data, &Limits::default()).unwrap();
        for id in kept {
            assert!(
                loaded.objects.get(&id).is_some_and(|o| !o.is_null()),
                "残る: {id:?}"
            );
        }
        for id in dropped {
            assert!(
                loaded.objects.get(&id).is_none_or(Object::is_null),
                "空になる: {id:?}"
            );
        }
    }
}
