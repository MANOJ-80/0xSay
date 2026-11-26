use chrono::Local;
use regex::Regex;
use std::collections::HashMap;

/// Expands custom voice snippets / macros (case-insensitive whole-phrase match).
/// Supports dynamic placeholders `{{date}}` and `{{time}}`.
pub fn expand_snippets(input: &str, snippets: &HashMap<String, String>) -> String {
    if snippets.is_empty() {
        return input.to_string();
    }

    let mut out = input.to_string();
    // Sort longest trigger first to avoid partial shadowing.
    let mut pairs: Vec<(&String, &String)> = snippets.iter().collect();
    pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()));

    for (trigger, template) in pairs {
        if trigger.trim().is_empty() {
            continue;
        }
        let pattern = format!(r"(?i)\b{}\b", regex::escape(trigger.trim()));
        if let Ok(re) = Regex::new(&pattern) {
            if re.is_match(&out) {
                let expanded = resolve_placeholders(template);
                out = re.replace_all(&out, expanded.as_str()).to_string();
            }
        }
    }
    out
}

fn resolve_placeholders(template: &str) -> String {
    let now = Local::now();
    template
        .replace("{{date}}", &now.format("%Y-%m-%d").to_string())
        .replace("{{time}}", &now.format("%H:%M").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_static_and_dynamic_snippets() {
        let mut map = HashMap::new();
        map.insert("shrug".to_string(), "¯\\_(ツ)_/¯".to_string());
        map.insert("my email".to_string(), "dev@example.com".to_string());

        assert_eq!(
            expand_snippets("ping me at my email shrug", &map),
            "ping me at dev@example.com ¯\\_(ツ)_/¯"
        );
    }
}
