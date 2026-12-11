//! The mark on a message one thread sends another, on every harness: the
//! message's text begins with it, naming the sender (and, on a report, how
//! the reported turn ended), so each supplier's history says where the
//! message came from and the engine keeps none of it.
//!
//! `<thread-message from="<thread id>" title="<title>" report="completed"/>`,
//! then a line break, then the text.

use crate::api::*;

const OPEN: &str = "<thread-message";
const CLOSE: &str = "/>";

fn end_word(end: TurnEnd) -> &'static str {
    match end {
        TurnEnd::Completed => "completed",
        TurnEnd::Stopped => "stopped",
        TurnEnd::Failed => "failed",
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "&#10;").replace('\r', "&#13;")
}

fn unescape(text: &str) -> String {
    text.replace("&#13;", "\r").replace("&#10;", "\n").replace("&gt;", ">").replace("&lt;", "<").replace("&quot;", "\"").replace("&amp;", "&")
}

/// The mark alone.
pub fn render(from: &MessageFrom) -> String {
    let mut text = format!("{OPEN} from=\"{}\"", escape(&from.thread.0));
    if let Some(title) = &from.title {
        text.push_str(&format!(" title=\"{}\"", escape(title)));
    }
    if let Some(end) = from.report {
        text.push_str(&format!(" report=\"{}\"", end_word(end)));
    }
    text.push_str(CLOSE);
    text
}

/// `text` marked as from `from`.
pub fn marked(from: &MessageFrom, text: &str) -> String {
    format!("{}\n{text}", render(from))
}

/// The mark `text` begins with, and the text after it (and after the line
/// break that follows it, if one does).
pub fn parse(text: &str) -> Option<(MessageFrom, &str)> {
    let rest = text.strip_prefix(OPEN)?;
    // Every quote and angle bracket inside is escaped, so the first close ends it.
    let end = rest.find(CLOSE)?;
    let (mut thread, mut title, mut report) = (None, None, None);
    for (name, value) in attributes(&rest[..end])? {
        match name {
            "from" => thread = Some(ThreadId(value)),
            "title" => title = Some(value),
            "report" => {
                report = Some(match value.as_str() {
                    "completed" => TurnEnd::Completed,
                    "stopped" => TurnEnd::Stopped,
                    "failed" => TurnEnd::Failed,
                    _ => return None,
                })
            }
            _ => return None,
        }
    }
    let thread = thread.filter(|t| !t.0.is_empty())?;
    let after = &rest[end + CLOSE.len()..];
    Some((MessageFrom { thread, title, report }, after.strip_prefix('\n').unwrap_or(after)))
}

/// ` name="value"` pairs, unescaped; none if any is malformed.
fn attributes(text: &str) -> Option<Vec<(&str, String)>> {
    let mut out = Vec::new();
    let mut text = text;
    while !text.is_empty() {
        text = text.strip_prefix(' ')?;
        let (name, rest) = text.split_once("=\"")?;
        let (value, rest) = rest.split_once('"')?;
        out.push((name, unescape(value)));
        text = rest;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(thread: &str, title: Option<&str>, report: Option<TurnEnd>) -> MessageFrom {
        MessageFrom { thread: ThreadId(thread.into()), title: title.map(String::from), report }
    }

    #[test]
    fn a_mark_reads_back_whole_whatever_the_title_holds() {
        for end in [None, Some(TurnEnd::Completed), Some(TurnEnd::Stopped), Some(TurnEnd::Failed)] {
            let mark = from("claudeCode:01a2-b", Some("Piles \"north\" <A&B>/>\nsecond\r"), end);
            let text = marked(&mark, "Check the piles./> and more\nlines");
            assert!(!render(&mark).contains('\n'));
            assert_eq!(parse(&text), Some((mark, "Check the piles./> and more\nlines")));
        }
        let bare = from("x", None, None);
        assert_eq!(render(&bare), "<thread-message from=\"x\"/>");
        assert_eq!(parse("<thread-message from=\"x\"/>"), Some((bare.clone(), "")));
        assert_eq!(parse("<thread-message from=\"x\"/>text"), Some((bare, "text")), "a line break after it is not needed");
    }

    #[test]
    fn text_that_only_looks_like_a_mark_is_none() {
        for text in [
            "<thread-message from=\"\"/>",
            "<thread-message from=\"a\" who=\"b\"/>",
            "<thread-message from=\"a\" report=\"maybe\"/>",
            "<thread-message from=\"a\"",
            "<thread-message from=\"a\" title=\"b/>",
            "<thread-message  from=\"a\"/>",
            "<thread-messages from=\"a\"/>",
            "<thread-message title/>",
            "hello <thread-message from=\"a\"/>",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
