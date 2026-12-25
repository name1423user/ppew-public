//! 開いた文書についての知らせ（無いフォント・ずれる可能性・外部の参照。WR-M2-8b・8c）。
use crate::model::*;
use ppew_core::layout::FontSystem;

/// 端末に無く、代わりを使うフォント（元の名前, 代わりの名前）。
pub fn missing_fonts(doc: &Document, fonts: &mut FontSystem) -> Vec<(String, String)> {
    for f in &doc.fonts {
        fonts.resolve_family(f);
    }
    doc.fonts
        .iter()
        .filter_map(|f| Some((f.clone(), fonts.substitutions().get(f)?.clone())))
        .filter(|(name, used)| !ppew_core::layout::same_metrics(name, used))
        .collect()
}

/// ページ割りが Word とずれる可能性のある機能。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutRisk {
    FloatingImage,
    MultiColumn,
    Footnotes,
    Fields,
    /// 先頭ページ別・奇数偶数別のヘッダーフッター。
    HeaderFooterVariants,
}

pub fn layout_risks(doc: &Document) -> Vec<LayoutRisk> {
    let mut v = vec![];
    let mut add = |c: bool, r| {
        if c {
            v.push(r)
        }
    };
    add(
        doc.images
            .iter()
            .any(|i| i.placement == ImagePlacement::Floating),
        LayoutRisk::FloatingImage,
    );
    add(
        doc.sections.iter().any(|s| s.columns > 1),
        LayoutRisk::MultiColumn,
    );
    add(!doc.footnotes.is_empty(), LayoutRisk::Footnotes);
    add(
        doc.sections.iter().any(|s| s.title_pg) || doc.even_odd_headers,
        LayoutRisk::HeaderFooterVariants,
    );
    let mut has_field = false;
    let with_field =
        |p: &Paragraph| !p.fields.is_empty() || p.runs.iter().any(|r| r.new_field.is_some());
    for_each_para(&doc.body, &mut |p| has_field |= with_field(p));
    for h in &doc.headers_footers {
        for_each_para(&h.blocks, &mut |p| has_field |= with_field(p));
    }
    add(has_field, LayoutRisk::Fields);
    v
}

fn for_each_para(blocks: &[Block], f: &mut impl FnMut(&Paragraph)) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => f(p),
            Block::Table(t) => t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .for_each(|c| for_each_para(c, f)),
            Block::Other(_) => {}
        }
    }
}

/// 外部の参照の一覧（rels とフィールド）。どれも読まない。読むのは利用者が確認した後で、
/// `ExternalRef::open_target(true)` の戻り値を使う。
pub fn external_refs(doc: &Document) -> Vec<ExternalRef> {
    let mut v = doc.external_rels.clone();
    let mut grab = |p: &Paragraph| {
        for f in &p.fields {
            let mut it = f.instr.split_whitespace();
            let name = it.next().map(str::to_ascii_uppercase);
            if matches!(
                name.as_deref(),
                Some("INCLUDETEXT" | "INCLUDEPICTURE" | "LINK" | "IMPORT" | "DDE" | "DDEAUTO")
            ) {
                v.push(ExternalRef {
                    kind: ExternalKind::Field,
                    target: it.next().unwrap_or_default().trim_matches('"').into(),
                });
            }
        }
    };
    for_each_para(&doc.body, &mut grab);
    for h in &doc.headers_footers {
        for_each_para(&h.blocks, &mut grab);
    }
    v
}
