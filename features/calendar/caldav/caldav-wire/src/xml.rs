//! The XML WebDAV speaks, as a tree of namespaced elements.
//!
//! A DAV body is small, machine-written and namespaced, and all it needs is
//! "which elements, in which namespace, holding what": so this is a tree
//! reader (elements, attributes, text, CDATA, the five entities and numeric
//! references, namespaces by `xmlns`), not a general XML library. A document
//! type declaration is skipped, never read: nothing here expands entities
//! beyond the five, so there is nothing to attack.

use std::collections::BTreeMap;

/// An element's name: its namespace and its local name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name {
    pub ns: String,
    pub local: String,
}

impl Name {
    pub fn new(ns: &str, local: &str) -> Name {
        Name {
            ns: ns.to_string(),
            local: local.to_string(),
        }
    }

    pub fn is(&self, ns: &str, local: &str) -> bool {
        self.ns == ns && self.local == local
    }
}

/// An element, with what is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: Name,
    /// Attributes, by their local name (a prefix is not kept).
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    /// The text directly inside it, joined, as written (not trimmed).
    pub text: String,
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    pub fn child(&self, ns: &str, local: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name.is(ns, local))
    }

    pub fn children_named<'a>(&'a self, ns: &'a str, local: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |child| child.name.is(ns, local))
    }

    /// The text, trimmed.
    pub fn trimmed(&self) -> &str {
        self.text.trim()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not XML a DAV server could answer: {0}")]
pub struct XmlError(pub String);

fn fail<T>(why: impl Into<String>) -> Result<T, XmlError> {
    Err(XmlError(why.into()))
}

/// Read a document: its root element.
///
/// # Errors
///
/// [`XmlError`] when it isn't well formed (an unclosed or mismatched
/// element, an unknown prefix, no root).
pub fn parse(bytes: &[u8]) -> Result<Node, XmlError> {
    let text = std::str::from_utf8(bytes).map_err(|_| XmlError("not UTF-8".into()))?;
    let mut parser = Parser {
        text,
        at: 0,
        scopes: vec![BTreeMap::from([(
            "xml".to_string(),
            "http://www.w3.org/XML/1998/namespace".to_string(),
        )])],
    };
    parser.skip_prolog()?;
    let root = parser.element()?;
    parser.skip_misc()?;
    if parser.at < text.len() {
        return fail("something after the root element");
    }
    Ok(root)
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    /// Prefix to namespace, one map per open element; `""` is the default.
    scopes: Vec<BTreeMap<String, String>>,
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn eat(&mut self, prefix: &str) -> bool {
        let found = self.rest().starts_with(prefix);
        if found {
            self.at += prefix.len();
        }
        found
    }

    fn skip_to(&mut self, end: &str) -> Result<(), XmlError> {
        match self.rest().find(end) {
            Some(n) => {
                self.at += n + end.len();
                Ok(())
            }
            None => fail(format!("no {end:?} to close what opened")),
        }
    }

    fn skip_space(&mut self) {
        let trimmed = self.rest().trim_start();
        self.at = self.text.len() - trimmed.len();
    }

    /// Declaration, comments, processing instructions, doctype, before the root.
    fn skip_prolog(&mut self) -> Result<(), XmlError> {
        loop {
            self.skip_space();
            if self.eat("<?") {
                self.skip_to("?>")?;
            } else if self.eat("<!--") {
                self.skip_to("-->")?;
            } else if self.eat("<!DOCTYPE") {
                // Skipped whole, internal subset included.
                let mut depth = 1;
                while depth > 0 {
                    let Some(c) = self.rest().chars().next() else {
                        return fail("an unclosed DOCTYPE");
                    };
                    self.at += c.len_utf8();
                    match c {
                        '<' => depth += 1,
                        '>' => depth -= 1,
                        _ => {}
                    }
                }
            } else {
                return Ok(());
            }
        }
    }

    fn skip_misc(&mut self) -> Result<(), XmlError> {
        loop {
            self.skip_space();
            if self.eat("<!--") {
                self.skip_to("-->")?;
            } else if self.eat("<?") {
                self.skip_to("?>")?;
            } else {
                return Ok(());
            }
        }
    }

    fn name_token(&mut self) -> Result<&str, XmlError> {
        let rest = self.rest();
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/' | '<' | '"' | '\''))
            .unwrap_or(rest.len());
        if end == 0 {
            return fail(format!("a name was expected at byte {}", self.at));
        }
        let start = self.at;
        self.at += end;
        Ok(&self.text[start..self.at])
    }

    fn lookup(&self, prefix: &str) -> Option<&str> {
        self.scopes.iter().rev().find_map(|scope| scope.get(prefix)).map(String::as_str)
    }

    fn element(&mut self) -> Result<Node, XmlError> {
        if !self.eat("<") {
            return fail(format!("an element was expected at byte {}", self.at));
        }
        let qname = self.name_token()?.to_string();
        let mut raw_attrs: Vec<(String, String)> = Vec::new();
        let self_closing = loop {
            self.skip_space();
            if self.eat("/>") {
                break true;
            }
            if self.eat(">") {
                break false;
            }
            let key = self.name_token()?.to_string();
            self.skip_space();
            if !self.eat("=") {
                return fail(format!("attribute {key} has no value"));
            }
            self.skip_space();
            let quote = match self.rest().chars().next() {
                Some(q @ ('"' | '\'')) => q,
                _ => return fail(format!("attribute {key} isn't quoted")),
            };
            self.at += 1;
            let Some(len) = self.rest().find(quote) else {
                return fail("an unclosed attribute");
            };
            let value = unescape(&self.rest()[..len])?;
            self.at += len + 1;
            raw_attrs.push((key, value));
        };

        // Namespaces this element declares apply to it and everything in it.
        let mut scope = BTreeMap::new();
        for (key, value) in &raw_attrs {
            if key == "xmlns" {
                scope.insert(String::new(), value.clone());
            } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                scope.insert(prefix.to_string(), value.clone());
            }
        }
        self.scopes.push(scope);
        let (prefix, local) = qname.split_once(':').unwrap_or(("", qname.as_str()));
        let ns = match (self.lookup(prefix), prefix) {
            (Some(ns), _) => ns.to_string(),
            (None, "") => String::new(),
            (None, prefix) => return fail(format!("the prefix {prefix:?} isn't declared")),
        };
        let attrs = raw_attrs
            .into_iter()
            .filter(|(key, _)| key != "xmlns" && !key.starts_with("xmlns:"))
            .map(|(key, value)| (key.rsplit(':').next().unwrap_or(&key).to_string(), value))
            .collect();
        let mut node = Node {
            name: Name {
                ns,
                local: local.to_string(),
            },
            attrs,
            children: Vec::new(),
            text: String::new(),
        };

        if !self_closing {
            loop {
                if self.eat("</") {
                    let closing = self.name_token()?.to_string();
                    self.skip_space();
                    if !self.eat(">") || closing != qname {
                        return fail(format!("</{closing}> closes <{qname}>"));
                    }
                    break;
                } else if self.eat("<!--") {
                    self.skip_to("-->")?;
                } else if self.eat("<![CDATA[") {
                    let Some(len) = self.rest().find("]]>") else {
                        return fail("an unclosed CDATA");
                    };
                    node.text.push_str(&self.rest()[..len]);
                    self.at += len + 3;
                } else if self.eat("<?") {
                    self.skip_to("?>")?;
                } else if self.rest().starts_with('<') {
                    node.children.push(self.element()?);
                } else if self.rest().is_empty() {
                    return fail(format!("<{qname}> is never closed"));
                } else {
                    let len = self.rest().find('<').unwrap_or(self.rest().len());
                    node.text.push_str(&unescape(&self.rest()[..len])?);
                    self.at += len;
                }
            }
        }
        self.scopes.pop();
        Ok(node)
    }
}

/// The five named entities and numeric references.
fn unescape(text: &str) -> Result<String, XmlError> {
    if !text.contains('&') {
        return Ok(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let Some(len) = rest[start..].find(';') else {
            return fail("an & with no ;");
        };
        let entity = &rest[start + 1..start + len];
        match entity {
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "amp" => out.push('&'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            numeric if numeric.starts_with('#') => {
                let code = match numeric.strip_prefix("#x").or_else(|| numeric.strip_prefix("#X")) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => numeric[1..].parse().ok(),
                };
                match code.and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => return fail(format!("&{entity}; isn't a character")),
                }
            }
            other => return fail(format!("&{other}; isn't an entity this reads")),
        }
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Whether XML 1.0 can hold a character at all, escaped or not (2.2): no
/// control characters but tab and line ends.
fn is_allowed(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{FFFD}' | '\u{10000}'..)
}

/// Text as it goes inside an element or an attribute. A character XML can't
/// hold is left out: with it nothing of the document could be read.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| is_allowed(*c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespaces_attributes_text_and_entities_are_read() {
        let root = parse(
            br#"<?xml version="1.0" encoding="utf-8"?>
<!-- a comment -->
<D:propfind xmlns:D="DAV:" xmlns:C='urn:ietf:params:xml:ns:caldav'>
  <D:prop><D:getetag/><C:calendar-data version="2.0">a &amp; b &lt;c&gt; &#65;&#x42;<![CDATA[ <raw> ]]></C:calendar-data></D:prop>
  <default xmlns="urn:x"><inner/></default>
</D:propfind>"#,
        )
        .expect("well formed");
        assert!(root.name.is("DAV:", "propfind"));
        let prop = root.child("DAV:", "prop").expect("prop");
        assert!(prop.child("DAV:", "getetag").is_some());
        let data = prop.child("urn:ietf:params:xml:ns:caldav", "calendar-data").expect("data");
        assert_eq!(data.attr("version"), Some("2.0"));
        assert_eq!(data.text, "a & b <c> AB <raw> ");
        let default = root.child("urn:x", "default").expect("a default namespace applies to it");
        assert!(default.child("urn:x", "inner").is_some(), "and to what is in it");
    }

    #[test]
    fn a_stray_control_character_in_a_title_does_not_make_a_whole_calendar_unreadable() {
        let title = "Rehearsal\u{b}\u{0} at\t9\u{ffff} \u{1f3b5} \u{e9}";
        assert_eq!(escape(title), "Rehearsal at\t9 \u{1f3b5} \u{e9}");
        let read = parse(format!("<a>{}</a>", escape(title)).as_bytes()).expect("well formed");
        assert_eq!(read.text, "Rehearsal at\t9 \u{1f3b5} \u{e9}");
    }

    #[test]
    fn what_is_not_well_formed_is_refused() {
        for bad in [
            "",
            "<a>",
            "<a></b>",
            "<p:a/>",
            "<a b=c/>",
            "<a/><b/>",
            "<a>&bogus;</a>",
            "<a><!-- no end </a>",
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn a_doctype_is_skipped_and_entities_it_declares_are_not_expanded() {
        let attempt = br#"<!DOCTYPE x [<!ENTITY e "boom">]><a>&e;</a>"#;
        assert!(parse(attempt).is_err(), "an entity the document declares isn't one of the five");
        assert!(parse(br#"<!DOCTYPE x><a>fine</a>"#).is_ok());
    }

    #[test]
    fn escaping_is_undone_by_reading() {
        let text = "a < b & \"c\" > d";
        let doc = format!("<a>{}</a>", escape(text));
        assert_eq!(parse(doc.as_bytes()).expect("parses").text, text);
    }
}
