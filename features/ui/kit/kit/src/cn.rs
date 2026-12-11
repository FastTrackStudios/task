//! Tailwind class composition: `cn!` is `twMerge(clsx(...))`, so a later
//! class wins over an earlier one that sets the same thing.

/// Merge an already-joined class string.
pub fn merge(input: impl AsRef<str>) -> String {
    tw_merge::merge::merge_classes(input)
}

/// Merge classes held in a slice, without joining them first.
pub fn merge_slice(inputs: &[&str]) -> String {
    tw_merge::merge::tw_merge_slice(inputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_class_wins_a_conflict() {
        assert_eq!(merge_slice(&["px-2 py-1", "px-4"]), "py-1 px-4");
        assert_eq!(merge("text-sm text-xs"), "text-xs");
    }
}
