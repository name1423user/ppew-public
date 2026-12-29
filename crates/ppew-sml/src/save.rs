//! 往復保存（D-038）。IronCalc の書き出しは使わず、元の zip を保持して、
//! 変えたシートの `<c>` だけ書き換える。他の部品・要素は読み込み時のまま。

use crate::Workbook;
use crate::style_save::StyleMap;
use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::static_analysis::add_implicit_intersection;
use ironcalc::base::expressions::token::Error;
use ironcalc::base::types::{ArrayKind, Cell, FormulaValue};
use ppew_core::package::{Limits, Package, open_package_bytes, resolve_target};
use ppew_ooxml::{PartChanges, save_with_parts_to_vec};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::HashMap;
use std::collections::HashSet;

/// 保存に失敗した理由。
#[derive(Debug)]
pub enum SaveError {
    /// 元のバイト列を開けない。
    Package(ppew_core::package::OpenError),
    /// zip の書き出しに失敗した。
    Write(ppew_ooxml::SaveError),
    /// 元の XML を解釈できない（中身は短い理由）。
    Broken(&'static str),
    /// まだ書き換えられない中身（配列数式など）。
    Unsupported(&'static str),
}

/// `original` の zip を保ち、`wb` で変えたセルだけ書き換えた .xlsx を返す。
/// 変更が無ければ全部品が元と同じバイト。
///
/// `original` は開いた時のバイト列を Workbook が生きている間ずっと渡す（保存後に差し替えない。D-015）。
/// 変更箇所は開いた時のセルと比べて決めるので、差し替えると「保存→元に戻す」の戻した値が書かれない。
///
/// 再計算で値が変わった数式セルは `<v>` と `t` だけ書き戻す。文字列は sharedStrings を触らず inlineStr で書く。
pub fn save_xlsx_preserving(original: &[u8], wb: &Workbook) -> Result<Vec<u8>, SaveError> {
    save_xlsx_preserving_with_heights(original, wb, &[])
}

/// `save_xlsx_preserving` に、文字に合わせて広げた行の高さ（画面の計算。シート, 0 始まりの行, px）を
/// 足して書く。高さは編集したセルのある行で、高さを手で決めていない・隠していない行だけ、
/// `customHeight` を付けずに `ht`（pt = px × 72 / 96）で書く。customHeight は手で決めた高さの印で、
/// 付けない ht は自動で決まった高さ（ironcalc-0.9.1 import/sheet_data.rs:306-308 の読み方。
/// ECMA-376 Part 1 18.3.1.73 row の customHeight は要確認）。編集していない行は書かない
/// （何も変えない保存をバイト単位で同じに保つため）。
pub fn save_xlsx_preserving_with_heights(
    original: &[u8],
    wb: &Workbook,
    auto_heights: &[(u32, u32, f64)],
) -> Result<Vec<u8>, SaveError> {
    // 文字列の位置計算の見落とし・IronCalc の unwrap で落ちても、アプリを落とさず保存の失敗にする
    // mutants: untested — 今は保存で panic する入力が見つかっていない（見つかったら直して試験に足す）
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        save_preserving(original, wb, auto_heights)
    }))
    .unwrap_or(Err(SaveError::Broken("保存の途中で内部の不具合が起きた")))
}

fn save_preserving(
    original: &[u8],
    wb: &Workbook,
    auto_heights: &[(u32, u32, f64)],
) -> Result<Vec<u8>, SaveError> {
    refuse_broken(wb)?;
    let open =
        |b: &[u8]| open_package_bytes(b.to_vec(), &Limits::default()).map_err(SaveError::Package);
    let mut pkg = open(original)?;
    // 開くときに直して読んだファイルは、直した形を元にして書き換える（repair.rs）
    let repaired = crate::repair::repair(&pkg);
    if let Some(b) = &repaired {
        pkg = open(b)?;
    }
    let original = repaired.as_deref().unwrap_or(original);
    let mut changes = PartChanges::new();
    let mut removed = Vec::new();
    // シートの操作があれば workbook.xml・関係・足した・消した部品をここで決める（SH-M5-1b）
    let map = crate::sheet_save::plan(&pkg, wb, &mut changes, &mut removed)?;
    crate::struct_save::guard(wb, &map)?;
    let ops = crate::struct_save::original_ops(wb, &map);
    let renames = map.pairs();
    let mut layout = wb.layout_changed_sheets();
    // 枠の固定・オートフィルターが開いた時と違うシート（SH-M5-1e）。フィルターで隠した行は
    // `<row>` の hidden なので、行の設定も書く
    let freeze_sheets = wb.freeze_changed_sheets();
    let filter_sheets = wb.filter_changed_sheets();
    layout.extend(filter_sheets.iter().copied());
    // 入力規則が開いた時と違うシート（SH-M5-1e2）
    let dv_sheets = wb.validation_changed_sheets();
    // 列・行の書式と結合が開いた時と違うシート（SH-M5-1d）
    let fmt_sheets = wb.format_changed_sheets();
    layout.extend(fmt_sheets.iter().copied());
    // 範囲の書式の長方形のあるシート（SH-M5-4c2。長方形の所に空のセルを書く）
    let wide_sheets = wb.wide_sheets();
    let page_edited = wb.prints.iter().any(|p| p.page_edited);
    let styles = crate::style_save::plan(&pkg, wb, &mut changes, &fmt_sheets)?;
    // 条件付き書式が開いた時と違うシートと、足す dxf（SH-M5-1e3）
    let cf_sheets = wb.cond_changed_sheets();
    let cf_dxfs = crate::cond_save::plan_dxfs(&pkg, wb, &mut changes, &cf_sheets)?;
    // 行・列の挿入削除があれば、元のバイト列を開き直して式を比べる（SH-M5-1c）
    // 式を動かす構文解析の器は保存1回で1つ（SH-M5-5s26 M-3）。元の XML の式を読むので、元のシート名で作る
    // 足したシート・複製したシートの挿入削除は `ops` に入らないが、そのシートを指す元の式や写した部品は
    // 変わる。`structure_changed` はそれも含む
    let mut orig = if !wb.structure_changed() {
        None
    } else {
        let o = crate::open_xlsx_bytes(original)
            .map_err(|_| SaveError::Broken("元のブックを開き直せない"))?;
        let d = crate::edit::Displacer::new(&o.model)
            .map_err(|_| SaveError::Broken("式を読む準備ができない"))?;
        Some((o, d))
    };
    // 足してから消したシートは `map` に残らないが、その名前を指していた式は変わる
    let names = wb.stale_names(&map.stale);
    let untouched = crate::untouched::Untouched::new(wb, original, &map);
    if !wb.dirty.is_empty()
        || !layout.is_empty()
        || !freeze_sheets.is_empty()
        || !dv_sheets.is_empty()
        || !cf_sheets.is_empty()
        || map.changed
        || !names.is_empty()
        || orig.is_some()
        || !wide_sheets.is_empty()
        || page_edited
    {
        // 依存先が別シートにもあるので、全シートの数式セルの保存値を見直す。
        for (sheet, path) in map.parts.iter().enumerate() {
            let is_new = map.orig.get(sheet).is_some_and(Option::is_none);
            let sheet = sheet as u32;
            let has_layout = layout.contains(&sheet);
            // 複製したシートは元の XML の固定を写しているので、固定が無くても書き直す
            // mutants: equivalent — `&&` を `||` にすると足しただけのシートも固定を書き直すが、固定の無い空のシートは変わらない
            let dup = is_new
                && wb
                    .model
                    .workbook
                    .worksheet(sheet)
                    .is_ok_and(|w| wb.duplicated_from(w.sheet_id).is_some());
            let has_freeze = freeze_sheets.contains(&sheet) || dup;
            let has_dv = dv_sheets.contains(&sheet);
            let has_cf = cf_sheets.contains(&sheet);
            let has_wide = wide_sheets.contains(&sheet);
            if wb.dirty.is_empty()
                && !has_wide
                && !has_layout
                && !has_freeze
                && !has_dv
                && !has_cf
                && !page_edited
                && !map.changed
                && names.is_empty()
                && orig.is_none()
            {
                continue;
            }
            let bytes = match changes.get(path) {
                Some(b) => b.clone(),
                None => pkg
                    .read_xml_part(path)
                    .map_err(|_| SaveError::Broken("シートを読めない"))?,
            };
            let mut xml =
                String::from_utf8(bytes).map_err(|_| SaveError::Broken("UTF-8 ではない"))?;
            let mut touched = has_layout || has_freeze || has_dv || has_cf || is_new;
            if let Some(old) = map.orig.get(sheet as usize).copied().flatten() {
                let at = (old as u32, sheet);
                touched |= match &mut orig {
                    // 名前の変わった式も、元の式と今の式の違いとして直る
                    Some((o, d)) => {
                        crate::struct_save::patch_sheet(&mut xml, wb, o, d, &ops, at, &map.stale)?
                    }
                    None => crate::sheet_save::rename_formulas(&mut xml, wb, sheet, &names)?,
                };
                if !renames.is_empty() {
                    touched |= crate::sheet_save::map_sheet_rules(&mut xml, |f| {
                        Ok(crate::sheet_save::rename_refs(f, &renames))
                    })?;
                }
            }
            if has_freeze {
                xml = crate::view_save::fix_freeze(&xml, wb, sheet)?;
            }
            if filter_sheets.contains(&sheet) {
                xml = crate::view_save::fix_filter(&xml, wb, sheet)?;
            }
            if has_dv {
                xml = crate::view_save::fix_validations(&xml, wb, sheet)?;
            }
            if has_cf {
                xml = crate::cond_save::fix_cond(&xml, wb, sheet, &cf_dxfs)?;
            }
            if fmt_sheets.contains(&sheet) {
                let fixed = crate::struct_save::fix_merges(&xml, wb, sheet)?;
                // mutants: equivalent — fmt_sheets は layout に足してあるので、has_layout で touched は既に true
                touched |= fixed != xml;
                xml = fixed;
            }
            let print = wb.print_setup(sheet);
            if print.page_edited {
                xml = crate::print_save::fix_page(&xml, &print)?;
                touched = true;
            }
            let mut cells: Vec<(i32, i32)> = wb
                .dirty
                .iter()
                .filter(|d| d.0 == sheet)
                .map(|d| (d.1, d.2))
                .collect();
            if has_wide {
                cells.extend(wb.wide_cells(sheet).into_iter().map(|(r, c, _)| (r, c)));
                cells.sort_unstable();
                cells.dedup();
            }
            add_shared_followers(&xml, &mut cells);
            let saved = saved_values(&xml, &cells);
            patch_cells(&mut xml, wb, &styles, sheet, &cells)?;
            touched |= !cells.is_empty();
            let auto: Vec<(u32, f64)> = auto_heights
                .iter()
                .filter(|h| h.0 == sheet)
                .map(|h| (h.1, h.2))
                .collect();
            // 高さを書くのは編集したセルのある行だけなので、ここで touched は変わらない。
            crate::layout_save::patch_layout(&mut xml, wb, &styles, sheet, has_layout, &auto)?;
            let keep = |r, c| untouched.keep((sheet, r, c));
            if refresh_formula_values(&mut xml, wb, sheet, &saved, keep) || touched {
                changes.insert(path.clone(), xml.into_bytes());
            }
        }
    }
    // 番地を動かしてから名前を直す（番地は元の名前で読む）
    if let Some((o, d)) = &mut orig {
        crate::struct_save::patch_parts(&pkg, wb, o, d, &mut changes, &mut removed, &map, &ops)?;
    }
    // 行・列の挿入削除で drawing の番地を動かした後に当てる（足した写真を二度ずらさない）。
    // 列幅・行高・非表示の変わったシートは、伸ばさない写真のアンカーを書き直す
    let relayout: HashSet<u32> = wb
        .layout_changed_sheets()
        .into_iter()
        .chain(filter_sheets.iter().copied())
        .chain(auto_heights.iter().map(|h| h.0))
        .chain(wb.structures().iter().map(|st| st.sheet))
        .collect();
    crate::chart_save::chart_changes(&pkg, wb, &mut changes, &mut removed, &map, &relayout)?;
    crate::sheet_save::rename_chart_refs(&pkg, &mut changes, &removed, &map)?;
    // 定義を変えた・更新したピボットの部品（SH-M5-1f）。セルの出力は上の patch_cells で書いた
    crate::pivot::pivot_changes(&pkg, wb, &mut changes, &removed, &map)?;
    crate::table_names::sync(&pkg, wb, &mut changes, &map)?;
    crate::print_save::fix_areas(&pkg, wb, &mut changes)?;
    wb.save_precision(&pkg, &mut changes)?;
    let out = save_with_parts_to_vec(&pkg, &changes, &removed).map_err(SaveError::Write)?;
    // 部品の関係やシートの並びまで書き換えたときは、読み直せることを確かめてから渡す
    // mutants: untested — 読み直せないのは保存の不具合のときだけで、その入力を作れない
    if map.changed || !ops.is_empty() {
        let back = crate::open_xlsx_bytes(&out).ok();
        if back.is_none_or(|b| b.sheet_names() != wb.sheet_names()) {
            return Err(SaveError::Broken("書いたファイルを読み直せない"));
        }
    }
    Ok(out)
}

/// 共有の式（`t="shared"`）の元のセルを書き直すと、従うセルは `si` だけが残って式を失う。元が `cells`
/// にある組は、従うセルも足して1つずつ自分の式で書き直す。
fn add_shared_followers(xml: &str, cells: &mut Vec<(i32, i32)>) {
    use quick_xml::events::Event;
    // mutants: equivalent — 早く戻るだけ。`&&` にしても、直すセルか共有の式が無ければ何も足さない
    if cells.is_empty() || !xml.contains("shared") {
        return;
    }
    let edited: HashSet<(i32, i32)> = cells.iter().copied().collect();
    let mut lost = HashSet::new();
    let mut followers = Vec::new();
    let mut cell = None;
    let mut r = quick_xml::Reader::from_str(xml);
    loop {
        match r.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) => {
                let get = |k: &str| {
                    let a = e.try_get_attribute(k).ok().flatten()?;
                    String::from_utf8(a.value.into_owned()).ok()
                };
                match e.local_name().as_ref() {
                    b"c" => {
                        cell = get("r").map(|a| {
                            let row = a.trim_start_matches(|c: char| c.is_ascii_alphabetic());
                            (row.parse().unwrap_or(0), col_index(&a))
                        });
                    }
                    b"f" if get("t").is_some_and(|t| t == "shared") => {
                        let (Some(si), Some(at)) = (get("si"), cell) else {
                            continue;
                        };
                        if get("ref").is_none() {
                            followers.push((si, at));
                        } else if edited.contains(&at) {
                            lost.insert(si);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    cells.extend(
        followers
            .into_iter()
            .filter(|(si, _)| lost.contains(si))
            .map(|(_, at)| at),
    );
    cells.sort_unstable();
    cells.dedup();
}

/// 新しい .xlsx に書けない中身があれば、その理由。
pub(crate) fn new_refusal(wb: &Workbook) -> Option<&'static str> {
    // shortcut: 余白・手動の改ページと保存値のセルは新しい部品に書けない（新しい表で作れるようにするときに足す）
    let refuse = [
        (
            // 新しい書き出しは workbookPr を書かないので、日付が4年ずれる。
            wb.model.workbook.settings.date1904,
            "1904年起点の日付のブックは、新しい .xlsx に保存できません",
        ),
        (
            wb.structure_changed() && wb.pivots.iter().any(|p| !p.is_empty()),
            "ピボットテーブルのあるブックの行・列の挿入・削除は、まだ新しい .xlsx に保存できません",
        ),
        (
            wb.prints.iter().any(|p| {
                p.margins_in != crate::PrintSetupInfo::default().margins_in
                    || !p.row_breaks.is_empty()
                    || !p.col_breaks.is_empty()
            }),
            "余白・改ページの設定のあるブックは、まだ新しい .xlsx に保存できません",
        ),
        (
            wb.frozen
                .values()
                .any(|(_, k)| *k != crate::FrozenKind::Typed),
            "外部参照・Web 関数のあるブックは、まだ新しい .xlsx に保存できません",
        ),
    ];
    refuse.iter().find(|(has, _)| *has).map(|(_, why)| *why)
}

/// 元の zip が無いブック（.xls・.csv を開いたもの）を新しい .xlsx にする（.xlsx で別名保存）。
///
/// 落とす部品が無いので IronCalc の書き出しを使う（D-038 の理由は元の zip がある時だけ）。
/// IronCalc が書かない PPEW 側の中身のうち、グラフ・ピボット・入力規則・オートフィルターは、書き出した
/// ものを元のファイルに見立てて往復保存で足す（D-180）。印刷設定・評価しないセルの保存値がある間は、
/// 黙って落とさず `Unsupported` で断る。
pub fn save_xlsx_new(wb: &Workbook) -> Result<Vec<u8>, SaveError> {
    refuse_broken(wb)?;
    if let Some(why) = new_refusal(wb) {
        return Err(SaveError::Unsupported(why));
    }
    // IronCalc の書き出しには unwrap がある（API-NOTES）ので panic を Err にする。
    // 範囲の書式の長方形は IronCalc の書き出しが知らないので、セルにした写しを書く（SH-M5-4c2）
    let wide = wb
        .model_with_wide_cells()
        .map_err(|_| SaveError::Broken("新しい .xlsx を書けない"))?;
    let model = wide.as_ref().unwrap_or(&wb.model);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ironcalc::export::save_xlsx_to_writer(model, std::io::Cursor::new(Vec::new()))
    }));
    match r {
        Ok(Ok(c)) => add_extras(wb, fix_new_formulas(wb, c.into_inner())?),
        Ok(Err(_)) | Err(_) => Err(SaveError::Broken("新しい .xlsx を書けない")),
    }
}

/// 書き出した .xlsx（`base`）を開き直し、IronCalc が書かない中身を移して往復保存する。
fn add_extras(wb: &Workbook, base: Vec<u8>) -> Result<Vec<u8>, SaveError> {
    if !wb.has_extras() {
        return Ok(base);
    }
    let mut b = crate::open_xlsx_bytes(&base)
        .map_err(|_| SaveError::Broken("書き出した .xlsx を開き直せない"))?;
    if b.sheet_names() != wb.sheet_names() {
        return Err(SaveError::Broken("書き出した .xlsx のシートが合わない"));
    }
    b.take_extras(wb);
    save_xlsx_preserving(&base, &b)
}

/// `#CIRC!` のマス（`t="e"`）を、値の無いマスにする。値だけの貼り付けで残った定数は 0。
fn drop_circ(xml: &str) -> String {
    let mut parts = xml.split("<v>#CIRC!</v>");
    let mut out = parts.next().unwrap_or_default().to_string();
    for rest in parts {
        let c = out.rfind("<c ").unwrap_or(0);
        if let Some(t) = out[c..].find(" t=\"e\"") {
            out.replace_range(c + t..c + t + 6, "");
        }
        if !out[c..].contains("<f") {
            out.push_str("<v>0</v>");
        }
        out.push_str(rest);
    }
    out
}

/// IronCalc の書き出しは知らない関数名を小文字で `<f>` に書き、CEILING に `_xlfn.` を付ける（fn_case.rs）。直す。
fn fix_new_formulas(wb: &Workbook, out: Vec<u8>) -> Result<Vec<u8>, SaveError> {
    let all = || wb.model.parsed_formulas.iter().flatten();
    let names: Vec<String> = all()
        .flat_map(|(n, _)| crate::fn_case::fn_names(n))
        .collect();
    // IronCalc の書き出しは式の中の `_x0041_` の形にも `_x005F_` を足すが、式は読むとき戻らない
    let escaped = wb
        .model
        .workbook
        .worksheets
        .iter()
        .any(|w| w.shared_formulas.iter().any(|f| f.contains("_x")));
    // IronCalc の循環の値 `#CIRC!` は Excel に無いので書かない
    let circ = wb.model.workbook.worksheets.iter().any(|w| {
        w.sheet_data.cells().any(|(_, _, c)| {
            matches!(
                &*c,
                Cell::ErrorCell {
                    ei: Error::CIRC,
                    ..
                } | Cell::CellFormula {
                    v: FormulaValue::Error {
                        ei: Error::CIRC,
                        ..
                    },
                    ..
                } | Cell::ArrayFormula {
                    v: FormulaValue::Error {
                        ei: Error::CIRC,
                        ..
                    },
                    ..
                }
            )
        })
    });
    if names.is_empty()
        && !circ
        && !escaped
        && !all()
            .any(|(n, _)| crate::fn_case::has_legacy_prefixed(n) || needs_array(n, true, false))
    {
        return Ok(out);
    }
    let pkg = open_package_bytes(out, &Limits::default()).map_err(SaveError::Package)?;
    let mut changes = PartChanges::new();
    for (sheet, path) in (0u32..).zip(sheet_paths(&pkg)?) {
        let raw = pkg.read_xml_part(&path);
        let xml = raw.map_err(|_| SaveError::Broken("書き出したシートを読めない"))?;
        let xml = String::from_utf8(xml).map_err(|_| SaveError::Broken("シートが UTF-8 でない"))?;
        let (mut new, mut pos) = (String::with_capacity(xml.len()), 0);
        while let Some(i) = find_markup(&xml, pos, "<f") {
            let Some(gt) = xml[i..].find('>').map(|j| i + j + 1) else {
                break;
            };
            let open = &xml[i..gt];
            let Some(end) = (open == "<f>" || open.starts_with("<f ") && !open.ends_with("/>"))
                .then(|| xml[gt..].find("</f>").map(|j| gt + j))
                .flatten()
            else {
                new.push_str(&xml[pos..gt]);
                pos = gt;
                continue;
            };
            let body = quick_xml::escape::unescape(&xml[gt..end])
                .map_err(|_| SaveError::Broken("書き出した式を読めない"))?;
            // 普通の式で書かれた、配列として計算する式は1マスの配列数式にする
            let cell = (open == "<f>")
                .then(|| xml[..i].rfind("<c r=\""))
                .flatten()
                .and_then(|c| xml[c + 6..i].split('"').next())
                .filter(|a| {
                    let row = a.trim_start_matches(|c: char| c.is_ascii_alphabetic());
                    let (row, col) = (row.parse().unwrap_or(0), col_index(a));
                    wb.cell_node(sheet, row, col)
                        .is_some_and(|n| needs_array(n, true, false))
                });
            match cell {
                Some(a) => {
                    new.push_str(&xml[pos..gt - 1]);
                    new.push_str(&format!(" t=\"array\" ref=\"{a}\">"));
                }
                None => new.push_str(&xml[pos..gt]),
            }
            new.push_str(&esc(&crate::fn_case::restore(
                &body.replace("_x005F_", "_"),
                || names.clone(),
                true,
            )));
            pos = end;
        }
        new.push_str(&xml[pos..]);
        if circ {
            new = drop_circ(&new);
        }
        if new != xml {
            changes.insert(path, new.into_bytes());
        }
    }
    save_with_parts_to_vec(&pkg, &changes, &[]).map_err(SaveError::Write)
}

/// 計算の panic で前の状態に戻せなかったブック（`History.broken`）は、中身が途中の状態かもしれないので保存しない。
fn refuse_broken(wb: &Workbook) -> Result<(), SaveError> {
    match wb.is_broken() {
        true => Err(SaveError::Unsupported(crate::edit::BROKEN)),
        false => Ok(()),
    }
}

/// シートの番号（IronCalc の並び＝ワークシートだけ）→ 部品名。
pub(crate) fn sheet_paths(pkg: &Package) -> Result<Vec<String>, SaveError> {
    Ok(book_sheet_paths(pkg)?.into_iter().flatten().collect())
}

/// workbook.xml の `<sheet>` の並び（definedName の localSheetId の番号）→ ワークシートの部品名。
/// グラフシートなどワークシートでないものは `None`。
pub(crate) fn book_sheet_paths(pkg: &Package) -> Result<Vec<Option<String>>, SaveError> {
    let broken = |_| SaveError::Broken("workbook を読めない");
    let wbx = pkg.read_xml_part("/xl/workbook.xml").map_err(broken)?;
    let rels = pkg
        .read_xml_part("/xl/_rels/workbook.xml.rels")
        .map_err(broken)?;
    // 関係の Id → (Target, ワークシートか)
    let mut targets: HashMap<String, (String, bool)> = HashMap::new();
    for_each_element(&rels, |name, attrs| {
        if name == "Relationship"
            && let (Some(id), Some(t)) = (attrs.get("Id"), attrs.get("Target"))
        {
            let ws = attrs
                .get("Type")
                .is_some_and(|ty| ty.ends_with("worksheet"));
            targets.insert(id.clone(), (t.clone(), ws));
        }
    })?;
    let mut ids = Vec::new();
    for_each_element(&wbx, |name, attrs| {
        if name == "sheet" {
            // 局所名で引いてよい: 開くときの検査（guard.rs scan_book）が、局所名 id の属性を1つまでにし、
            // それが関係の名前空間のものでなければ断っている
            ids.push(attrs.get("id").cloned());
        }
    })?;
    let mut out = Vec::new();
    for id in ids {
        let (t, ws) = id
            .and_then(|i| targets.get(&i))
            .ok_or(SaveError::Broken("シートの関係が無い"))?;
        // IronCalc はワークシートだけをシートにする（グラフシートは飛ばす。
        // ironcalc-0.9.1 import/worksheets.rs:1033）。sheet_paths で同じに飛ばす
        out.push(match ws {
            true => Some(
                resolve_target("/xl/workbook.xml", t)
                    .map_err(|_| SaveError::Broken("関係先が不正"))?,
            ),
            false => None,
        });
    }
    Ok(out)
}

/// 各要素の（局所名, 属性の局所名 → 値）を渡す。
fn for_each_element(
    xml: &[u8],
    mut f: impl FnMut(&str, &HashMap<String, String>),
) -> Result<(), SaveError> {
    let bad = |_| SaveError::Broken("XML を読めない");
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf).map_err(bad)? {
            Event::Start(e) | Event::Empty(e) => {
                let mut attrs = HashMap::new();
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
                    let v = a
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(bad)?
                        .into_owned();
                    attrs.insert(k, v);
                }
                f(&String::from_utf8_lossy(e.local_name().as_ref()), &attrs);
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
        buf.clear();
    }
}

pub(crate) fn col_name(mut col: i32) -> String {
    let mut s = Vec::new();
    while col > 0 {
        s.push(b'A' + ((col - 1) % 26) as u8);
        col = (col - 1) / 26;
    }
    s.reverse();
    String::from_utf8_lossy(&s).into_owned()
}

/// 列の文字 → 番号（A=1）。長すぎる列は i32::MAX に止める（壊れたファイルで桁あふれしない。
/// 呼び出し側の in_grid などが範囲外として扱う）。
pub(crate) fn col_index(r: &str) -> i32 {
    r.bytes()
        .take_while(u8::is_ascii_alphabetic)
        .fold(0i32, |a, b| {
            a.saturating_mul(26)
                .saturating_add((b.to_ascii_uppercase() - b'A' + 1) as i32)
        })
}

/// 開始タグ文字列から属性値を取る（` name="..."`）。
pub(crate) fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    Some(&tag[i..i + tag[i..].find('"')?])
}

pub(crate) fn esc(s: &str) -> String {
    crate::text::xml_text(s)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `<v>`。前後の空白がある文字列は Excel と同じく `xml:space="preserve"` を付ける。
fn v_elem(text: &str) -> String {
    let space = match text.trim() == text {
        true => "",
        false => " xml:space=\"preserve\"",
    };
    format!("<v{space}>{}</v>", esc(&crate::text::x_string(text)))
}

/// `body` の中の中身のある `<v>`（属性つきも）: (要素の始まり, 中身の始まり, `</v>` の始まり)。
fn v_span(body: &str) -> Option<(usize, usize, usize)> {
    let mut from = 0;
    while let Some(a) = body[from..].find("<v").map(|i| from + i) {
        let gt = a + body[a..].find('>')?;
        let name_ends = body[a + 2..].starts_with(|c: char| c == '>' || c.is_ascii_whitespace());
        if name_ends && !body[..gt].ends_with('/') {
            let b = gt + body[gt..].find("</v>")?;
            return Some((a, gt + 1, b));
        }
        from = a + 2;
    }
    None
}

/// セルの `<c>`。`s` はモデルの書式番号を `styles` で書く番号に付け直したもの（0 なら書かない）。
fn render_cell(
    wb: &Workbook,
    styles: &StyleMap,
    sheet: u32,
    row: i32,
    col: i32,
) -> Result<String, SaveError> {
    let r = format!("{}{row}", col_name(col));
    let ws = wb
        .model
        .workbook
        .worksheet(sheet)
        .map_err(|_| SaveError::Broken("シートが無い"))?;
    let cell = ws.cell(row, col);
    let pos = (sheet, row, col);
    // セルの無い所は範囲の書式の長方形（セルを作るやり方で作られた空のセルと同じに書く）
    let (k, origin) = match (cell.as_deref(), wb.wide_at(sheet, row, col)) {
        (None, Some(w)) => (w.s, Some(wb.wide_origin(pos))),
        // モデルに無いセルは行・列の書式を引き継ぐ（`s` の無いセルを書くと、列の色や折り返しが抜ける）
        (c, _) => (
            c.map_or_else(|| ws.get_style(row, col), Cell::get_style),
            wb.open_cell_style(pos),
        ),
    };
    let s = match styles.out(k, origin) {
        0 => String::new(),
        s => format!(" s=\"{s}\""),
    };
    let value = |f: &str, ty: &str, v: &str| format!("<c r=\"{r}\"{s}{ty}>{f}{}</c>", v_elem(v));
    Ok(match cell.as_deref() {
        None | Some(Cell::EmptyCell { .. }) => format!("<c r=\"{r}\"{s}/>"),
        Some(Cell::NumberCell { v, .. }) => value("", "", &v.to_string()),
        Some(Cell::BooleanCell { v, .. }) => value("", " t=\"b\"", if *v { "1" } else { "0" }),
        Some(Cell::ErrorCell {
            ei: Error::CIRC, ..
        }) => value("", "", "0"),
        Some(Cell::ErrorCell { ei, .. }) => value("", " t=\"e\"", &ei.to_string()),
        Some(Cell::SharedString { si, .. }) => {
            let text = wb.model.workbook.shared_strings.get(*si as usize);
            let text = text.ok_or(SaveError::Broken("文字列の番号が不正"))?;
            let t = |x: &str| format!("<t xml:space=\"preserve\">{}</t>", esc(x));
            let is = match crate::text::inline_runs(text)[..] {
                [one] => t(one),
                ref runs => runs.iter().map(|x| format!("<r>{}</r>", t(x))).collect(),
            };
            format!("<c r=\"{r}\"{s} t=\"inlineStr\"><is>{is}</is></c>")
        }
        // 答えが1マスの式。IronCalc は名前などを含む式を動的配列（r は (1, 1)）にする。こぼれた式は
        // r が広いか、こぼれた先の SpillCell が下の `Some(_)` で断られる
        Some(c @ (Cell::CellFormula { v, .. } | Cell::ArrayFormula { v, r: (1, 1), .. }))
            if !is_spill_error(v) =>
        {
            let f = wb
                .formula_text(sheet, row, col, true)
                .ok_or(SaveError::Broken("数式を取れない"))?;
            let f = f.trim_start_matches('=');
            let cse = matches!(
                c,
                Cell::ArrayFormula {
                    kind: ArrayKind::Cse,
                    ..
                }
            ) || wb
                .cell_node(sheet, row, col)
                .is_some_and(|n| needs_array(n, true, false));
            // 配列として計算しないと Excel の答えが変わる式は、1マスの配列数式にする
            let attrs = match cse {
                true => format!(" t=\"array\" ref=\"{}{row}\"", col_name(col)),
                false => String::new(),
            };
            let f = format!("<f{attrs}>{}</f>", esc(f));
            match v {
                FormulaValue::Unevaluated => format!("<c r=\"{r}\"{s}>{f}</c>"),
                FormulaValue::Number(n) => value(&f, "", &n.to_string()),
                FormulaValue::Boolean(b) => value(&f, " t=\"b\"", if *b { "1" } else { "0" }),
                FormulaValue::Text(t) => value(&f, " t=\"str\"", t),
                // `#CIRC!` は Excel に無い値。値を書かなければ、開く側が計算する
                FormulaValue::Error {
                    ei: Error::CIRC, ..
                } => format!("<c r=\"{r}\"{s}>{f}</c>"),
                FormulaValue::Error { ei, .. } => value(&f, " t=\"e\"", &ei.to_string()),
            }
        }
        Some(_) => {
            return Err(SaveError::Unsupported("配列数式のセルは書き換えられない"));
        }
    })
}

pub(crate) fn is_spill_error(v: &FormulaValue) -> bool {
    matches!(v, FormulaValue::Error { ei, .. } if ei.to_string() == "#SPILL!")
}

/// Excel が普通の式（`<f>`）として読むと暗黙の共通部分（`@`）を取り、配列として計算した今の答えと
/// 変わりうるか。`single` は1つの値を求める所、`native` は CSE が無くても配列で計算する引数の中
/// （SUMPRODUCT・LOOKUP・INDEX の配列）。
// shortcut: OFFSET・INDIRECT が返す範囲は見ない。`SUM(INDIRECT("A1:A3")*2)` のような式が出たら足す
pub(crate) fn needs_array(node: &Node, single: bool, native: bool) -> bool {
    let at = single && !native;
    match node {
        Node::RangeKind {
            row1,
            column1,
            row2,
            column2,
            ..
        } => at && (row1, column1) != (row2, column2),
        Node::OpRangeKind { .. } => at,
        Node::DefinedNameKind(n) => at && n.2.contains(':'),
        Node::UnaryKind { right, .. } => needs_array(right, true, native),
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right, .. }
        | Node::CompareKind { left, right, .. } => {
            needs_array(left, true, native) || needs_array(right, true, native)
        }
        Node::FunctionKind { kind, args } => {
            // `Function` の型は IronCalc の外から名指しできないので、名前で見分ける
            let name = format!("{kind:?}");
            (0..args.len()).any(|i| {
                let native = match name.as_str() {
                    "Sumproduct" | "Lookup" => true,
                    "Index" => native || i == 0,
                    // SUMPRODUCT の中でも IF だけは CSE が要る
                    "If" => false,
                    _ => native,
                };
                // 引数が値を1つ求めるかは、IronCalc の読み込みが範囲に `@` を足すかで調べる
                let mut probe = node.clone();
                if let Node::FunctionKind { args, .. } = &mut probe {
                    args[i] = Node::RangeKind {
                        sheet_name: None,
                        sheet_index: 0,
                        absolute_row1: true,
                        absolute_column1: true,
                        row1: 1,
                        column1: 1,
                        absolute_row2: true,
                        absolute_column2: true,
                        row2: 2,
                        column2: 1,
                    };
                }
                add_implicit_intersection(&mut probe, false);
                let scalar = matches!(&probe, Node::FunctionKind { args, .. }
                    if matches!(args[i], Node::ImplicitIntersection { .. }));
                needs_array(&args[i], scalar, native)
            })
        }
        _ => false,
    }
}

/// 値を安全に書き換えられる数式セル。
struct FormulaXml<'a> {
    /// `<c` の位置と、`</c>` の位置。
    start: usize,
    end: usize,
    tag: &'a str,
    body: &'a str,
    row: i32,
    col: i32,
}

/// `pos` から後ろの、次の数式セル（`pos` を進める）。
fn next_formula<'a>(xml: &'a str, pos: &mut usize) -> Option<FormulaXml<'a>> {
    while let Some(start) = find_markup(xml, *pos, "<c ") {
        let tag_end = xml[start..].find('>').map(|j| start + j)?;
        if xml[..tag_end].ends_with('/') {
            *pos = tag_end;
            continue;
        }
        let end = find_markup(xml, tag_end, "</c>")?;
        *pos = end;
        let tag = &xml[start..=tag_end];
        // 値の中の `>` で切れたタグ（`"` が奇数）や `'` の属性は、t を正しく書き換えられないので触らない
        if tag.matches('"').count() % 2 == 1 || tag.contains('\'') {
            continue;
        }
        let body = &xml[tag_end + 1..end];
        // コメント・CDATA は生の `<v>`・`</v>` を含められ、文字列探しでは位置を誤る。古い値のまま残す
        let Some(r) = attr(tag, "r").filter(|_| {
            body.contains("<f") && !body.contains("<!--") && !body.contains("<![CDATA[")
        }) else {
            continue;
        };
        let row = r
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .parse::<i32>()
            .unwrap_or(0);
        return Some(FormulaXml {
            start,
            end,
            tag,
            body,
            row,
            col: col_index(r),
        });
    }
    None
}

/// セルの番地 → 保存値の（`t`, `<v>` の要素）。
type SavedValues = HashMap<(i32, i32), (String, String)>;

/// `cells`（昇順）の数式セルの、書き直す前の保存値。書式だけ直したセルの値を残すために使う。
fn saved_values(xml: &str, cells: &[(i32, i32)]) -> SavedValues {
    let mut out = HashMap::new();
    let mut pos = 0;
    while !cells.is_empty()
        && let Some(c) = next_formula(xml, &mut pos)
    {
        if cells.binary_search(&(c.row, c.col)).is_ok()
            && let Some((a, _, b)) = v_span(c.body)
        {
            let ty = attr(c.tag, "t").unwrap_or("").to_string();
            out.insert((c.row, c.col), (ty, c.body[a..b + 4].to_string()));
        }
    }
    out
}

/// 数式セルのうち、再計算で値が変わったものの `<v>` と `t` だけ書き換える（`<f>` など他の要素は元のまま）。
/// `keep` のセルは元の保存値を残す（書き直したセルは `saved` の値に戻す）。変わったものがあれば true。
fn refresh_formula_values(
    xml: &mut String,
    wb: &Workbook,
    sheet: u32,
    saved: &SavedValues,
    keep: impl Fn(i32, i32) -> bool,
) -> bool {
    // 式の無いシートはセルをたどらない
    if !xml.contains("<f") {
        return false;
    }
    let Ok(ws) = wb.model.workbook.worksheet(sheet) else {
        return false;
    };
    // 置き換えは新しい文字列に順に積む（その場で差し替えると、値の変わる式の数×シートの長さになる）
    let mut out = String::new();
    let mut copied = 0;
    let mut pos = 0;
    while let Some(cell) = next_formula(xml, &mut pos) {
        let FormulaXml { tag, body, .. } = cell;
        let (row, col) = (cell.row, cell.col);
        let span = v_span(body);
        let old_ty = attr(tag, "t").unwrap_or("");
        let (ty, value) = if let Some((ty, v)) = saved.get(&(row, col))
            && keep(row, col)
        {
            if ty == old_ty && span.is_some_and(|(a, _, b)| body[a..b + 4] == **v) {
                continue;
            }
            (ty.as_str(), v.clone())
        } else {
            // frozen は保存値の無い未対応の関数（Typed）も含む。計算できない式に `#NAME?` を書かない
            if wb.dirty.contains(&(sheet, row, col)) || wb.frozen.contains_key(&(sheet, row, col)) {
                continue;
            }
            let Some(Cell::CellFormula { v, .. } | Cell::ArrayFormula { v, r: (1, 1), .. }) =
                ws.cell(row, col).as_deref().cloned()
            else {
                continue;
            };
            let (ty, text) = match &v {
                FormulaValue::Unevaluated => continue,
                FormulaValue::Number(n) => ("", n.to_string()),
                FormulaValue::Boolean(b) => ("b", (if *b { "1" } else { "0" }).to_string()),
                FormulaValue::Text(t) => ("str", t.clone()),
                // 循環の式は値を消す（`#CIRC!` は Excel に無い）
                FormulaValue::Error {
                    ei: Error::CIRC, ..
                } => ("", String::new()),
                FormulaValue::Error { ei, .. } => ("e", ei.to_string()),
            };
            // 中身の無い `<v/>` は空文字（値が同じなら書き直さない）
            let old_v = span
                .map(|(_, a, b)| &body[a..b])
                .or_else(|| body.contains("<v/>").then_some(""));
            let circ = matches!(
                v,
                FormulaValue::Error {
                    ei: Error::CIRC,
                    ..
                }
            );
            if circ && old_v.is_none() {
                continue;
            }
            let same_num =
                |o: &str| ty.is_empty() && o.parse::<f64>().ok() == text.parse::<f64>().ok();
            if old_ty == ty
                && old_v.is_some_and(|o| o == esc(&crate::text::x_string(&text)) || same_num(o))
            {
                continue;
            }
            // 保存値の無い式には、いつも計算した値を書く
            let has_value = old_v.is_some_and(|o| !o.is_empty() || old_ty == "str");
            if has_value && keep(row, col) {
                continue;
            }
            (ty, if circ { String::new() } else { v_elem(&text) })
        };
        let mut new_tag = tag.to_string();
        if let Some(k) = new_tag.find(" t=\"") {
            let Some(e) = new_tag[k + 4..].find('"').map(|j| k + 4 + j) else {
                continue;
            };
            new_tag.replace_range(k..=e, "");
        }
        if !ty.is_empty() {
            new_tag.insert_str(new_tag.len() - 1, &format!(" t=\"{ty}\""));
        }
        let mut new_body = match span {
            Some((a, _, b)) => format!("{}{}", &body[..a], &body[b + 4..]),
            // openpyxl の空の `<v/>`。残すと `<v>` が2つになる
            None => body.replace("<v/>", "").replace("<v />", ""),
        };
        new_body.push_str(&value);
        out.push_str(&xml[copied..cell.start]);
        out.push_str(&new_tag);
        out.push_str(&new_body);
        copied = cell.end;
    }
    // 1つでも置き換えれば copied は 0 でない
    if copied == 0 {
        return false;
    }
    out.push_str(&xml[copied..]);
    *xml = out;
    true
}

/// `<sheetData>` の中の `cells`（(行, 列) の昇順）を、モデルの現在の値で置き換える（無ければ足す）。
/// 全体を1回なめて作り直す（1セルずつ頭から探すと、列全体の書式で数万セルのとき遅い）。
fn patch_cells(
    xml: &mut String,
    wb: &Workbook,
    styles: &StyleMap,
    sheet: u32,
    cells: &[(i32, i32)],
) -> Result<(), SaveError> {
    if cells.is_empty() {
        return Ok(());
    }
    let no_data = || SaveError::Broken("sheetData が無い");
    let sd = find_markup(xml, 0, "<sheetData").ok_or_else(no_data)?;
    let mut sd_tag_end = xml[sd..].find('>').map(|i| sd + i).ok_or_else(no_data)?;
    if xml[..sd_tag_end].ends_with('/') {
        xml.replace_range(sd..=sd_tag_end, "<sheetData></sheetData>");
        sd_tag_end = sd + "<sheetData".len();
    }
    // 閉じタグは開始タグの後から探す（前にあるコメント内の `</sheetData>` で範囲が逆になると panic する）
    // mutants: equivalent — `+ 1` を `- 1`・`* 1` にしても探し始めが `>` かその手前になるだけで、そこから `<row ` は始まらない
    let mut pos = sd_tag_end + 1;
    let sd_end = find_markup(xml, pos, "</sheetData>").ok_or_else(no_data)?;
    let bad = || SaveError::Broken("row の形が不正");
    let mut out = String::with_capacity(xml.len() + cells.len() * 32);
    out.push_str(&xml[..pos]);
    // 行ごとのまとまりを順に1回ずつ使う（添字を自分で進めないので、条件を誤っても行を足し続けない）
    let mut rows = cells.chunk_by(|a, b| a.0 == b.0).peekable();
    let new_row = |group: &[(i32, i32)]| -> Result<String, SaveError> {
        let row = group[0].0;
        let mut r = format!("<row r=\"{row}\">");
        for &(_, col) in group {
            r.push_str(&render_cell(wb, styles, sheet, row, col)?);
        }
        r.push_str("</row>");
        Ok(r)
    };
    // mutants: equivalent — sd_end は `</sheetData>` の位置で、そこから `<row ` は始まらない
    while let Some(start) = find_markup(xml, pos, "<row ").filter(|&s| s < sd_end) {
        let tag_end = start + xml[start..].find('>').ok_or_else(bad)?;
        let tag = &xml[start..=tag_end];
        let rn: i32 = attr(tag, "r")
            .and_then(|v| v.parse().ok())
            .ok_or_else(bad)?;
        let selfclosed = tag.ends_with("/>");
        let row_end = if selfclosed {
            tag_end + 1
        } else {
            find_markup(xml, tag_end, "</row>")
                // mutants: equivalent — sd_end は `</sheetData>` の位置で、そこから `</row>` は始まらない
                .filter(|&e| e < sd_end)
                .ok_or_else(bad)?
                + 6
        };
        out.push_str(&xml[pos..start]);
        while let Some(group) = rows.next_if(|g| g[0].0 < rn) {
            out.push_str(&new_row(group)?);
        }
        if let Some(group) = rows.next_if(|g| g[0].0 == rn) {
            let mut r = if selfclosed {
                format!("{}></row>", tag.trim_end_matches("/>"))
            } else {
                xml[start..row_end].to_string()
            };
            for &(_, col) in group {
                patch_in_row(&mut r, wb, styles, sheet, rn, col)?;
            }
            out.push_str(&r);
        } else {
            out.push_str(&xml[start..row_end]);
        }
        pos = row_end;
    }
    out.push_str(&xml[pos..sd_end]);
    for group in rows {
        out.push_str(&new_row(group)?);
    }
    out.push_str(&xml[sd_end..]);
    *xml = out;
    Ok(())
}

/// `from` から `pat`（`<` で始まる）を探す。コメント・CDATA・処理命令の中は飛ばす（中の `<sheetData` などを
/// 本物と誤らない）。`<` を1回ずつ見る（呼ぶたびに検索器を作ると、セルの数だけ呼ぶ保存が遅い）。
pub(crate) fn find_markup(xml: &str, from: usize, pat: &str) -> Option<usize> {
    const SKIP: [(&str, &str); 3] = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")];
    let mut pos = from;
    loop {
        let i = pos + xml.get(pos..)?.find('<')?;
        let rest = &xml.as_bytes()[i..];
        if rest.starts_with(pat.as_bytes()) {
            return Some(i);
        }
        pos = match SKIP.iter().find(|s| rest.starts_with(s.0.as_bytes())) {
            Some(&(open, close)) => {
                let body = i + open.len();
                body + xml[body..].find(close)? + close.len()
            }
            None => i + 1,
        };
    }
}

/// 1行の `<row …>…</row>` の中でセルを置き換える・足す。
fn patch_in_row(
    xml: &mut String,
    wb: &Workbook,
    styles: &StyleMap,
    sheet: u32,
    row: i32,
    col: i32,
) -> Result<(), SaveError> {
    let bad = || SaveError::Broken("c の形が不正");
    // mutants: equivalent — 探し始めを `>` やその1つ前にしても、そこから `<c ` は始まらない
    let mut pos = xml.find('>').ok_or_else(bad)? + 1;
    let to = xml.len().checked_sub(6).ok_or_else(bad)?;
    // mutants: equivalent — to は行の末尾の `</row>` の位置で、そこから `<c ` は始まらない
    while let Some(start) = find_markup(xml, pos, "<c ").filter(|&s| s < to) {
        let tag_end = start + xml[start..].find('>').ok_or_else(bad)?;
        let tag = &xml[start..=tag_end];
        let c = col_index(attr(tag, "r").ok_or_else(bad)?);
        if c > col {
            let cell = render_cell(wb, styles, sheet, row, col)?;
            xml.insert_str(start, &cell);
            return Ok(());
        }
        let end = if tag.ends_with("/>") {
            tag_end + 1
        } else {
            find_markup(xml, tag_end, "</c>")
                // mutants: equivalent — to は行の末尾の `</row>` の位置で、そこから `</c>` は始まらない
                .filter(|&e| e < to)
                .ok_or_else(bad)?
                + 4
        };
        if c == col {
            let cell = render_cell(wb, styles, sheet, row, col)?;
            xml.replace_range(start..end, &cell);
            return Ok(());
        }
        pos = end;
    }
    let cell = render_cell(wb, styles, sheet, row, col)?;
    xml.insert_str(to, &cell);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(inputs: &[(i32, i32, &str)]) -> Workbook {
        let mut wb = crate::tests::blank();
        for &(r, c, t) in inputs {
            wb.set_input(0, r, c, t).unwrap();
        }
        wb.dirty.clear();
        wb
    }

    fn refresh(xml: &mut String, wb: &Workbook) -> bool {
        refresh_formula_values(xml, wb, 0, &HashMap::new(), |_, _| false)
    }

    #[test]
    fn patch_cell_inserts_and_replaces_in_order() {
        let wb = book(&[
            (1, 2, "2"),
            (1, 3, "3"),
            (1, 5, "7"),
            (2, 1, "5"),
            (3, 1, "6"),
            (5, 1, "8"),
        ]);
        let mut xml = concat!(
            r#"<sheetData> <row r="1"> <c r="A1"><v>1</v></c> <c r="B1" s="1"/> "#,
            r#"<c r="D1"><v>4</v></c></row> <row r="2"/> <row r="4"><c r="A4"><v>9</v></c></row></sheetData>"#
        )
        .to_string();
        let cells = [(1, 2), (1, 3), (1, 5), (2, 1), (3, 1), (5, 1)];
        patch_cells(&mut xml, &wb, &StyleMap::default(), 0, &cells).unwrap();
        assert_eq!(
            xml,
            concat!(
                r#"<sheetData> <row r="1"> <c r="A1"><v>1</v></c> <c r="B1"><v>2</v></c> "#,
                r#"<c r="C1"><v>3</v></c><c r="D1"><v>4</v></c><c r="E1"><v>7</v></c></row> "#,
                r#"<row r="2"><c r="A2"><v>5</v></c></row> <row r="3"><c r="A3"><v>6</v></c></row>"#,
                r#"<row r="4"><c r="A4"><v>9</v></c></row><row r="5"><c r="A5"><v>8</v></c></row></sheetData>"#
            )
        );
    }

    #[test]
    fn patch_cell_opens_empty_sheet_data() {
        let wb = book(&[(1, 1, "1")]);
        let mut xml = "<worksheet><sheetData/></worksheet>".to_string();
        patch_cells(&mut xml, &wb, &StyleMap::default(), 0, &[(1, 1)]).unwrap();
        assert_eq!(
            xml,
            r#"<worksheet><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData></worksheet>"#
        );
        // `<sheetData/>` が先頭（位置 0）でも、開き直した開始タグの終わりを指す
        let mut xml = "<sheetData/>".to_string();
        patch_cells(&mut xml, &wb, &StyleMap::default(), 0, &[(1, 1)]).unwrap();
        assert_eq!(
            xml,
            r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>"#
        );
    }

    /// SH-M5-1m-f: 書き換えるセルの無い空要素の行はそのまま残す。
    #[test]
    fn patch_cell_keeps_untouched_empty_rows() {
        let wb = book(&[(2, 1, "5")]);
        let mut xml = r#"<sheetData><row r="1"/><row r="2"/></sheetData>"#.to_string();
        patch_cells(&mut xml, &wb, &StyleMap::default(), 0, &[(2, 1)]).unwrap();
        assert_eq!(
            xml,
            r#"<sheetData><row r="1"/><row r="2"><c r="A2"><v>5</v></c></row></sheetData>"#
        );
    }

    /// SH-M5-1m-f: コメントの中の一致は飛ばし、閉じの後から探し直す。
    #[test]
    fn find_markup_resumes_after_comment() {
        assert_eq!(find_markup("<!--<x>-->a<x>", 0, "<x"), Some(11));
    }

    #[test]
    fn refresh_leaves_up_to_date_values_alone() {
        let wb = book(&[(1, 1, "2"), (1, 2, "=\"x\"&A1"), (1, 3, "=A1+1")]);
        let orig = concat!(
            r#"<sheetData><row r="1"><c r="A1"><v>2</v></c>"#,
            r#"<c r="B1" t="str"><f>"x"&amp;A1</f><v>x2</v></c>"#,
            r#"<c r="C1"><f>A1+1</f><v>3.0</v></c></row></sheetData>"#
        );
        let mut xml = orig.to_string();
        assert!(!refresh(&mut xml, &wb));
        assert_eq!(xml, orig);
    }

    #[test]
    fn refresh_rewrites_stale_value_and_type() {
        let wb = book(&[(1, 1, "=1+2")]);
        let mut xml =
            r#"<sheetData><row r="1"><c r="A1" t="str"><f>1+2</f><v>old</v></c><c r="B1" t="str"><f>1+2</f><v>old</v></c></row></sheetData>"#
                .to_string();
        assert!(refresh(&mut xml, &wb));
        assert_eq!(
            xml,
            r#"<sheetData><row r="1"><c r="A1"><f>1+2</f><v>3</v></c><c r="B1" t="str"><f>1+2</f><v>old</v></c></row></sheetData>"#
        );
    }

    #[test]
    fn refresh_rewrites_several_and_keeps_between() {
        let wb = book(&[(1, 1, "=1+2"), (1, 3, "=2+3")]);
        let mut xml = concat!(
            r#"<a><c r="A1"><f>1+2</f><v>old</v></c><x/>"#,
            r#"<c r="C1"><f>2+3</f></c><y/></a>"#
        )
        .to_string();
        assert!(refresh(&mut xml, &wb));
        assert_eq!(
            xml,
            concat!(
                r#"<a><c r="A1"><f>1+2</f><v>3</v></c><x/>"#,
                r#"<c r="C1"><f>2+3</f><v>5</v></c><y/></a>"#
            )
        );
    }

    #[test]
    fn refresh_skips_cells_with_comment_or_cdata() {
        // コメント・CDATA は生の `</v>` を含められる。古い値でも触らない（壊すより残す）
        let wb = book(&[(1, 1, "=1+2"), (1, 2, "=1+2")]);
        let orig = concat!(
            r#"<sheetData><row r="1"><c r="A1"><!-- </v> --><f>1+2</f><v>1</v></c>"#,
            r#"<c r="B1"><f><![CDATA[1+2</v>]]></f><v>1</v></c></row></sheetData>"#
        );
        let mut xml = orig.to_string();
        assert!(!refresh(&mut xml, &wb));
        assert_eq!(xml, orig);
    }

    #[test]
    fn refresh_handles_empty_and_odd_type_attribute() {
        let wb = book(&[(1, 1, "=1+2")]);
        let mut xml = r#"<c r="A1" t="" s="1"><f>1+2</f><v>old</v></c>"#.to_string();
        assert!(refresh(&mut xml, &wb));
        assert_eq!(xml, r#"<c r="A1" s="1"><f>1+2</f><v>3</v></c>"#);
        let mut xml = r#"<c r="A1" t=""><f>1+2</f><v>old</v></c>"#.to_string();
        assert!(refresh(&mut xml, &wb));
        assert_eq!(xml, r#"<c r="A1"><f>1+2</f><v>3</v></c>"#);
        // 属性値の中の `>` で開きタグの終わりを見誤る形は触らない（panic しない）
        // `'` の属性も触らない（t を見つけられず古い型が残る）
        for orig in [
            r#"<c r="A1" t=">x"><f>1+2</f><v>old</v></c>"#,
            r#"<c r="A1" s=">" t="str"><f>1+2</f><v>old</v></c>"#,
            r#"<c r="A1" t='str'><f>1+2</f><v>old</v></c>"#,
        ] {
            let mut xml = orig.to_string();
            assert!(!refresh(&mut xml, &wb));
            assert_eq!(xml, orig);
        }
    }

    #[test]
    fn refresh_skips_cells_inside_comments() {
        let wb = book(&[(1, 1, "=1+2")]);
        let mut xml =
            r#"<!-- <c r="A1" t="str"><f>1+2</f><v>old</v></c> --><c r="A1" t="str"><f>1+2</f><v>old</v></c>"#
                .to_string();
        assert!(refresh(&mut xml, &wb));
        assert_eq!(
            xml,
            r#"<!-- <c r="A1" t="str"><f>1+2</f><v>old</v></c> --><c r="A1"><f>1+2</f><v>3</v></c>"#
        );
    }

    #[test]
    fn broken_book_is_not_saved() {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/style_basic.xlsx"
        );
        let orig = std::fs::read(p).unwrap();
        let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
        assert!(save_xlsx_preserving(&orig, &wb).is_ok());
        assert!(save_xlsx_new(&wb).is_ok());
        wb.mark_broken();
        for r in [save_xlsx_preserving(&orig, &wb), save_xlsx_new(&wb)] {
            match r {
                Err(SaveError::Unsupported(m)) => assert_eq!(m, crate::CALC_BROKEN_MSG),
                other => panic!("断らない: {:?}", other.map(|v| v.len())),
            }
        }
    }

    /// SH-M5-1m-n: 書くセルも変わる結合も無い列の書式だけでも、シートを書き戻す。
    #[test]
    fn empty_column_format_alone_is_saved() {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/style_basic.xlsx"
        );
        let orig = std::fs::read(p).unwrap();
        let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
        wb.apply(crate::Edit::SetFormat {
            sheet: 0,
            range: (1, 26, 1_048_576, 26),
            change: crate::FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        })
        .unwrap();
        assert!(wb.dirty.is_empty() && wb.wide_sheets().is_empty());
        assert_eq!(wb.format_changed_sheets(), vec![0]);
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let back = crate::open_xlsx_bytes(&saved).unwrap();
        assert!(back.cell_style(0, 500, 25).bold);
    }

    /// SH-M5-1m-q: 空のセルの結合だけ（書くセルが無い）でも、シートを書き戻す。
    #[test]
    fn empty_merge_alone_is_saved() {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/style_basic.xlsx"
        );
        let orig = std::fs::read(p).unwrap();
        let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
        wb.apply(crate::Edit::Merge {
            sheet: 0,
            range: (10, 26, 11, 27),
        })
        .unwrap();
        assert!(wb.dirty.is_empty() && wb.wide_sheets().is_empty());
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let pkg = open_package_bytes(saved, &Limits::default()).unwrap();
        let path = sheet_paths(&pkg).unwrap().remove(0);
        let xml = String::from_utf8(pkg.read_xml_part(&path).unwrap()).unwrap();
        assert!(xml.contains(r#"<mergeCell ref="Z10:AA11"/>"#), "{xml}");
    }

    /// SH-M5-1m-n: 自分で閉じた `<f …/>` は式の開きではない（次の `</f>` まで読むと XML が壊れる）。
    #[test]
    fn fix_new_formulas_skips_self_closed_f() {
        let wb = book(&[(2, 1, "=AGGREGATE(9,0,B1)")]);
        let out =
            ironcalc::export::save_xlsx_to_writer(&wb.model, std::io::Cursor::new(Vec::new()))
                .unwrap()
                .into_inner();
        let pkg = open_package_bytes(out, &Limits::default()).unwrap();
        let path = sheet_paths(&pkg).unwrap().remove(0);
        let xml = String::from_utf8(pkg.read_xml_part(&path).unwrap()).unwrap();
        let row = r#"<row r="1"><c r="A1"><f t="shared" si="0"/><v>1</v></c></row>"#;
        let edited = xml.replacen("<sheetData>", &format!("<sheetData>{row}"), 1);
        assert_ne!(edited, xml);
        let mut changes = PartChanges::new();
        changes.insert(path.clone(), edited.into_bytes());
        let input = save_with_parts_to_vec(&pkg, &changes, &[]).unwrap();
        let fixed = fix_new_formulas(&wb, input).unwrap();
        let pkg = open_package_bytes(fixed, &Limits::default()).unwrap();
        let xml = String::from_utf8(pkg.read_xml_part(&path).unwrap()).unwrap();
        assert!(xml.contains(row), "{xml}");
        assert!(xml.contains(">_xlfn.AGGREGATE(9,0,B1)</f>"), "{xml}");
        assert!(!xml.contains("&lt;"), "{xml}");
    }

    #[test]
    fn non_shared_formula_with_si_is_not_a_follower() {
        let xml = concat!(
            r#"<c r="A1"><f t="shared" ref="A1:A3" si="0">1</f></c>"#,
            r#"<c r="A2"><f t="shared" si="0"/></c><c r="A3"><f si="0"/></c>"#
        );
        let mut cells = vec![(1, 1)];
        add_shared_followers(xml, &mut cells);
        assert_eq!(cells, [(1, 1), (2, 1)]);
    }

    #[test]
    fn v_span_finds_only_a_v_with_content() {
        assert_eq!(v_span("<vx>1</vx><v>2</v>"), Some((10, 13, 14)));
        assert_eq!(v_span("<v /><v>2</v>"), Some((5, 8, 9)));
    }

    #[test]
    fn new_refusal_on_margins_or_either_page_break() {
        let changes: [fn(&mut crate::PrintSetupInfo); 3] = [
            |p| p.margins_in[0] += 0.5,
            |p| p.row_breaks.push(3),
            |p| p.col_breaks.push(3),
        ];
        for change in changes {
            let mut wb = book(&[]);
            assert_eq!(new_refusal(&wb), None);
            let mut p = crate::PrintSetupInfo::default();
            change(&mut p);
            wb.prints = vec![p];
            assert!(new_refusal(&wb).is_some_and(|m| m.starts_with("余白・改ページ")));
        }
    }

    /// 元の値を残すマスは、型と値が同じなら書き直さず（属性の順も変えない）、型だけ違えば戻す。
    #[test]
    fn refresh_restores_kept_values_only_when_they_differ() {
        let wb = book(&[(1, 1, "=1+2")]);
        let saved = SavedValues::from([((1, 1), ("str".into(), "<v>x</v>".into()))]);
        let run = |orig: &str| {
            let mut xml = orig.to_string();
            refresh_formula_values(&mut xml, &wb, 0, &saved, |_, _| true);
            xml
        };
        let same = r#"<c r="A1" t="str" s="1"><f>1+2</f><v>x</v></c>"#;
        assert_eq!(run(same), same);
        assert_eq!(
            run(r#"<c r="A1" s="1"><f>1+2</f><v>x</v></c>"#),
            r#"<c r="A1" s="1" t="str"><f>1+2</f><v>x</v></c>"#
        );
    }

    /// 空の `<v></v>` は、文字列型なら保存値の空文字、型が無ければ保存値なし。
    #[test]
    fn refresh_empty_value_is_a_value_only_for_strings() {
        let wb = book(&[(1, 1, "=1+2")]);
        let run = |orig: &str| {
            let mut xml = orig.to_string();
            refresh_formula_values(&mut xml, &wb, 0, &HashMap::new(), |_, _| true);
            xml
        };
        let empty = r#"<c r="A1" t="str"><f>1+2</f><v></v></c>"#;
        assert_eq!(run(empty), empty);
        assert_eq!(
            run(r#"<c r="A1"><f>1+2</f><v></v></c>"#),
            r#"<c r="A1"><f>1+2</f><v>3</v></c>"#
        );
    }

    #[test]
    fn column_names_roundtrip() {
        for (n, s) in [(1, "A"), (26, "Z"), (27, "AA"), (702, "ZZ"), (703, "AAA")] {
            assert_eq!(col_name(n), s);
            assert_eq!(col_index(s), n);
        }
        // i32 に入る最後（FXSHRXW = 2^31-1）と1つ超え・もっと長い列は止まる（panic しない）
        assert_eq!(col_index("FXSHRXW1"), i32::MAX);
        assert_eq!(col_index("FXSHRXV"), i32::MAX - 1);
        assert_eq!(col_index("FXSHRXX"), i32::MAX);
        assert_eq!(col_index(&"Z".repeat(40)), i32::MAX);
    }
}
