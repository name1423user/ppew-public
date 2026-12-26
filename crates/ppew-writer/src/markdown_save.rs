//! .md・.txt で保存する前の確認（WR-M4-6b、SPEC:127・150）。GPUI なし。
//! その形式にできない書式（`ppew_wml::save_text` の `markdown_losses`・`text_losses`）があるとき、「消えます（〇〇）」と聞く。
//! 同じ一覧を一度「保存する」と答えたら、同じ内容のあいだは聞かない（自動保存も止まらない）。

use std::path::Path;

use ppew_wml::formats::Format;
use ppew_wml::model::Document;
use ppew_wml::save_text::{markdown_losses, text_losses};

/// 保存先が .md・.txt で、まだ了承されていない失う書式があれば、その一覧。
pub fn needs_confirm(
    path: Option<&Path>,
    doc: &Document,
    confirmed: &[String],
) -> Option<Vec<String>> {
    let losses = match Format::from_extension(path?.extension()?.to_str()?)? {
        Format::Md => markdown_losses(doc),
        Format::Txt => text_losses(doc),
        _ => return None,
    };
    (!losses.is_empty() && losses != confirmed).then_some(losses)
}

pub fn message(losses: &[String]) -> String {
    format!("この形式にできない書式は消えます（{}）", losses.join("、"))
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod markdown_save {
    use super::*;
    use ppew_wml::model::{Comment, Document};

    fn with_comment() -> Document {
        let mut d = Document::new_blank();
        d.comments.push(Comment::default());
        d
    }

    #[test]
    fn asks_only_for_md_with_losses() {
        let d = with_comment();
        let md = Path::new("a.MD");
        assert_eq!(
            needs_confirm(Some(md), &d, &[]),
            Some(vec!["コメント".to_string()])
        );
        assert_eq!(needs_confirm(Some(Path::new("a.docx")), &d, &[]), None);
        assert_eq!(needs_confirm(None, &d, &[]), None);
        assert_eq!(needs_confirm(Some(md), &Document::new_blank(), &[]), None);
    }

    #[test]
    fn txt_is_asked_about_formatting_tables_and_images() {
        use ppew_wml::model::{Block, Paragraph, Run, Table};
        let txt = Path::new("a.TXT");
        assert_eq!(needs_confirm(Some(txt), &Document::new_blank(), &[]), None);
        let mut d = Document::new_blank();
        d.body = vec![
            Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: "a".into(),
                    bold: true,
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            }),
            Block::Table(Table::default()),
        ];
        d.comments.push(Default::default());
        let l = needs_confirm(Some(txt), &d, &[]).unwrap_or_default();
        for want in ["文字の書式", "表", "コメント"] {
            assert!(l.iter().any(|x| x == want), "{want}: {l:?}");
        }
    }

    #[test]
    fn markdown_extension_is_asked_too() {
        let p = Path::new("a.Markdown");
        assert!(needs_confirm(Some(p), &with_comment(), &[]).is_some());
    }

    #[test]
    fn confirmed_list_is_not_asked_again_but_new_loss_is() {
        let mut d = with_comment();
        let md = Path::new("a.md");
        let ok = vec!["コメント".to_string()];
        assert_eq!(needs_confirm(Some(md), &d, &ok), None);
        d.sections[0].landscape = true;
        assert!(needs_confirm(Some(md), &d, &ok).is_some());
    }

    #[test]
    fn message_lists_losses() {
        assert_eq!(
            message(&["画像".into(), "コメント".into()]),
            "この形式にできない書式は消えます（画像、コメント）"
        );
    }
}
