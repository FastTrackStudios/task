//! Content lines: what RFC 5545 section 3.1 and 3.3.11 say about how a line
//! is folded, how a text value is escaped, and how a parameter is quoted.

use icalendar::parser::{Component as Node, Parameter, Property};

/// Whether a line can hold it. A calendar file goes to a phone inside XML,
/// which has no way to write the other characters: one of them (a vertical
/// tab pasted from a letter) makes the whole answer unreadable, not just its
/// own event. A line break inside a line would start a line of its own.
fn fits_a_line(c: char) -> bool {
    c == '\t' || !(c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
}

/// Fold at 75 octets, on a character boundary, each continuation starting
/// with one space. The line comes back with its CRLF, and without what no
/// line can hold.
pub fn folded(line: &str) -> String {
    const LIMIT: usize = 75;
    let mut out = String::with_capacity(line.len() + line.len() / LIMIT * 3 + 2);
    let mut width = 0;
    for c in line.chars().filter(|c| fits_a_line(*c)) {
        // A continuation line's leading space counts toward its 75 octets.
        if width + c.len_utf8() > LIMIT {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    out.push_str("\r\n");
    out
}

/// A TEXT value as it is written: `\`, `;`, `,` and line breaks escaped.
pub fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("\\n");
            }
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

/// A parameter value, quoted when it holds a character that ends one. A list
/// of quoted values (`MEMBER="mailto:a@x.org","mailto:b@x.org"`) is read with
/// its quotes and stays as it is.
pub fn quote_param(value: &str) -> String {
    if value.contains([',', ';', ':']) && !value.starts_with('"') {
        format!("\"{value}\"")
    } else {
        value.to_string()
    }
}

/// The name of a property with its parameters, as a line starts:
/// `ATTENDEE;CN="Doe, John";PARTSTAT=ACCEPTED`.
pub fn name_with_params(name: &str, params: &[Parameter<'_>]) -> String {
    name_with_zone(name, params, |_| None)
}

/// [`name_with_params`], with a `TZID` given the name `zone` has for it (none:
/// its own).
pub fn name_with_zone(name: &str, params: &[Parameter<'_>], zone: impl Fn(&str) -> Option<String>) -> String {
    let mut out = name.to_string();
    for Parameter { key, val } in params {
        out.push(';');
        out.push_str(key.as_str());
        if let Some(val) = val {
            let renamed = if key.as_str().eq_ignore_ascii_case("TZID") {
                zone(val.as_str())
            } else {
                None
            };
            out.push('=');
            out.push_str(&quote_param(renamed.as_deref().unwrap_or(val.as_str())));
        }
    }
    out
}

/// Whether a kept name with its parameters (`RDATE;TZID=Europe/Berlin`) is
/// the property `property`.
pub fn is_property(name: &str, property: &str) -> bool {
    name.split(';').next().is_some_and(|name| name.eq_ignore_ascii_case(property))
}

/// What a parameter of a kept name says: `Europe/Berlin` for `TZID` in
/// `RDATE;TZID=Europe/Berlin`.
pub fn param_in<'a>(name: &'a str, key: &str) -> Option<&'a str> {
    let mut quoted = false;
    name.split(move |c: char| {
        quoted ^= c == '"';
        c == ';' && !quoted
    })
    .skip(1)
    .filter_map(|param| param.split_once('='))
    .find(|(have, _)| have.trim().eq_ignore_ascii_case(key))
    .map(|(_, value)| value.trim_matches('"'))
}

/// A component's lines, between its `BEGIN` and `END` (not written).
pub fn component_lines(node: &Node<'_>) -> Vec<String> {
    let mut lines: Vec<String> = node
        .properties
        .iter()
        .map(|property| {
            format!(
                "{}:{}",
                name_with_params(property.name.as_str(), &property.params),
                raw_value(property)
            )
        })
        .collect();
    for inner in &node.components {
        lines.push(format!("BEGIN:{}", inner.name.as_str()));
        lines.extend(component_lines(inner));
        lines.push(format!("END:{}", inner.name.as_str()));
    }
    lines
}

/// The parser unescapes the values it takes for TEXT: a property whose
/// `VALUE` is `TEXT`, or with no `VALUE` one named like a text property, or
/// an `X-` one, bar the two lists. A value kept for the way back is written
/// as it was read, so those are escaped again. (Pinned by a test, so a
/// parser that stopped doing it would be noticed.)
pub fn raw_value(property: &Property<'_>) -> String {
    let value = property.val.as_str();
    let kind = property
        .params
        .iter()
        .find(|param| param.key.as_str().eq_ignore_ascii_case("VALUE"))
        .and_then(|param| param.val.as_ref())
        .map(|kind| kind.as_str().to_ascii_uppercase());
    let name = property.name.as_str();
    let by_name = matches!(
        name,
        "CALSCALE"
            | "METHOD"
            | "PRODID"
            | "VERSION"
            | "CLASS"
            | "COMMENT"
            | "DESCRIPTION"
            | "LOCATION"
            | "STATUS"
            | "SUMMARY"
            | "TRANSP"
            | "TZID"
            | "TZNAME"
            | "CONTACT"
            | "RELATED-TO"
            | "UID"
            | "ACTION"
            | "REQUEST-STATUS"
    ) || name.starts_with("X-");
    let is_list = matches!(name, "CATEGORIES" | "RESOURCES");
    let text = match kind.as_deref() {
        Some(kind) => kind == "TEXT",
        None => by_name,
    };
    if text && !is_list { escape_text(value) } else { value.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_fold_at_75_octets_on_character_boundaries() {
        let line = format!("DESCRIPTION:{}", "é".repeat(100));
        let folded = folded(&line);
        for physical in folded.split("\r\n").filter(|l| !l.is_empty()) {
            assert!(physical.len() <= 75, "{} octets in {physical:?}", physical.len());
        }
        let unfolded = folded.replace("\r\n ", "");
        assert_eq!(unfolded, format!("{line}\r\n"));
    }

    #[test]
    fn text_is_escaped_and_the_parser_unescapes_it_the_same_way() {
        assert_eq!(escape_text("a,b;c\\d\r\ne\nf"), "a\\,b\\;c\\\\d\\ne\\nf");
        let wrote = format!(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nX-NOTE:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
            escape_text("one,\ntwo;")
        );
        let calendar = icalendar::parser::read_calendar(&wrote).expect("a calendar");
        let property = &calendar.components[0].properties[0];
        assert_eq!(property.val.as_str(), "one,\ntwo;", "the parser unescapes X- values");
        assert_eq!(raw_value(property), "one\\,\\ntwo\\;", "and we write them back as they were");
    }

    #[test]
    fn a_parameter_with_a_comma_or_colon_is_quoted() {
        let calendar = icalendar::parser::read_calendar(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nATTENDEE;CN=\"Doe, John: Jr\";PARTSTAT=ACCEPTED:mailto:j@x.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        )
        .expect("a calendar");
        let property = &calendar.components[0].properties[0];
        assert_eq!(
            name_with_params(property.name.as_str(), &property.params),
            "ATTENDEE;CN=\"Doe, John: Jr\";PARTSTAT=ACCEPTED"
        );
        assert_eq!(raw_value(property), "mailto:j@x.org");
    }

    #[test]
    fn a_list_of_quoted_values_is_not_quoted_again() {
        let line = "ATTENDEE;MEMBER=\"mailto:a@x.org\",\"mailto:b@x.org\";CN=Ann:mailto:ann@x.org";
        let wrote = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{line}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
        let calendar = icalendar::parser::read_calendar(&wrote).expect("a calendar");
        let property = &calendar.components[0].properties[0];
        assert_eq!(
            format!(
                "{}:{}",
                name_with_params(property.name.as_str(), &property.params),
                raw_value(property)
            ),
            line
        );
    }

    #[test]
    fn a_character_no_line_can_hold_is_left_out_of_it() {
        assert_eq!(folded("SUMMARY:Set\u{b}list\u{0} \u{fffe}one\ttwo"), "SUMMARY:Setlist one\ttwo\r\n");
    }

    #[test]
    fn a_parameter_is_found_in_a_kept_name() {
        let name = "RDATE;X-NOTE=\"a;TZID=b\";TZID=\"(UTC-05:00) Eastern\"";
        assert_eq!(param_in(name, "tzid"), Some("(UTC-05:00) Eastern"));
        assert_eq!(param_in("RDATE", "TZID"), None);
        assert!(is_property(name, "RDATE") && !is_property("RDATES;TZID=UTC", "RDATE"));
    }
}
