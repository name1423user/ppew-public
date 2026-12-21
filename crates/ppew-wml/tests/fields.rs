use ppew_wml::docx::{XmlLimits, parse_document_xml};
use ppew_wml::fields::{FieldCtx, eval};
use ppew_wml::model::*;

#[test]
fn page_numpages_date_and_cached() {
    let x = r#"<w:document xmlns:w="w"><w:body><w:p>
<w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple>
<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> NUMPAGES </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>9</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
<w:fldSimple w:instr=" DATE \@ &quot;yyyy年M月d日&quot; "><w:r><w:t>old</w:t></w:r></w:fldSimple>
<w:fldSimple w:instr=" AUTHOR "><w:r><w:t>saved</w:t></w:r></w:fldSimple>
</w:p></w:body></w:document>"#.as_bytes();
    let d = parse_document_xml(x, "d", &XmlLimits::default()).unwrap();
    let Block::Paragraph(p) = &d.body[0] else {
        panic!()
    };
    assert_eq!(p.fields.len(), 4);
    let cx = FieldCtx {
        page: 3,
        num_pages: 12,
        today: (2026, 12, 5),
    };
    let out: Vec<_> = p.fields.iter().map(|f| eval(f, &cx)).collect();
    assert_eq!(out, ["3", "12", "2026年12月5日", "saved"]);
    assert_eq!(p.fields[1].cached, "9");
}
