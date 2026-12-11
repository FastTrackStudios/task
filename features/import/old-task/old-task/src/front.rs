//! YAML frontmatter the way old Task read it: the same fence rule, the same
//! YAML parser (`serde_yaml` 0.9), the same lenient accessors, so a file
//! reads here as it read there.
//!
//! Old Task: `features/vault/vault-entity/src/frontmatter.rs:17-21` (the
//! fence), `yaml.rs:12-70` (the accessors).

use serde_yaml::{Mapping, Value};

/// A page split into its frontmatter and its text.
pub(crate) struct Front {
    pub map: Mapping,
    /// Everything after the closing fence, as it is (the one blank line the
    /// writer sets it off with is still there).
    pub body: String,
}

/// Why a page has no frontmatter to read.
pub(crate) enum NoFront {
    /// No `---` fence at the very start, or none closing it. CRLF files end
    /// up here too: old Task didn't parse them either.
    NoFence,
    /// A fence around something that isn't a YAML mapping.
    NotYaml(String),
}

/// Split `---\n<yaml>\n---\n<body>` and parse the YAML as a mapping.
pub(crate) fn read(text: &str) -> Result<Front, NoFront> {
    let rest = text.strip_prefix("---\n").ok_or(NoFront::NoFence)?;
    let end = rest.find("\n---\n").ok_or(NoFront::NoFence)?;
    let map = serde_yaml::from_str::<Mapping>(&rest[..end]).map_err(|why| NoFront::NotYaml(why.to_string()))?;
    Ok(Front {
        map,
        body: rest[end + 5..].to_string(),
    })
}

/// The text at `key`, trimmed; numbers and booleans as they print; empty is none.
pub(crate) fn str_at(map: &Mapping, key: &str) -> Option<String> {
    let text = match map.get(key)? {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

/// A list of strings at `key`; a bare string is a list of one.
pub(crate) fn list_at(map: &Mapping, key: &str) -> Vec<String> {
    match map.get(key) {
        Some(Value::Sequence(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text.trim().to_string()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
            .filter(|text| !text.is_empty())
            .collect(),
        Some(Value::String(text)) if !text.trim().is_empty() => vec![text.trim().to_string()],
        _ => Vec::new(),
    }
}

/// An integer at `key`, also from a numeric string.
pub(crate) fn int_at(map: &Mapping, key: &str) -> Option<i64> {
    match map.get(key)? {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// A YAML boolean at `key` and nothing else (old Task's events read it so).
pub(crate) fn flag_at(map: &Mapping, key: &str) -> Option<bool> {
    map.get(key)?.as_bool()
}

/// A boolean at `key`, also `yes`/`no`/`1`/`0` (old Task's project reader).
pub(crate) fn loose_flag_at(map: &Mapping, key: &str) -> Option<bool> {
    match map.get(key)? {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => number.as_i64().map(|n| n != 0),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "y" | "1" => Some(true),
            "false" | "no" | "n" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Whether a value says anything: not null, empty, false or zero.
fn says_something(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.trim().is_empty(),
        Value::Sequence(items) => !items.is_empty(),
        Value::Mapping(map) => !map.is_empty(),
        Value::Tagged(tagged) => says_something(&tagged.value),
    }
}

/// The keys of `map` that have a value worth keeping and are not in
/// `known`: what the old file held that the new model has no place for.
/// Keys that are not text are named by their YAML.
pub(crate) fn unknown_keys(map: &Mapping, known: &[&str]) -> Vec<String> {
    map.iter()
        .filter(|(_, value)| says_something(value))
        .filter_map(|(key, _)| match key {
            Value::String(name) => Some(name.clone()),
            other => serde_yaml::to_string(other).ok().map(|text| text.trim().to_string()),
        })
        .filter(|name| !known.contains(&name.as_str()))
        .collect()
}

/// Whether `key` is in `map` with a value that says something.
pub(crate) fn has(map: &Mapping, key: &str) -> bool {
    map.get(key).is_some_and(says_something)
}

/// The wikilink a value is: `[[Gigs/caa-2026|CAA]]` is the path `Gigs/caa-2026`
/// and the label `CAA`. None when the text isn't one.
pub(crate) fn wikilink(text: &str) -> Option<(String, String)> {
    let inner = text.trim().strip_prefix("[[")?.strip_suffix("]]")?;
    if inner.trim().is_empty() {
        return None;
    }
    let (path, label) = inner.split_once('|').map_or((inner, ""), |(path, label)| (path, label));
    let path = path.trim().strip_suffix(".md").unwrap_or(path.trim());
    Some((path.to_string(), label.trim().to_string()))
}

/// `Task/mix-the-single.md` is `mix-the-single`.
pub(crate) fn file_stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").or_else(|| name.strip_suffix(".markdown")).unwrap_or(name)
}
