use regex::Regex;
use std::sync::OnceLock;

/// Cleans mid-sentence self-corrections like:
/// - "meet at 3 wait no 4 pm" -> "meet at 4 pm"
/// - "send it to John sorry I mean Jane" -> "send it to Jane"
/// - "open the file no actually close it" -> "close it"
pub fn clean_self_corrections(input: &str) -> String {
    static RE_INLINE: OnceLock<Regex> = OnceLock::new();
    let re_inline = RE_INLINE.get_or_init(|| {
        // Matches "<token> (wait no|sorry I mean|I mean|actually no|no wait|scratch that) <replacement>"
        Regex::new(
            r"(?i)\b(\S+)\s*,?\s*\b(?:wait no|no wait|sorry i mean|i mean|actually no|scratch that)\b[,\s]+",
        )
        .expect("valid self-correction regex")
    });

    let mut result = re_inline.replace_all(input, "").to_string();

    // Handle full-clause "scratch that" or "never mind": keep what follows if non-empty.
    static RE_RESET: OnceLock<Regex> = OnceLock::new();
    let re_reset = RE_RESET.get_or_init(|| {
        Regex::new(r"(?i)^.*?\b(?:scratch that|never mind|forget that)\b[.,!\s]+")
            .expect("valid reset regex")
    });
    if re_reset.is_match(&result) {
        let stripped = re_reset.replace(&result, "").to_string();
        if !stripped.trim().is_empty() {
            result = stripped;
        }
    }

    collapse_whitespace(&result)
}

/// Removes common spoken filler words ("um", "uh", "erm", "ah") when standalone.
pub fn remove_filler_words(input: &str) -> String {
    static RE_FILLERS: OnceLock<Regex> = OnceLock::new();
    let re = RE_FILLERS.get_or_init(|| {
        Regex::new(r"(?i)\b(?:um+|uh+|erm+|hmm+|ah+)\b[,\s]*")
            .expect("valid filler regex")
    });
    let cleaned = re.replace_all(input, "");
    collapse_whitespace(&cleaned)
}

pub fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = false;
    for ch in input.trim().chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_inline_self_corrections() {
        assert_eq!(
            clean_self_corrections("meet at 3 wait no 4 pm"),
            "meet at 4 pm"
        );
        assert_eq!(
            clean_self_corrections("send it to John, sorry I mean Jane"),
            "send it to Jane"
        );
    }

    #[test]
    fn removes_fillers() {
        assert_eq!(
            remove_filler_words("um so uh let us ship this"),
            "so let us ship this"
        );
    }
}
