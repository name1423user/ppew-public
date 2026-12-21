//! `document.xml` の段落とランを読む（WR-M1-2a）。表・節などは 2c で足す。

use super::LoadError;
use crate::model::*;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// ppew-wml 自前の XML の上限（D-094 の木は ppew-ooxml の非公開なので使えない）。
#[derive(Debug, Clone)]
pub struct XmlLimits {
    pub max_elements: usize,
    pub max_depth: usize,
}

impl Default for XmlLimits {
    fn default() -> Self {
        XmlLimits {
            max_elements: 5_000_000,
            max_depth: 256,
        }
    }
}

fn attr(e: &BytesStart, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == key)
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

/// 値が省略・true・1・on なら真（`w:b` など）。
fn on(e: &BytesStart) -> bool {
    !matches!(attr(e, b"val").as_deref(), Some("0" | "false" | "off"))
}

pub fn parse_document_xml(xml: &[u8], part: &str, lim: &XmlLimits) -> Result<Document, LoadError> {
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let (mut count, mut depth) = (0usize, 0usize);
    let mut body: Vec<Block> = Vec::new();
    let mut in_body = false;
    // body 直下の子の位置、段落内のラン位置
    let (mut body_idx, mut run_idx) = (0usize, 0usize);
    let mut para: Option<Paragraph> = None;
    let mut run: Option<Run> = None;
    let mut in_t = false;
    let mut other_depth = 0usize; // 段落以外の body 直下要素の中
    loop {
        let ev = r.read_event_into(&mut buf).map_err(|_| LoadError::Xml)?;
        let (start, empty) = match &ev {
            Event::Start(_) => (true, false),
            Event::Empty(_) => (true, true),
            _ => (false, false),
        };
        if start {
            count += 1;
            if count > lim.max_elements {
                return Err(LoadError::TooComplex);
            }
            if !empty {
                depth += 1;
                if depth > lim.max_depth {
                    return Err(LoadError::TooComplex);
                }
            }
        }
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let name = e.local_name();
                let name = name.as_ref();
                if other_depth > 0 {
                    if !empty {
                        other_depth += 1;
                    }
                } else if !in_body {
                    in_body = name == b"body" && !empty;
                } else if para.is_none() {
                    let source = Source {
                        part: part.into(),
                        index: body_idx,
                    };
                    body_idx += 1;
                    if name == b"p" {
                        let p = Paragraph {
                            source,
                            ..Default::default()
                        };
                        run_idx = 0;
                        if empty {
                            body.push(Block::Paragraph(p));
                        } else {
                            para = Some(p);
                        }
                    } else {
                        body.push(Block::Other(source));
                        if !empty {
                            other_depth = 1;
                        }
                    }
                } else if let Some(p) = para.as_mut() {
                    match name {
                        b"pStyle" => p.style_id = attr(e, b"val"),
                        b"ilvl" => {
                            let n = p.numbering.get_or_insert(NumRef {
                                num_id: 0,
                                level: 0,
                            });
                            n.level = attr(e, b"val").and_then(|v| v.parse().ok()).unwrap_or(0);
                        }
                        b"numId" => {
                            let n = p.numbering.get_or_insert(NumRef {
                                num_id: 0,
                                level: 0,
                            });
                            n.num_id = attr(e, b"val").and_then(|v| v.parse().ok()).unwrap_or(0);
                        }
                        b"r" => {
                            let source = Source {
                                part: part.into(),
                                index: run_idx,
                            };
                            run_idx += 1;
                            let rn = Run {
                                source,
                                ..Default::default()
                            };
                            if empty {
                                p.runs.push(rn);
                            } else {
                                run = Some(rn);
                            }
                        }
                        b"b" => {
                            if let Some(rn) = run.as_mut() {
                                rn.bold = on(e);
                            }
                        }
                        b"i" => {
                            if let Some(rn) = run.as_mut() {
                                rn.italic = on(e);
                            }
                        }
                        b"t" if run.is_some() => in_t = !empty,
                        b"tab" => {
                            if let Some(rn) = run.as_mut() {
                                rn.text.push('\t');
                            }
                        }
                        b"br" | b"cr" => {
                            if let Some(rn) = run.as_mut() {
                                rn.text.push('\n');
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::Text(t) if in_t => {
                if let Some(rn) = run.as_mut() {
                    rn.text.push_str(&t.decode().map_err(|_| LoadError::Xml)?);
                }
            }
            Event::GeneralRef(g) if in_t => {
                // &amp; などの定義済み実体と文字参照
                let s = g.decode().map_err(|_| LoadError::Xml)?;
                let c = match s.as_ref() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ => g.resolve_char_ref().ok().flatten(),
                };
                if let (Some(c), Some(rn)) = (c, run.as_mut()) {
                    rn.text.push(c);
                }
            }
            Event::End(e) => {
                depth = depth.saturating_sub(1);
                let name = e.local_name();
                let name = name.as_ref();
                if other_depth > 0 {
                    other_depth -= 1;
                } else if name == b"t" {
                    in_t = false;
                } else if name == b"r" {
                    if let (Some(rn), Some(p)) = (run.take(), para.as_mut()) {
                        p.runs.push(rn);
                    }
                } else if name == b"p" {
                    if let Some(p) = para.take() {
                        body.push(Block::Paragraph(p));
                    }
                } else if name == b"body" {
                    in_body = false;
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(Document {
        body,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(n_p: usize) -> Vec<u8> {
        let ps = "<w:p/>".repeat(n_p);
        format!("<w:document xmlns:w=\"w\"><w:body>{ps}</w:body></w:document>").into_bytes()
    }

    #[test]
    fn element_limit_exact_and_over() {
        // document + body + n_p = n_p + 2 要素
        let lim = XmlLimits {
            max_elements: 5,
            max_depth: 10,
        };
        assert!(parse_document_xml(&xml(3), "d", &lim).is_ok());
        assert!(matches!(
            parse_document_xml(&xml(4), "d", &lim),
            Err(LoadError::TooComplex)
        ));
    }

    #[test]
    fn depth_limit_exact_and_over() {
        let nest = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n)).into_bytes();
        let lim = XmlLimits {
            max_elements: 100,
            max_depth: 4,
        };
        assert!(parse_document_xml(&nest(4), "d", &lim).is_ok());
        assert!(matches!(
            parse_document_xml(&nest(5), "d", &lim),
            Err(LoadError::TooComplex)
        ));
    }

    #[test]
    fn runs_and_text() {
        let x = b"<w:document xmlns:w=\"w\"><w:body><w:p><w:pPr><w:pStyle w:val=\"H1\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>a&amp;b</w:t><w:tab/></w:r></w:p><w:tbl/></w:body></w:document>";
        let d = parse_document_xml(x, "d", &XmlLimits::default()).unwrap();
        assert_eq!(d.body.len(), 2);
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        assert_eq!(p.style_id.as_deref(), Some("H1"));
        assert_eq!(p.runs[0].text, "a&b\t");
        assert!(p.runs[0].bold);
        assert!(matches!(d.body[1], Block::Other(_)));
    }
}
