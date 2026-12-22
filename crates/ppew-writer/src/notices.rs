//! 通知バーの中身（WR-M2-8d。SPEC 5章。ウィンドウなし）。
//! 無いフォント・ページ割りがずれる可能性・外部の参照を、文書を開いたときに一度だけ数える。
//! 外部の参照は読まない（AC-028）。読み込みは未実装なので、読み込むボタンも出さない。

use ppew_core::layout::FontSystem;
use ppew_wml::model::Document;
use ppew_wml::model::ExternalRef;
use ppew_wml::report::{LayoutRisk, external_refs, layout_risks, missing_fonts};

#[derive(Debug, Default)]
pub struct Notices {
    pub fonts: Vec<(String, String)>,
    pub risks: Vec<LayoutRisk>,
    pub external: Vec<ExternalRef>,
}

impl Notices {
    pub fn for_document(doc: &Document, fonts: &mut FontSystem) -> Self {
        Self {
            fonts: missing_fonts(doc, fonts),
            risks: layout_risks(doc),
            external: external_refs(doc),
        }
    }

    /// 通知の帯の短い1文（全文は `lines`）。
    pub fn summary(&self) -> Option<String> {
        let mut v = vec![];
        if !self.fonts.is_empty() {
            v.push("無いフォントを代わりの字で表示".to_string());
        }
        if !self.risks.is_empty() {
            v.push("Word とページ割りがずれることがあります".to_string());
        }
        if !self.external.is_empty() {
            v.push(format!(
                "外部の参照 {} 件は読み込みません",
                self.external.len()
            ));
        }
        (!v.is_empty()).then(|| v.join("・"))
    }

    /// 「詳しく」に出す全文（出さないものは入れない）。
    pub fn lines(&self) -> Vec<String> {
        let mut v = vec![];
        if !self.fonts.is_empty() {
            let names: Vec<_> = self.fonts.iter().map(|(a, _)| a.as_str()).collect();
            v.push(format!(
                "この端末に無いフォントは似たフォントで表示しています（{}）",
                names.join("、")
            ));
        }
        if !self.risks.is_empty() {
            let names: Vec<_> = self.risks.iter().map(|r| risk_name(*r)).collect();
            v.push(format!(
                "この文書には Word とページ割りがずれる可能性のある機能があります（{}）",
                names.join("、")
            ));
        }
        if !self.external.is_empty() {
            v.push(format!(
                "外部の参照が {} 件あります。読み込みません",
                self.external.len()
            ));
        }
        v
    }
}

fn risk_name(r: LayoutRisk) -> &'static str {
    match r {
        LayoutRisk::FloatingImage => "浮動する画像",
        LayoutRisk::MultiColumn => "段組み",
        LayoutRisk::Footnotes => "脚注",
        LayoutRisk::Fields => "フィールド",
        LayoutRisk::HeaderFooterVariants => "先頭ページ別・奇数偶数別のヘッダーフッター",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_wml::model::ExternalKind;

    #[test]
    fn blank_document_has_no_notice() {
        let n = Notices::for_document(&Document::new_blank(), &mut FontSystem::new());
        assert!(n.risks.is_empty() && n.external.is_empty());
        assert!(n.lines().iter().all(|l| !l.contains("参照")));
    }

    #[test]
    fn external_refs_are_only_counted() {
        let mut d = Document::new_blank();
        d.external_rels.push(ExternalRef {
            kind: ExternalKind::Image,
            target: "https://example.com/a.png".into(),
        });
        let n = Notices::for_document(&d, &mut FontSystem::new());
        assert!(n.lines().iter().any(|l| l.contains("1 件")));
        assert!(n.summary().is_some_and(|s| s.contains("1 件")));
    }

    #[test]
    fn lists_risks_and_missing_fonts() {
        let mut d = Document::new_blank();
        d.fonts.insert("存在しないフォント XYZ".into());
        d.even_odd_headers = true;
        let n = Notices::for_document(&d, &mut FontSystem::new());
        let t = n.lines().join("\n");
        assert!(t.contains("ヘッダーフッター"), "{t}");
        assert!(t.contains("存在しないフォント XYZ"), "{t}");
    }
}
