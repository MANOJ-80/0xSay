use crate::context::WindowCategory;

/// Adjusts capitalization and punctuation based on the active window category.
pub fn format_for_context(input: &str, category: WindowCategory) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    match category {
        WindowCategory::Terminal => {
            // Terminals prefer no forced trailing period; lowercase single-word/command-like phrases.
            trimmed.trim_end_matches('.').to_string()
        }
        WindowCategory::CodeEditor => {
            // Preserve casing and avoid smart quotes or extra trailing periods on short identifiers.
            trimmed
                .replace(['“', '”'], "\"")
                .replace(['‘', '’'], "'")
        }
        WindowCategory::Chat => {
            // Casual: sentence-capitalize first letter, strip trailing period on single short sentence.
            let cap = capitalize_first(trimmed);
            if !cap.contains('\n') && cap.matches('.').count() == 1 && cap.ends_with('.') {
                cap.trim_end_matches('.').to_string()
            } else {
                cap
            }
        }
        WindowCategory::Email => {
            // Formal: ensure leading capital and terminal punctuation.
            let mut cap = capitalize_first(trimmed);
            if !ends_with_punctuation(&cap) {
                cap.push('.');
            }
            cap
        }
        WindowCategory::Browser | WindowCategory::General => capitalize_first(trimmed),
    }
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn ends_with_punctuation(s: &str) -> bool {
    matches!(s.chars().last(), Some('.' | '!' | '?' | ':' | ';'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_by_window_category() {
        assert_eq!(
            format_for_context("git status.", WindowCategory::Terminal),
            "git status"
        );
        assert_eq!(
            format_for_context("sounds good.", WindowCategory::Chat),
            "Sounds good"
        );
        assert_eq!(
            format_for_context("please review the PR", WindowCategory::Email),
            "Please review the PR."
        );
    }
}
