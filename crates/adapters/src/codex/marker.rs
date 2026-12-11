//! A thread a message mentions: a part of its own after the text,
//! `<thread-ref id="<thread id>" title="<title>" project="<project>"/>`,
//! escaped, read back from history into the message's threads.

use crate::api::*;

const CLOSE: &str = "/>";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "&#10;").replace('\r', "&#13;")
}

fn unescape(text: &str) -> String {
    text.replace("&#13;", "\r").replace("&#10;", "\n").replace("&gt;", ">").replace("&lt;", "<").replace("&quot;", "\"").replace("&amp;", "&")
}

/// A mentioned thread as the agent reads it: its id, title and project.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mention {
    pub thread: ThreadRef,
    pub project: Option<String>,
}

pub(crate) const REF_OPEN: &str = "<thread-ref id=\"";

/// `<thread-ref id="<id>" title="<title>" project="<project>"/>`.
pub(crate) fn render_ref(mention: &Mention) -> String {
    let mut text = format!("{REF_OPEN}{}\"", escape(&mention.thread.thread.0));
    for (name, value) in [("title", &mention.thread.title), ("project", &mention.project)] {
        if let Some(value) = value {
            text.push_str(&format!(" {name}=\"{}\"", escape(value)));
        }
    }
    text.push_str(CLOSE);
    text
}

/// A message part that is a thread reference and nothing else.
pub(crate) fn thread_ref(text: &str) -> Option<ThreadRef> {
    let inner = text.strip_prefix("<thread-ref")?.strip_suffix(CLOSE)?;
    let (mut id, mut title) = (None, None);
    for (name, value) in attributes(inner)? {
        match name {
            "id" => id = Some(ThreadId(value)),
            "title" => title = Some(value),
            "project" => {}
            _ => return None,
        }
    }
    Some(ThreadRef { thread: id.filter(|i| !i.0.is_empty())?, title })
}

/// Whether `text` is one or more thread references and nothing else.
pub(crate) fn only_refs(mut text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    while !text.is_empty() {
        let Some(end) = text.find(CLOSE).map(|at| at + CLOSE.len()) else { return false };
        if thread_ref(&text[..end]).is_none() {
            return false;
        }
        text = &text[end..];
    }
    true
}

/// `name="value"` pairs, unescaped; none if any is malformed or a value holds an unescaped close.
fn attributes(mut text: &str) -> Option<Vec<(&str, String)>> {
    let mut out = Vec::new();
    text = text.trim();
    while !text.is_empty() {
        let (name, rest) = text.split_once("=\"")?;
        let (value, rest) = rest.split_once('"')?;
        if value.contains(CLOSE) {
            return None;
        }
        out.push((name.trim(), unescape(value)));
        text = rest.trim_start();
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_reads_back_whole_whatever_the_title_holds() {
        let mention = Mention { thread: ThreadRef { thread: ThreadId("01a2-b".into()), title: Some("Piles \"north\" <A&B>/>\nnext".into()) }, project: Some("Bridge & deck".into()) };
        let text = render_ref(&mention);
        assert!(!text.contains('\n'));
        assert_eq!(thread_ref(&text), Some(mention.thread.clone()));
        let bare = Mention { thread: ThreadRef { thread: ThreadId("x".into()), title: None }, project: None };
        assert_eq!(render_ref(&bare), "<thread-ref id=\"x\"/>");
        assert_eq!(thread_ref(&render_ref(&bare)), Some(bare.thread));
        for text in ["<thread-ref id=\"\"/>", "<thread-ref id=\"a\" who=\"b\"/>", "<thread-ref id=\"a\"", "see <thread-ref id=\"a\"/>", "<thread-ref id=\"a\"/> and text"] {
            assert_eq!(thread_ref(text), None, "{text}");
        }
    }
}
