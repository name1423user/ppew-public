//! XML 部品の検査（AC-024）。DTD を含む XML は読む前に拒否する。
//!
//! quick-xml は外部実体を解決せず、独自の実体も展開しない。DTD はルート要素より前にしか
//! 書けないので、ルート要素の開始までを読んで `<!DOCTYPE` が無いことを確かめる。

use quick_xml::Reader;
use quick_xml::events::Event;

use super::OpenError;

/// XML 部品に DTD が無いことを確かめる。quick-xml で読む前に必ず通す。
///
/// UTF-16 の XML は（DTD を見落とさないよう）`InvalidXml` で拒否する。Office は UTF-8 で書く。
pub fn check_xml(bytes: &[u8]) -> Result<(), OpenError> {
    if bytes.starts_with(&[0xFE, 0xFF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.iter().take(4).any(|&b| b == 0)
    {
        return Err(OpenError::InvalidXml);
    }
    let mut reader = Reader::from_reader(bytes);
    loop {
        match reader.read_event() {
            Ok(Event::DocType(_)) => return Err(OpenError::DtdForbidden),
            Ok(Event::Start(_)) | Ok(Event::Empty(_)) | Ok(Event::Eof) => return Ok(()),
            Ok(_) => {}
            Err(_) => return Err(OpenError::InvalidXml),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_xml() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<!-- comment --><p:sld xmlns:p="urn:x"><p:cSld/></p:sld>"#;
        assert!(check_xml(xml).is_ok());
        assert!(check_xml(b"\xEF\xBB\xBF<a/>").is_ok());
    }

    #[test]
    fn rejects_billion_laughs() {
        let xml = br#"<?xml version="1.0"?>
<!DOCTYPE lolz [<!ENTITY lol "lol"><!ENTITY lol2 "&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;">]>
<lolz>&lol2;</lolz>"#;
        assert!(matches!(check_xml(xml), Err(OpenError::DtdForbidden)));
    }

    #[test]
    fn rejects_external_entity() {
        let xml = br#"<?xml version="1.0"?><!DOCTYPE r [<!ENTITY x SYSTEM "file:///etc/passwd">]><r>&x;</r>"#;
        assert!(matches!(check_xml(xml), Err(OpenError::DtdForbidden)));
    }

    #[test]
    fn rejects_utf16_and_garbage() {
        assert!(check_xml(b"\xFF\xFE<\0a\0/\0>\0").is_err());
        assert!(check_xml(b"<\0!\0D\0O\0").is_err());
        // 0 を含まなくても、UTF-16 の BOM だけで拒否する。
        assert!(check_xml(b"\xFE\xFF<a/>").is_err());
        assert!(check_xml(b"\xFF\xFE<a/>").is_err());
        assert!(matches!(check_xml(b"<a"), Err(OpenError::InvalidXml)));
    }
}
