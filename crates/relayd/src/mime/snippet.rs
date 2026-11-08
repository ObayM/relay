const SNIPPET_CHARS: usize = 160;

const BROWSER_BOILERPLATE: &[&str] = &[
    "view in browser",
    "view in your browser",
    "view this email in your browser",
    "view this message in your browser",
    "view this email in a browser",
    "view email in browser",
    "view this in your browser",
    "open in browser",
    "view online",
    "view it online",
    "view as a web page",
    "view as webpage",
    "trouble viewing this email",
    "having trouble viewing this email",
    "email not displaying correctly",
];

fn is_attribution(line: &str, next: Option<&str>) -> bool {
    if !line.starts_with("On ") {
        return false;
    }
    line.ends_with("wrote:") || next.is_some_and(|n| n.ends_with("wrote:") && n.len() < 80)
}

fn is_boilerplate(line: &str) -> bool {
    if line.chars().count() > 120 {
        return false;
    }
    let lower = line.to_lowercase();
    BROWSER_BOILERPLATE.iter().any(|b| lower.contains(b))
}

// html2text's plain renderer marks headings and list items like Markdown; those marks read as noise in a one-line preview.
fn strip_marks(line: &str) -> &str {
    let hashes = line.len() - line.trim_start_matches('#').len();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return line[hashes..].trim_start();
    }
    line.strip_prefix("* ").unwrap_or(line)
}

pub fn snippet(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut kept = String::new();
    let mut i = 0;
    while i < lines.len() && kept.chars().count() <= SNIPPET_CHARS {
        let line = lines[i];
        i += 1;
        if line == "--" {
            break;
        }
        if line.is_empty() || line.starts_with('>') || is_boilerplate(line) {
            continue;
        }
        if is_attribution(line, lines.get(i).copied()) {
            if !line.ends_with("wrote:") {
                i += 1;
            }
            continue;
        }
        if !kept.is_empty() {
            kept.push(' ');
        }
        kept.push_str(strip_marks(line));
    }

    let collapsed = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(SNIPPET_CHARS).collect();
    match chars.next() {
        None => head,
        Some(next) => {
            let cut = if next.is_whitespace() {
                head.as_str()
            } else {
                head.rsplit_once(char::is_whitespace)
                    .map_or(head.as_str(), |(before, _)| before)
            };
            format!("{}…", cut.trim_end())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_unchanged() {
        assert_eq!(snippet("Hello there"), "Hello there");
        assert_eq!(snippet("## What shipped\n\n* Side panel\n* Keyboard snooze"), "What shipped Side panel Keyboard snooze");
        assert_eq!(snippet("#hashtag and C# stay"), "#hashtag and C# stay");
        assert_eq!(snippet(""), "");
        assert_eq!(snippet("  \n\n  "), "");
    }

    #[test]
    fn whitespace_collapsed() {
        assert_eq!(snippet("Hello \t  there\n\n\nfriend\r\nhow  are you"), "Hello there friend how are you");
    }

    #[test]
    fn truncates_at_word_boundary_with_ellipsis() {
        let text = "word ".repeat(100);
        let s = snippet(&text);
        assert!(s.ends_with("word…"), "{s}");
        assert!(s.chars().count() <= SNIPPET_CHARS + 1, "{}", s.chars().count());
        assert!(s.chars().count() > SNIPPET_CHARS - 5);
    }

    #[test]
    fn exact_length_is_not_truncated() {
        let text = "a".repeat(SNIPPET_CHARS);
        assert_eq!(snippet(&text), text);
        let text = format!("{} b", "a".repeat(SNIPPET_CHARS - 2));
        assert_eq!(snippet(&text), text);
    }

    #[test]
    fn long_word_is_hard_cut() {
        let s = snippet(&"x".repeat(500));
        assert_eq!(s.chars().count(), SNIPPET_CHARS + 1);
        assert!(s.ends_with("x…"));
    }

    #[test]
    fn multibyte_is_cut_on_char_boundaries() {
        let s = snippet(&"é".repeat(400));
        assert_eq!(s.chars().count(), SNIPPET_CHARS + 1);
        let s = snippet(&"日本語 ".repeat(100));
        assert!(s.ends_with("語…"), "{s}");
    }

    #[test]
    fn quoted_lines_skipped() {
        let text = "Sounds good.\n\n> earlier message\n> more quoted\n\nSee you then.";
        assert_eq!(snippet(text), "Sounds good. See you then.");
        assert_eq!(snippet("> only quoted\n>> deeper"), "");
        assert_eq!(snippet("  > indented quote\nreal"), "real");
    }

    #[test]
    fn attribution_lines_skipped() {
        let text = "Thanks!\n\nOn Mon, Nov 2, 2026 at 9:15 AM Ann <ann@example.com> wrote:\n> hi\n> there\n";
        assert_eq!(snippet(text), "Thanks!");
        let wrapped = "Thanks!\n\nOn Mon, Nov 2, 2026 at 9:15 AM Ann Longname\n<ann@example.com> wrote:\n> hi";
        assert_eq!(snippet(wrapped), "Thanks!");
        assert_eq!(snippet("On the other hand, we could wait."), "On the other hand, we could wait.");
    }

    #[test]
    fn signature_cut() {
        assert_eq!(snippet("Real content.\n-- \nAnn Smith\nCEO"), "Real content.");
        assert_eq!(snippet("Real content.\n--\nAnn"), "Real content.");
        assert_eq!(snippet("-- \nonly a signature"), "");
        assert_eq!(snippet("a -- b\nsecond line"), "a -- b second line");
    }

    #[test]
    fn view_in_browser_boilerplate_skipped() {
        let text = "View this email in your browser\n\nWelcome to the newsletter\nView in browser | Unsubscribe\nBig news inside";
        assert_eq!(snippet(text), "Welcome to the newsletter Big news inside");
        let long = format!("I opened the page and tried to view in browser mode but {}", "x ".repeat(80));
        assert!(snippet(&long).starts_with("I opened"), "long lines are never boilerplate");
    }

    #[test]
    fn huge_input_is_cheap() {
        let text = "line of text\n".repeat(200_000);
        assert!(snippet(&text).ends_with('…'));
    }
}
