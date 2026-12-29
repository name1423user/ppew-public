//! 直した文字の段落を元の段落と内容で対応づけ、モデルが知らない中身（`a:fld`、`mc:AlternateContent` の
//! 数式など）を書き直した段落の元の位置へ持ち越す（CLAUDE.md「理解しない要素を消さない」）。
//! 位置は段落の中の文字数（`char`）で数える。

use ppew_core::model::{Paragraph, RunProps};

use crate::SaveError;
use crate::raw::El;

/// 表の大きさの上限（超えたら対応を取らない。持ち越す物があれば保存を断る）。
const MAX_CELLS: usize = 4_000_000;
/// 段落の区切りの印（XML の文字に NUL は無い）。
const SEP: char = '\0';
const LOST: SaveError =
    SaveError::Unsupported("スライド番号・日付・数式などを残せない直し方です。元に戻してください");

/// 書き直す段落へ持ち越す物。
#[derive(Default)]
pub(super) struct Keep {
    /// 文字の範囲がそのまま残ったフィールド（`a:fld` の要素と元の書式）。位置の順。
    pub fields: Vec<(usize, usize, El, RunProps)>,
    /// 幅の無い知らない要素と、その位置。位置の順。
    pub extras: Vec<(usize, El)>,
    /// 組み立てる段落の文字ごとの、元の（段落, ラン）。足した文字は `None`。
    pub from: Vec<Option<(usize, usize)>>,
}

pub(super) enum Plan {
    /// 元の段落 `.0` のまま（消えた段落から移ってきた要素だけ `Keep::extras` に入る）。
    Copy(usize, Keep),
    /// 段落を組み立てる。`tpl` は書式の写し元の段落。
    Build { tpl: Option<usize>, keep: Keep },
}

/// 元の段落の中の、持ち越しが要る物。
#[derive(Default)]
struct Special<'a> {
    /// (開始, 文字, 要素, 書式)
    fields: Vec<(usize, Vec<char>, &'a El, &'a RunProps)>,
    extras: Vec<(usize, &'a El)>,
}

fn special<'a>(p: &'a Paragraph, raw: &'a El) -> Special<'a> {
    let mut s = Special::default();
    let mut runs = p.runs.iter();
    let mut at = 0;
    for e in raw.els() {
        match e.name.as_str() {
            "a:pPr" | "a:endParaRPr" => {}
            "a:r" | "a:fld" | "a:br" => {
                let Some(run) = runs.next() else { continue };
                let text: Vec<char> = run.text.chars().collect();
                let len = text.len();
                if e.name == "a:fld" {
                    if len == 0 {
                        s.extras.push((at, e));
                    } else {
                        s.fields.push((at, text, e, &run.props));
                    }
                }
                at += len;
            }
            _ => s.extras.push((at, e)),
        }
    }
    s
}

/// 重み付きの最長共通部分列。`lens[i]` は元の i 番目が相手の側で占める長さ、`eq(i, j)` は相手の j から
/// 一致するか。返すのは元の i ごとの相手の開始位置。表が大きすぎれば、前後の一致だけと `false`。
fn lcs(
    lens: &[usize],
    m: usize,
    eq: impl Fn(usize, usize) -> bool,
    weight: impl Fn(usize) -> u64,
) -> (Vec<Option<usize>>, bool) {
    let n = lens.len();
    let mut out = vec![None; n];
    let (mut i0, mut j0, mut i1, mut j1) = (0, 0, n, m);
    while i0 < i1 && j0 + lens[i0] <= j1 && eq(i0, j0) {
        out[i0] = Some(j0);
        j0 += lens[i0];
        i0 += 1;
    }
    while i1 > i0 && j1 >= j0 + lens[i1 - 1] && eq(i1 - 1, j1 - lens[i1 - 1]) {
        i1 -= 1;
        j1 -= lens[i1];
        out[i1] = Some(j1);
    }
    let (rows, cols) = (i1 - i0 + 1, j1 - j0 + 1);
    if rows.saturating_mul(cols) > MAX_CELLS {
        return (out, false);
    }
    let mut dp = vec![0u64; rows * cols];
    let fits = |i: usize, j: usize| j + lens[i] <= j1 && eq(i, j);
    for i in (i0..i1).rev() {
        for j in (j0..=j1).rev() {
            let (r, c) = (i - i0, j - j0);
            let mut best = dp[(r + 1) * cols + c];
            if j < j1 {
                best = best.max(dp[r * cols + c + 1]);
            }
            if fits(i, j) {
                best = best.max(weight(i) + dp[(r + 1) * cols + c + lens[i]]);
            }
            dp[r * cols + c] = best;
        }
    }
    let (mut i, mut j) = (i0, j0);
    while i < i1 && j <= j1 {
        let (r, c) = (i - i0, j - j0);
        let here = dp[r * cols + c];
        if fits(i, j) && here == weight(i) + dp[(r + 1) * cols + c + lens[i]] {
            out[i] = Some(j);
            j += lens[i];
            i += 1;
        } else if here == dp[(r + 1) * cols + c] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (out, true)
}

fn text_len(p: &Paragraph) -> usize {
    p.runs.iter().map(|r| r.text.chars().count()).sum()
}

/// 新しい段落 `now` の書き方を、元の段落（`base` と要素 `raws`）から決める。
pub(super) fn plan(
    base: &[Paragraph],
    raws: &[El],
    now: &[Paragraph],
) -> Result<Vec<Plan>, SaveError> {
    let n = base.len().min(raws.len());
    let specials: Vec<Special> = base.iter().zip(raws).map(|(p, r)| special(p, r)).collect();
    let (same, _) = lcs(
        &vec![1; n],
        now.len(),
        |i, j| base.get(i) == now.get(j),
        |i| {
            let s = &specials[i];
            let has = !s.fields.is_empty() || !s.extras.is_empty();
            2 * text_len(&base[i]) as u64 + 2 + u64::from(has)
        },
    );
    let mut plans: Vec<Plan> = now
        .iter()
        .map(|_| Plan::Build {
            tpl: None,
            keep: Keep::default(),
        })
        .collect();
    let mut anchors = Vec::new();
    for (i, j) in same.iter().enumerate() {
        if let Some(j) = *j {
            plans[j] = Plan::Copy(i, Keep::default());
            anchors.push((i, j));
        }
    }
    anchors.push((n, now.len()));
    let (mut a, mut c) = (0, 0);
    for (b, d) in anchors {
        gap(base, &specials, now, a..b, c..d, &mut plans)?;
        (a, c) = (b + 1, d + 1);
    }
    for (j, plan) in plans.iter_mut().enumerate() {
        if let Plan::Build { tpl, keep } = plan {
            if tpl.is_none() {
                *tpl = base.len().checked_sub(1).map(|last| j.min(last));
            }
            keep.extras.sort_by_key(|e| e.0);
        }
    }
    Ok(plans)
}

/// 対応の付かない段落どうし（元の `old`、新しい `new`）を文字ごとに対応づける。
fn gap(
    base: &[Paragraph],
    specials: &[Special],
    now: &[Paragraph],
    old: std::ops::Range<usize>,
    new: std::ops::Range<usize>,
    plans: &mut [Plan],
) -> Result<(), SaveError> {
    struct Old<'a> {
        text: Vec<char>,
        para: usize,
        run: usize,
        field: Option<(&'a El, &'a RunProps)>,
    }
    let mut toks: Vec<Old> = Vec::new();
    // (何番目のトークンの前か, 要素)
    let mut extras: Vec<(usize, &El)> = Vec::new();
    let mut has_field = false;
    for i in old {
        let s = &specials[i];
        has_field |= !s.fields.is_empty();
        let (chars, runs): (Vec<char>, Vec<usize>) = base[i]
            .runs
            .iter()
            .enumerate()
            .flat_map(|(k, r)| r.text.chars().map(move |c| (c, k)))
            .unzip();
        let mut fields = s.fields.iter().peekable();
        let mut rest = s.extras.iter().peekable();
        let mut at = 0;
        loop {
            while let Some((_, e)) = rest.next_if(|x| x.0 <= at) {
                extras.push((toks.len(), *e));
            }
            if at >= chars.len() {
                break;
            }
            let (text, field) = match fields.next_if(|f| f.0 == at) {
                Some((_, t, e, p)) => (t.clone(), Some((*e, *p))),
                None => (vec![chars[at]], None),
            };
            let run = runs[at];
            at += text.len();
            toks.push(Old {
                text,
                run,
                para: i,
                field,
            });
        }
        toks.push(Old {
            text: vec![SEP],
            para: i,
            run: 0,
            field: None,
        });
    }
    // (文字, 段落, 段落の中の位置)
    let mut cur: Vec<(char, usize, usize)> = Vec::new();
    for q in new.clone() {
        let mut at = 0;
        for ch in now[q].runs.iter().flat_map(|r| r.text.chars()) {
            cur.push((ch, q, at));
            at += 1;
        }
        cur.push((SEP, q, at));
    }
    let lens: Vec<usize> = toks.iter().map(|t| t.text.len()).collect();
    let (map, complete) = lcs(
        &lens,
        cur.len(),
        |i, j| {
            cur.get(j..j + lens[i])
                .is_some_and(|c| c.iter().map(|c| c.0).eq(toks[i].text.iter().copied()))
        },
        |i| 2 * lens[i] as u64 + u64::from(toks[i].field.is_some()),
    );
    if !complete && (has_field || !extras.is_empty()) {
        return Err(LOST);
    }

    // 書式の写し元は、その段落に残った最初の文字（無ければ区切り）の元の段落
    for want_sep in [false, true] {
        for (t, j) in toks.iter().zip(&map) {
            if let Some((ch, q, _)) = j.and_then(|j| cur.get(j))
                && (*ch == SEP) == want_sep
                && let Some(Plan::Build { tpl, .. }) = plans.get_mut(*q)
            {
                tpl.get_or_insert(t.para);
            }
        }
    }
    for q in new.clone() {
        if let Some(Plan::Build { keep, .. }) = plans.get_mut(q) {
            keep.from = vec![None; text_len(&now[q])];
        }
    }
    for (t, j) in toks.iter().zip(&map) {
        for (k, ch) in t.text.iter().enumerate() {
            if *ch != SEP
                && let Some(&(_, q, at)) = j.and_then(|j| cur.get(j + k))
                && let Some(Plan::Build { keep, .. }) = plans.get_mut(q)
                && let Some(slot) = keep.from.get_mut(at)
            {
                *slot = Some((t.para, t.run));
            }
        }
    }
    for (t, j) in toks.iter().zip(&map) {
        let (Some((e, props)), Some(&(_, q, at))) = (t.field, j.and_then(|j| cur.get(j))) else {
            continue;
        };
        // 欄は1かたまりなので、途中で書式が分かれていても先頭の書式で欄ごと残す（保存を断らない）。
        if let Some(Plan::Build { keep, .. }) = plans.get_mut(q) {
            keep.fields
                .push((at, t.text.len(), e.clone(), props.clone()));
        }
    }
    for (t, e) in extras {
        // 直前か直後の残った文字・区切りの隣へ。文字全体の頭と終わりはいつでも残る
        let before = t.checked_sub(1).and_then(|i| Some((i, map[i]?)));
        let after = map.get(t).copied().flatten().and_then(|j| cur.get(j));
        let (q, at) = if t == 0 {
            (new.start, 0)
        } else if let Some((i, j)) = before {
            match cur.get(j + lens[i] - 1) {
                Some(&(SEP, q, _)) => (q + 1, 0),
                Some(&(_, q, at)) => (q, at + 1),
                None => return Err(LOST),
            }
        } else if let Some(&(_, q, at)) = after {
            (q, at)
        } else {
            return Err(LOST);
        };
        // その段落が無ければ最後の段落の終わり
        let (q, at) = match now.len().checked_sub(1) {
            Some(last) if q > last => (last, now.get(last).map_or(0, text_len)),
            _ => (q, at),
        };
        match plans.get_mut(q) {
            Some(Plan::Build { keep, .. } | Plan::Copy(_, keep)) => {
                keep.extras.push((at, e.clone()));
            }
            None => return Err(LOST),
        }
    }
    Ok(())
}
