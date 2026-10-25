//! Short highlights for a "what's new" list, read from release notes when a plugin has no
//! `opengrid-manifest.json`. Release notes are free-form Markdown, so this takes the bullets under
//! a "What's new" style heading, or failing that the first sentence of the first paragraph.

const MAX_ITEMS: usize = 5;
const MAX_CHARS: usize = 140;
const HEADING_WORDS: &[&str] = &["what's new", "whats new", "what’s new", "highlights", "changes", "release notes", "new features"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Top-level bullets under a "What's new" style heading.
    NotesBullets,
    /// First sentence of the first paragraph.
    NotesParagraph,
    /// Nothing usable in the notes.
    None,
}

pub fn highlights(body: &str) -> (Vec<String>, Source) {
    let lines: Vec<&str> = body.lines().collect();

    if let Some(start) = heading_index(&lines) {
        let section: Vec<&str> = lines[start + 1..].iter().copied().take_while(|l| !is_heading(l)).collect();
        let items: Vec<String> = section.iter().filter_map(|l| top_level_bullet(l)).map(|b| summarise_bullet(&b)).take(MAX_ITEMS).collect();
        if !items.is_empty() {
            return (items, Source::NotesBullets);
        }
    }

    match first_paragraph(&lines) {
        Some(p) => (vec![truncate(&first_sentence(&p))], Source::NotesParagraph),
        None => (Vec::new(), Source::None),
    }
}

fn is_heading(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

fn heading_index(lines: &[&str]) -> Option<usize> {
    lines.iter().position(|l| {
        if !is_heading(l) {
            return false;
        }
        let text = l.trim_start_matches('#').trim().to_lowercase();
        HEADING_WORDS.iter().any(|w| text.contains(w))
    })
}

/// A bullet that is not indented: `- text`, `* text` or `+ text`.
fn top_level_bullet(line: &str) -> Option<String> {
    if line.starts_with(' ') || line.starts_with('\t') {
        return None;
    }
    ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)).map(|s| s.trim().to_string())
}

fn summarise_bullet(text: &str) -> String {
    let plain = plain_text(text);
    // "**Avid AAX Format**: details" reads best as its bold title.
    if let Some(rest) = text.strip_prefix("**") {
        if let Some((title, _)) = rest.split_once("**") {
            if !title.trim().is_empty() {
                return truncate(&plain_text(title).trim_end_matches(':').trim().to_string());
            }
        }
    }
    truncate(&first_sentence(&plain))
}

fn first_paragraph(lines: &[&str]) -> Option<String> {
    let mut para: Vec<&str> = Vec::new();
    for line in lines {
        let t = line.trim();
        if t.is_empty() || is_heading(line) || top_level_bullet(line).is_some() || line.starts_with(' ') {
            if !para.is_empty() {
                break;
            }
            continue;
        }
        para.push(t);
    }
    if para.is_empty() {
        None
    } else {
        Some(plain_text(&para.join(" ")))
    }
}

/// The first sentence, ending at a full stop followed by a space or the end of the text.
fn first_sentence(text: &str) -> String {
    let t = text.trim();
    let bytes = t.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'.' && (i + 1 == bytes.len() || bytes[i + 1] == b' ') {
            return t[..=i].to_string();
        }
    }
    t.to_string()
}

fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_CHARS {
        return text.to_string();
    }
    let cut: String = text.chars().take(MAX_CHARS - 3).collect();
    match cut.rfind(' ') {
        Some(i) => format!("{}...", cut[..i].trim_end()),
        None => format!("{}...", cut),
    }
}

/// Removes emphasis, code ticks and link targets, and collapses spaces.
pub fn plain_text(text: &str) -> String {
    let no_emphasis = text.replace("**", "").replace('`', "");
    let mut out = String::new();
    let mut rest = no_emphasis.as_str();
    loop {
        match rest.find('[') {
            Some(open) => match rest[open..].find("](").and_then(|c| rest[open + c + 2..].find(')').map(|e| (open + c, e))) {
                Some((close, end)) => {
                    out.push_str(&rest[..open]);
                    out.push_str(&rest[open + 1..close]);
                    rest = &rest[close + 2 + end + 1..];
                }
                None => {
                    out.push_str(&rest[..=open]);
                    rest = &rest[open + 1..];
                }
            },
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_bold_titles_under_whats_new() {
        let body = "# HybridEQ 1.6.13\n\nIntro.\n\n## What's new\n\n- **Avid AAX Format**:\n  - Official signed build.\n- **Direct Toggle Controls**\n- Plain item with a second sentence. And more.\n\n## Downloads\n- not this\n";
        let (items, src) = highlights(body);
        assert_eq!(src, Source::NotesBullets);
        assert_eq!(items, vec!["Avid AAX Format", "Direct Toggle Controls", "Plain item with a second sentence."]);
    }

    #[test]
    fn falls_back_to_first_paragraph_sentence() {
        let body = "# Tube Channel 1.2.3\n\nThis patch release adds an icon and refreshes the packages. In headless testing,\nthe GUI skips popups.\n\n## Formats\n- VST3\n";
        let (items, src) = highlights(body);
        assert_eq!(src, Source::NotesParagraph);
        assert_eq!(items, vec!["This patch release adds an icon and refreshes the packages."]);
    }

    #[test]
    fn empty_body_gives_nothing() {
        assert_eq!(highlights("").1, Source::None);
    }

    #[test]
    fn strips_markdown_and_links() {
        assert_eq!(plain_text("**Bold** and `code` see [the docs](https://x.y/z) now"), "Bold and code see the docs now");
        assert_eq!(plain_text("array[0] stays"), "array[0] stays");
    }

    #[test]
    fn long_items_are_cut_on_a_word() {
        let long = "word ".repeat(60);
        let out = truncate(long.trim());
        assert!(out.ends_with("..."));
        assert!(out.chars().count() <= MAX_CHARS);
    }
}
