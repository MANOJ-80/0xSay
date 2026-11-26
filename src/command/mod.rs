use crate::postprocess::corrections::{collapse_whitespace, remove_filler_words};
use regex::Regex;
use std::sync::OnceLock;

pub trait TextRewriter: Send + Sync {
    fn rewrite(&self, selected_text: &str, voice_command: &str) -> String;
}

/// Rule-based / heuristic Voice-to-Edit rewriter (fast, zero-LLM fallback).
pub struct RuleRewriter;

impl TextRewriter for RuleRewriter {
    fn rewrite(&self, selected_text: &str, voice_command: &str) -> String {
        let cmd = voice_command.trim().to_lowercase();
        let text = selected_text.trim();
        if text.is_empty() {
            return String::new();
        }

        if cmd.contains("uppercase") || cmd.contains("all caps") {
            return text.to_uppercase();
        }
        if cmd.contains("lowercase") || cmd.contains("lower case") {
            return text.to_lowercase();
        }
        if cmd.contains("title case") {
            return to_title_case(text);
        }
        if cmd.contains("snake case") || cmd.contains("snake_case") {
            return to_snake_case(text);
        }
        if cmd.contains("camel case") || cmd.contains("camelcase") {
            return to_camel_case(text);
        }
        if cmd.contains("bullet") || cmd.contains("list") {
            return to_bullet_list(text);
        }
        if cmd.contains("code block") || cmd.contains("markdown code") {
            return format!("```\n{text}\n```");
        }
        if cmd.contains("quote") {
            return text
                .lines()
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n");
        }
        if cmd.contains("concise") || cmd.contains("shorter") || cmd.contains("summarize") {
            return make_concise(text);
        }
        if cmd.contains("fix punctuation") || cmd.contains("clean") || cmd.contains("polish") {
            return fix_punctuation(text);
        }

        // Default: return original text with basic whitespace/filler cleanup if command unrecognized.
        collapse_whitespace(&remove_filler_words(text))
    }
}

fn make_concise(text: &str) -> String {
    static RE_HEDGES: OnceLock<Regex> = OnceLock::new();
    let re = RE_HEDGES.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:in order to|due to the fact that|it is important to note that|basically|actually|literally|just really|kind of|sort of)\b",
        )
        .expect("valid hedge regex")
    });
    let mut cleaned = remove_filler_words(text);
    cleaned = re.replace_all(&cleaned, "").to_string();
    cleaned = cleaned.replace("in order to", "to");
    collapse_whitespace(&cleaned)
}

fn fix_punctuation(text: &str) -> String {
    let cleaned = collapse_whitespace(text);
    let mut chars = cleaned.chars();
    let mut out = match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => return String::new(),
    };
    if !matches!(out.chars().last(), Some('.' | '!' | '?')) {
        out.push('.');
    }
    out
}

fn to_title_case(text: &str) -> String {
    text.split_whitespace()
        .map(|word| {
            let mut c = word.chars();
            match c.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn to_snake_case(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect::<Vec<_>>()
        .join("_")
}

fn to_camel_case(text: &str) -> String {
    let mut parts = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty());
    let Some(first) = parts.next() else {
        return String::new();
    };
    let mut out = first.to_lowercase();
    for part in parts {
        let mut c = part.chars();
        if let Some(ch) = c.next() {
            out.push_str(&ch.to_uppercase().collect::<String>());
            out.push_str(&c.as_str().to_lowercase());
        }
    }
    out
}

fn to_bullet_list(text: &str) -> String {
    let items: Vec<&str> = if text.contains('\n') {
        text.lines().map(str::trim).filter(|s| !s.is_empty()).collect()
    } else {
        text.split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    };
    items
        .into_iter()
        .map(|item| format!("- {}", item.trim_start_matches(['-', '*', '•']).trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_common_voice_commands() {
        let rw = RuleRewriter;
        assert_eq!(rw.rewrite("hello world", "make it uppercase"), "HELLO WORLD");
        assert_eq!(rw.rewrite("hello world", "snake case"), "hello_world");
        assert_eq!(rw.rewrite("hello world", "camel case"), "helloWorld");
        assert_eq!(
            rw.rewrite("apples, bananas, pears", "bullet points"),
            "- apples\n- bananas\n- pears"
        );
        assert_eq!(
            rw.rewrite("um basically we just really need to ship", "make this concise"),
            "we need to ship"
        );
    }
}
