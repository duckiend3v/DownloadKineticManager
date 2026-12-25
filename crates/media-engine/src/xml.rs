//! A bounded element tree over quick-xml. DOCTYPE is refused, so no
//! external or custom entities are ever expanded.
use crate::{MediaError, Result};
use quick_xml::{XmlVersion, events::Event, reader::Reader};

const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 500_000;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}
impl Element {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
    pub fn any_descendant(&self, name: &str) -> bool {
        self.children
            .iter()
            .any(|c| c.name == name || c.any_descendant(name))
    }
}

fn bad(e: impl std::fmt::Display) -> MediaError {
    MediaError::Manifest(format!("XML: {e}"))
}
fn local(name: &str) -> Result<String> {
    Ok(name.to_string())
}

pub fn parse(text: &str) -> Result<Element> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(true);
    let mut stack: Vec<Element> = vec![];
    let mut root: Option<Element> = None;
    let mut count = 0usize;
    let open = |e: &quick_xml::events::BytesStart| -> Result<Element> {
        let mut el = Element {
            name: local(e.local_name().as_ref())?,
            ..Default::default()
        };
        for a in e.attributes() {
            let a = a.map_err(bad)?;
            let v = a.normalized_value(XmlVersion::Implicit1_0).map_err(bad)?;
            el.attrs
                .push((local(a.key.local_name().as_ref())?, v.into_owned()));
        }
        Ok(el)
    };
    loop {
        match reader.read_event().map_err(bad)? {
            Event::DocType(_) => return Err(bad("DOCTYPE is not allowed")),
            Event::Start(e) => {
                count += 1;
                if stack.len() >= MAX_DEPTH || count > MAX_ELEMENTS {
                    return Err(MediaError::TooLarge);
                }
                stack.push(open(&e)?);
            }
            Event::Empty(e) => {
                count += 1;
                if count > MAX_ELEMENTS {
                    return Err(MediaError::TooLarge);
                }
                let el = open(&e)?;
                match stack.last_mut() {
                    Some(p) => p.children.push(el),
                    None if root.is_none() => root = Some(el),
                    None => return Err(bad("multiple roots")),
                }
            }
            Event::End(_) => {
                let el = stack.pop().ok_or_else(|| bad("unbalanced"))?;
                match stack.last_mut() {
                    Some(p) => p.children.push(el),
                    None if root.is_none() => root = Some(el),
                    None => return Err(bad("multiple roots")),
                }
            }
            Event::Text(t) => {
                if let Some(p) = stack.last_mut() {
                    p.text.push_str(&t.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Event::CData(t) => {
                if let Some(p) = stack.last_mut() {
                    p.text.push_str(&t.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Event::GeneralRef(r) => {
                let c = if r.is_char_ref() {
                    r.resolve_char_ref()
                        .map_err(bad)?
                        .ok_or_else(|| bad("bad character reference"))?
                } else {
                    match r.as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(bad("unknown entity")),
                    }
                };
                if let Some(p) = stack.last_mut() {
                    p.text.push(c);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(bad("unclosed element"));
    }
    root.ok_or_else(|| bad("empty document"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn namespaces_entities_and_limits() {
        let x = parse("<?xml version=\"1.0\"?><m:MPD xmlns:m=\"urn:x\" a=\"1&amp;2\"><BaseURL>a?b=1&amp;c=2</BaseURL><P/></m:MPD>").unwrap();
        assert_eq!(x.name, "MPD");
        assert_eq!(x.attr("a"), Some("1&2"));
        assert_eq!(x.child("BaseURL").unwrap().text, "a?b=1&c=2");
        assert!(parse("<!DOCTYPE x [<!ENTITY e SYSTEM \"file:///c:/x\">]><x>&e;</x>").is_err());
        assert!(parse("<a><b></a>").is_err());
        assert!(parse("<a/><b/>").is_err());
        let deep = "<a>".repeat(70) + &"</a>".repeat(70);
        assert_eq!(parse(&deep), Err(MediaError::TooLarge));
    }
}
