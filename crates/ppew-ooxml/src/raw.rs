//! 書き直す部品のための、元の書き方を保つ XML の木（M4-T01・D-008）。
//!
//! `xml.rs` の木は読み取り用（名前空間をそろえ、文字だけを持つ）。こちらは要素名・属性名を
//! ファイルに書かれたまま（接頭辞つき）、属性値をエスケープされたまま、子要素の間の文字・コメントも
//! 生のバイト列で持つ。読んで書くと、XML として同じもの（属性の引用符と `<a></a>`/`<a/>` の違いだけ）に戻る。
//! 子要素の番号は `xml.rs` の `children` と同じ数え方（要素だけ）なので、`SourceRef::path` で引ける。

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::SaveError;
use crate::xml::Budget;

/// 入れ子の深さの上限（読み込みと同じ）。
const MAX_DEPTH: usize = 256;
/// 見積もりの1要素・1つの生の文字の固定分（`kids` の1枠）と1属性の固定分。
/// 確保1つにつき16B の切り上げを足して数える（xml.rs の `ELEMENT_COST` と同じ考え）。
const KID_COST: usize = std::mem::size_of::<Kid>() + 32;
const ATTR_COST: usize = std::mem::size_of::<(String, String)>() + 32;
pub(crate) const TOO_LARGE: &str = "XML の部品が大きすぎます";

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct El {
    /// ファイルに書かれた名前（`p:sp` など）。
    pub name: String,
    /// （名前, エスケープされたままの値）。名前空間宣言も含む。
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Kid>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kid {
    El(El),
    /// 文字・コメント・CDATA・処理命令（書かれたままのバイト列）。
    Raw(Vec<u8>),
}

/// 1つの部品。`prolog` はルート要素より前（XML 宣言など）。
#[derive(Clone, Debug, Default)]
pub(crate) struct Doc {
    pub prolog: Vec<u8>,
    pub root: El,
}

fn broken<E>(_: E) -> SaveError {
    SaveError::Broken
}

impl Doc {
    /// 部品のバイト列を木にする（その木だけの予算）。DTD は拒否する（読み込み時に `check_xml` 済みのはず）。
    pub fn parse(bytes: &[u8]) -> Result<Doc, SaveError> {
        Doc::parse_in(bytes, &Budget::default())
    }

    /// [`Doc::parse`] と同じだが、木の見積もり（要素・属性・生の文字）を `budget` から引く（戻さない。
    /// 保存の間ずっと持つ木のため）。足りなければ `SaveError::Unsupported`。続く生の文字は1つにまとめる。
    pub fn parse_in(bytes: &[u8], budget: &Budget) -> Result<Doc, SaveError> {
        let take = |n: usize| {
            budget
                .take(n)
                .map_err(|_| SaveError::Unsupported(TOO_LARGE))
        };
        let mut reader = Reader::from_reader(bytes);
        let mut prolog = Vec::new();
        let mut stack: Vec<El> = Vec::new();
        loop {
            let before = usize::try_from(reader.buffer_position()).map_err(broken)?;
            let ev = reader.read_event().map_err(broken)?;
            let after = usize::try_from(reader.buffer_position()).map_err(broken)?;
            let raw = bytes.get(before..after).ok_or(SaveError::Broken)?;
            match ev {
                Event::Start(e) => {
                    if stack.len() >= MAX_DEPTH {
                        return Err(SaveError::Broken);
                    }
                    stack.push(start(&e, &take)?);
                }
                Event::Empty(e) => {
                    let el = start(&e, &take)?;
                    match stack.last_mut() {
                        Some(p) => p.kids.push(Kid::El(el)),
                        None => return Ok(Doc { prolog, root: el }),
                    }
                }
                Event::End(_) => {
                    let mut el = stack.pop().ok_or(SaveError::Broken)?;
                    // Vec の伸びしろを返す（結果は同じでメモリだけ）
                    el.kids.shrink_to_fit(); // mutants: equivalent — メモリだけ
                    for k in &mut el.kids {
                        if let Kid::Raw(r) = k {
                            r.shrink_to_fit(); // mutants: equivalent — メモリだけ
                        }
                    }
                    match stack.last_mut() {
                        Some(p) => p.kids.push(Kid::El(el)),
                        None => return Ok(Doc { prolog, root: el }),
                    }
                }
                Event::DocType(_) => return Err(SaveError::Broken),
                Event::Eof => return Err(SaveError::Broken),
                _ => match stack.last_mut() {
                    Some(p) => match p.kids.last_mut() {
                        Some(Kid::Raw(prev)) => {
                            take(raw.len())?;
                            prev.extend_from_slice(raw);
                        }
                        _ => {
                            take(KID_COST + raw.len())?;
                            p.kids.push(Kid::Raw(raw.to_vec()));
                        }
                    },
                    None => {
                        take(raw.len())?;
                        prolog.extend_from_slice(raw);
                    }
                },
            }
        }
    }

    /// [`Doc::parse_in`] が引く額と同じ見積もり（写しを作るときに引く）。
    pub fn cost(&self) -> usize {
        fn el(e: &El) -> usize {
            KID_COST
                + e.name.len()
                + e.attrs
                    .iter()
                    .map(|(k, v)| ATTR_COST + k.len() + v.len())
                    .sum::<usize>()
                + e.kids
                    .iter()
                    .map(|k| match k {
                        Kid::El(x) => el(x),
                        Kid::Raw(r) => KID_COST + r.len(),
                    })
                    .sum::<usize>()
        }
        self.prolog.len() + el(&self.root)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.prolog.clone();
        self.root.write(&mut out);
        out
    }
}

fn start(
    e: &BytesStart<'_>,
    take: &dyn Fn(usize) -> Result<(), SaveError>,
) -> Result<El, SaveError> {
    let name = String::from_utf8(e.name().0.to_vec()).map_err(broken)?;
    take(KID_COST + name.len())?;
    let mut attrs = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(broken)?;
        take(ATTR_COST + a.key.0.len() + a.value.len())?;
        attrs.push((
            String::from_utf8(a.key.0.to_vec()).map_err(broken)?,
            String::from_utf8(a.value.to_vec()).map_err(broken)?,
        ));
    }
    attrs.shrink_to_fit(); // mutants: equivalent — メモリだけ
    Ok(El {
        name,
        attrs,
        kids: Vec::new(),
    })
}

/// 子を要素にして返す（生の文字なら空の要素に置き換える）。
fn force_el<'k>(k: &'k mut Kid, name: &str) -> &'k mut El {
    match k {
        Kid::El(e) => e,
        Kid::Raw(_) => {
            *k = Kid::El(El::new(name));
            force_el(k, name)
        }
    }
}

/// 属性値・文字のエスケープ。XML 1.0 で書けない制御文字は落とす。
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {}
            c => out.push(c),
        }
    }
    out
}

impl El {
    pub fn new(name: &str) -> El {
        El {
            name: name.to_owned(),
            ..El::default()
        }
    }

    /// 属性を足した要素（値はエスケープする）。
    pub fn with(mut self, name: &str, value: impl ToString) -> El {
        self.set(name, Some(value.to_string()));
        self
    }

    pub fn child_el(mut self, kid: El) -> El {
        self.kids.push(Kid::El(kid));
        self
    }

    /// 書かれた文字（エスケープする）を子に足す。
    pub fn text(mut self, s: &str) -> El {
        self.kids.push(Kid::Raw(escape(s).into_bytes()));
        self
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        out.push(b'<');
        out.extend_from_slice(self.name.as_bytes());
        for (k, v) in &self.attrs {
            // 元が ' で囲まれていた値には " が入りうる
            let q = if v.contains('"') { b'\'' } else { b'"' };
            out.push(b' ');
            out.extend_from_slice(k.as_bytes());
            out.push(b'=');
            out.push(q);
            out.extend_from_slice(v.as_bytes());
            out.push(q);
        }
        if self.kids.is_empty() {
            out.extend_from_slice(b"/>");
            return;
        }
        out.push(b'>');
        for k in &self.kids {
            match k {
                Kid::El(e) => e.write(out),
                Kid::Raw(r) => out.extend_from_slice(r),
            }
        }
        out.extend_from_slice(b"</");
        out.extend_from_slice(self.name.as_bytes());
        out.push(b'>');
    }

    /// 生の値（エスケープされたまま）。
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// 属性を置き換える・足す（値はエスケープする）。`None` は消す。順番は保つ。
    pub fn set(&mut self, name: &str, value: Option<String>) {
        let pos = self.attrs.iter().position(|(k, _)| k == name);
        match (pos, value) {
            (Some(i), Some(v)) => {
                if let Some(a) = self.attrs.get_mut(i) {
                    a.1 = escape(&v);
                }
            }
            (None, Some(v)) => self.attrs.push((name.to_owned(), escape(&v))),
            (Some(i), None) => {
                self.attrs.remove(i);
            }
            (None, None) => {}
        }
    }

    pub fn els(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|k| match k {
            Kid::El(e) => Some(e),
            Kid::Raw(_) => None,
        })
    }

    pub fn els_mut(&mut self) -> impl Iterator<Item = &mut El> {
        self.kids.iter_mut().filter_map(|k| match k {
            Kid::El(e) => Some(e),
            Kid::Raw(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&El> {
        self.els().find(|e| e.name == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut El> {
        self.els_mut().find(|e| e.name == name)
    }

    /// 子要素の番号（要素だけを数える）で引く。
    pub fn nth(&self, i: u32) -> Option<&El> {
        self.els().nth(usize::try_from(i).ok()?)
    }

    pub fn at(&self, path: &[u32]) -> Option<&El> {
        path.iter().try_fold(self, |e, &i| e.nth(i))
    }

    pub fn path_mut(&mut self, names: &[&str]) -> Option<&mut El> {
        let mut e = self;
        for n in names {
            e = e.child_mut(n)?;
        }
        Some(e)
    }

    /// 名前が `name` の子を返す。無ければ `order`（スキーマの順）に従った位置に空で足す。
    pub fn ensure(&mut self, name: &str, order: &[&str]) -> &mut El {
        let found = self
            .kids
            .iter()
            .position(|k| matches!(k, Kid::El(e) if e.name == name));
        let mut i = match found {
            Some(i) => i,
            None => self.put_at(&[name], Some(El::new(name)), order),
        };
        if i >= self.kids.len() {
            self.kids.push(Kid::El(El::new(name)));
            i = self.kids.len() - 1;
        }
        force_el(&mut self.kids[i], name)
    }

    /// 名前が `group` のどれかの子をすべて消し、`new` があれば `order` の順の位置に入れる
    /// （元の子があった位置を優先）。`order` に無い名前（拡張）の子より前に入る。
    pub fn put(&mut self, group: &[&str], new: Option<El>, order: &[&str]) {
        self.put_at(group, new, order);
    }

    /// [`El::put`] と同じ。入れた位置を返す（入れなければ子の数）。
    fn put_at(&mut self, group: &[&str], new: Option<El>, order: &[&str]) -> usize {
        let first = self
            .kids
            .iter()
            .position(|k| matches!(k, Kid::El(e) if group.contains(&e.name.as_str())));
        self.kids
            .retain(|k| !matches!(k, Kid::El(e) if group.contains(&e.name.as_str())));
        let Some(new) = new else {
            return self.kids.len();
        };
        let at = first.unwrap_or_else(|| {
            let rank = |n: &str| order.iter().position(|o| *o == n).unwrap_or(order.len());
            let mine = rank(&new.name);
            self.kids
                .iter()
                .position(|k| matches!(k, Kid::El(e) if rank(&e.name) > mine))
                .unwrap_or(self.kids.len())
        });
        let at = at.min(self.kids.len());
        self.kids.insert(at, Kid::El(new));
        at
    }

    /// 子孫を含めて、条件に合う要素を消す。
    pub fn remove_where(&mut self, f: &dyn Fn(&El) -> bool) {
        self.kids.retain(|k| !matches!(k, Kid::El(e) if f(e)));
        for e in self.els_mut() {
            e.remove_where(f);
        }
    }

    /// 子孫を含めた要素を順に訪ねる。
    pub fn walk_mut(&mut self, f: &mut dyn FnMut(&mut El)) {
        f(self);
        for e in self.els_mut() {
            e.walk_mut(f);
        }
    }

    pub fn walk(&self, f: &mut dyn FnMut(&El)) {
        f(self);
        for e in self.els() {
            e.walk(f);
        }
    }

    /// 接頭辞を除いた名前。
    pub fn local(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or(&self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_bytes_and_edits() {
        let src = br#"<?xml version="1.0"?>
<a:r xmlns:a="u" x='1"'><!-- c --><a:t>a &amp; b</a:t><a:e></a:e></a:r>"#;
        let mut d = Doc::parse(src).unwrap(); // allow-compliance
        assert_eq!(
            String::from_utf8(d.to_bytes()).unwrap(), // allow-compliance
            "<?xml version=\"1.0\"?>\n<a:r xmlns:a=\"u\" x='1\"'><!-- c --><a:t>a &amp; b</a:t><a:e/></a:r>"
        );
        assert_eq!(d.root.nth(1).map(|e| e.name.as_str()), Some("a:e"));
        d.root.set("y", Some("<".into()));
        d.root
            .put(&["a:t"], Some(El::new("a:t").text("x")), &["a:t", "a:e"]);
        d.root
            .put(&["a:z"], Some(El::new("a:z")), &["a:t", "a:z", "a:e"]);
        let s = String::from_utf8(d.to_bytes()).unwrap(); // allow-compliance
        assert!(
            s.ends_with("y=\"&lt;\"><!-- c --><a:t>x</a:t><a:z/><a:e/></a:r>"),
            "{s}"
        );
        assert!(Doc::parse(b"<a><b></a>").is_err());
        assert!(Doc::parse("<a>".repeat(MAX_DEPTH + 1).as_bytes()).is_err());
    }

    #[test]
    fn parse_in_budget_exact_and_one_over_and_merges_raw() {
        let src = b"<?xml version=\"1.0\"?>\n<a x=\"1\">t &amp; u<!-- c --><?pi z?>v<b/>w</a>";
        let d = Doc::parse(src).unwrap(); // allow-compliance
        assert_eq!(d.to_bytes(), src);
        // 続く生の文字（文字・実体・コメント・処理命令）は1つにまとめる
        assert_eq!(d.root.kids.len(), 3);
        assert_eq!(d.root.nth(0).map(|e| e.name.as_str()), Some("b"));
        let cost = d.cost();
        let expect = 22 // prolog
            + (KID_COST + 1) + (ATTR_COST + 2) // a と x="1"
            + KID_COST + "t &amp; u<!-- c --><?pi z?>v".len()
            + (KID_COST + 1) // b
            + KID_COST + 1; // w
        assert_eq!(cost, expect);
        let budget = Budget::new(cost);
        assert!(Doc::parse_in(src, &budget).is_ok());
        assert_eq!(budget.left(), 0);
        let budget = Budget::new(cost - 1);
        assert!(matches!(
            Doc::parse_in(src, &budget),
            Err(SaveError::Unsupported(TOO_LARGE))
        ));
        // コメントだけを大量に並べても数える
        let many = format!("<a>{}</a>", "<!---->".repeat(1000));
        let budget = Budget::new(KID_COST + 1 + KID_COST + 6999);
        assert!(Doc::parse_in(many.as_bytes(), &budget).is_err());
    }

    #[test]
    fn escape_drops_control_chars() {
        assert_eq!(escape("a\u{1}<\"\t"), "a&lt;&quot;\t");
    }
}
