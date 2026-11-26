pub mod corrections;
pub mod formatter;
pub mod snippets;

use crate::config::PostprocessConfig;
use crate::context::WindowContext;
use std::collections::HashMap;

pub fn process_transcript(
    raw: &str,
    ctx: &WindowContext,
    cfg: &PostprocessConfig,
    snippets: &HashMap<String, String>,
) -> String {
    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return text;
    }

    if cfg.clean_self_corrections {
        text = corrections::clean_self_corrections(&text);
    }
    if cfg.remove_fillers {
        text = corrections::remove_filler_words(&text);
    }

    text = snippets::expand_snippets(&text, snippets);

    if cfg.context_aware_formatting {
        text = formatter::format_for_context(&text, ctx.category);
    }

    text
}
