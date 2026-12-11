//! Just enough of URLs for CalDAV: which server a path belongs to, and what
//! a server's `Location` or `href` points at.

/// `https://host:port`, from a URL that has a scheme; the whole text if it
/// has none.
pub fn origin(url: &str) -> &str {
    match url.find("://") {
        Some(at) => {
            let rest = &url[at + 3..];
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            &url[..at + 3 + end]
        }
        None => url,
    }
}

/// What follows the origin: `/dav/x.ics?y`, or `/` for none.
pub fn path(url: &str) -> &str {
    if is_absolute(url) {
        let rest = &url[origin(url).len()..];
        let rest = rest.split('#').next().unwrap_or("");
        if rest.is_empty() { "/" } else { rest }
    } else {
        url
    }
}

pub fn is_absolute(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// The origin in one spelling: lower case, without the port its scheme has anyway.
pub fn canonical(origin: &str) -> String {
    let lower = origin.to_ascii_lowercase();
    lower
        .strip_suffix(":443")
        .filter(|rest| rest.starts_with("https://"))
        .or_else(|| lower.strip_suffix(":80").filter(|rest| rest.starts_with("http://")))
        .unwrap_or(&lower)
        .to_string()
}

/// Where `reference` (a `Location`) points, from `base`.
pub fn resolve(base: &str, reference: &str) -> String {
    if is_absolute(reference) {
        reference.to_string()
    } else if reference.starts_with('/') {
        format!("{}{reference}", origin(base))
    } else {
        let from = path(base);
        let dir = from.rsplit_once('/').map_or("", |(dir, _)| dir);
        format!("{}{dir}/{reference}", origin(base))
    }
}

/// `%40` as `@`: for telling two spellings of one path apart from two paths.
pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |byte: u8| char::from(byte).to_digit(16);
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (bytes.get(at + 1).copied().and_then(hex), bytes.get(at + 2).copied().and_then(hex))
        {
            out.push(u8::try_from(high * 16 + low).expect("two hex digits fit a byte"));
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_split_and_joined() {
        assert_eq!(origin("https://caldav.example.com:8443/a/b"), "https://caldav.example.com:8443");
        assert_eq!(path("https://caldav.example.com/a/b?x#y"), "/a/b?x");
        assert_eq!(path("https://caldav.example.com"), "/");
        assert_eq!(path("/already/a/path"), "/already/a/path");
        assert_eq!(resolve("https://a.example/x/y", "/z"), "https://a.example/z");
        assert_eq!(resolve("https://a.example/x/y", "w"), "https://a.example/x/w");
        assert_eq!(resolve("https://a.example/x", "https://b.example/"), "https://b.example/");
        assert_eq!(decode("/c/a%40b%20c.ics"), "/c/a@b c.ics");
        assert_eq!(decode("100%"), "100%");
    }
}
