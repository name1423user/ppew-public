use super::*;
use ppew_pdfcore::attachments::AttachmentSource;
use std::path::PathBuf;

fn att(name: &str, size: Option<u64>, mime: Option<&str>) -> Attachment {
    Attachment {
        name: name.into(),
        source: AttachmentSource::Embedded,
        description: None,
        mime: mime.map(str::to_owned),
        size,
    }
}

#[test]
fn attachments_ui_rows() {
    assert_eq!(
        row_label(&att("a.txt", Some(1536), Some("text/plain"))),
        "a.txt  1.5 KB  text/plain"
    );
    assert_eq!(
        row_label(&att("B.PDF", None, None)),
        "B.PDF  サイズ不明  pdf"
    );
    assert_eq!(row_label(&att("x", Some(0), None)), "x  0 B  種類不明");
    assert_eq!(human_size(1023), "1023 B");
    assert_eq!(human_size(1024), "1.0 KB");
    assert_eq!(human_size(1024 * 1024), "1.0 MB");
}

#[test]
fn attachments_ui_row_drops_direction_controls() {
    assert_eq!(
        row_label(&att("a\u{202E}fdp.exe\n", None, Some("x/\u{2066}y"))),
        "afdp.exe  サイズ不明  x/y"
    );
}

#[test]
fn attachments_ui_empty_and_error_notice() {
    assert_eq!(list_notice(&Ok(vec![])), Some(NONE_TEXT));
    assert_eq!(list_notice(&Ok(vec![att("a", None, None)])), None);
    assert_eq!(
        list_notice(&Err(ppew_pdfcore::load::OpenError::Invalid)),
        Some(INVALID_TEXT)
    );
}

#[test]
fn attachments_ui_suggested_name_is_safe() {
    assert_eq!(
        suggested_name(&att("../../etc/passwd", None, None)),
        "passwd"
    );
    assert_eq!(suggested_name(&att("..", None, None)), "attachment");
}

#[test]
fn attachments_ui_overwrite_state_machine() {
    let p = PathBuf::from("/x/a.txt");
    assert_eq!(
        after_pick(2, p.clone(), true),
        SaveStep::Ask(SaveState::AskOverwrite {
            index: 2,
            path: p.clone()
        })
    );
    assert_eq!(
        after_pick(2, p.clone(), false),
        SaveStep::Write {
            index: 2,
            path: p,
            overwrite: false
        }
    );
}

#[test]
fn attachments_ui_write_never_overwrites_without_consent() {
    let dir = std::env::temp_dir().join(format!("ppew-att-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("a.bin");
    write_file(&f, b"one", false).unwrap();
    assert!(write_file(&f, b"two", false).is_err());
    assert_eq!(std::fs::read(&f).unwrap(), b"one");
    write_file(&f, b"three", true).unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), b"three");
    std::fs::remove_dir_all(&dir).unwrap();
}
