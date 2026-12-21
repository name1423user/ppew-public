//! 通知バーの中身（WR-M2-8d。SPEC 5章。ウィンドウなし）。
//! 無いフォント・ページ割りがずれる可能性・外部の参照を、文書を開いたときに一度だけ数える。
//! 外部の参照は読まない。「読み込む」を押したときだけ `ExternalRef::open_target(true)` を使う（AC-028）。

use ppew_core::layout::FontSystem;
use ppew_wml::model::Document;
use ppew_wml::model::ExternalRef;
use ppew_wml::report::{LayoutRisk, external_refs, layout_risks, missing_fonts};

pub const READ_EXTERNAL: &str = "確認して読み込む";

#[derive(Debug, Default)]
pub struct Notices {
    pub fonts: Vec<(String, String)>,
    pub risks: Vec<LayoutRisk>,
    pub external: Vec<ExternalRef>,
    /// 利用者が外部の参照を読むことを確認したか（確認前は読まない）。
    confirmed: bool,
}

impl Notices {
    pub fn for_document(doc: &Document, fonts: &mut FontSystem) -> Self {
        Self {
            fonts: missing_fonts(doc, fonts),
            risks: layout_risks(doc),
            external: external_refs(doc),
            confirmed: false,
        }
    }

    pub fn confirm_external(&mut self) {
        self.confirmed = true;
    }

    /// 確認後にだけ、読んでよい参照先を返す。確認前は空（読み取り0件）。
    pub fn readable_targets(&self) -> Vec<&str> {
        self.external
            .iter()
            .filter_map(|r| r.open_target(self.confirmed))
            .collect()
    }

    /// バーに出す文（出さないものは入れない）。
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
        if !self.external.is_empty() && !self.confirmed {
            v.push(format!(
                "外部の参照が {} 件あります。確認するまで読み込みません",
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
mod notices {
    use super::*;
    use ppew_wml::model::ExternalKind;

    #[test]
    fn blank_document_has_no_notice() {
        let n = Notices::for_document(&Document::new_blank(), &mut FontSystem::new());
        assert!(n.risks.is_empty() && n.external.is_empty());
        assert!(n.lines().iter().all(|l| !l.contains("参照")));
    }

    #[test]
    fn external_refs_are_not_read_before_confirmation() {
        let mut d = Document::new_blank();
        d.external_rels.push(ExternalRef {
            kind: ExternalKind::Image,
            target: "https://example.com/a.png".into(),
        });
        let mut n = Notices::for_document(&d, &mut FontSystem::new());
        assert!(n.readable_targets().is_empty());
        assert!(n.lines().iter().any(|l| l.contains("1 件")));
        n.confirm_external();
        assert_eq!(n.readable_targets(), ["https://example.com/a.png"]);
        assert!(n.lines().iter().all(|l| !l.contains("参照")));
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
