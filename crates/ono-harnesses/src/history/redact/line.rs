//! The strings in a line of JSON, each with the name of its field and with its place, so that
//! only what has to go is written anew.

use super::{Marked, Marks, SHORTEST, marked, more};
use serde::de::IgnoredAny;
use std::borrow::Cow;

/// How much of a name is looked at, from its end. Each string of a list has it again.
const NAME: usize = 128;

pub(super) struct Quoted<'a> {
    /// Between its quotes, as it is in the line.
    raw: &'a str,
    at: usize,
    /// The field that it is the value of, or that its list is the value of.
    name: Option<&'a str>,
    in_list: bool,
}

/// What the next string is in.
#[derive(Clone, Copy)]
enum Open<'a> {
    Object,
    List(Option<&'a str>),
}

/// None if the line is not JSON.
pub(super) fn strings(line: &str) -> Option<impl Iterator<Item = Quoted<'_>>> {
    serde_json::from_str::<IgnoredAny>(line).ok()?;
    let bytes = line.as_bytes();
    let mut open = vec![];
    // The name that the next value belongs to.
    let mut name = None;
    let mut at = 0;
    Some(std::iter::from_fn(move || {
        while let Some(byte) = bytes.get(at) {
            at += 1;
            match byte {
                b'{' => {
                    open.push(Open::Object);
                    name = None;
                }
                b'[' => open.push(Open::List(name)),
                b'}' | b']' => {
                    open.pop();
                    name = listed(&open);
                }
                b',' => name = listed(&open),
                b'"' => {
                    let from = at;
                    let to = closing(bytes, from);
                    at = to + 1;
                    let raw = &line[from..to];
                    let is_name = matches!(open.last(), Some(Open::Object)) && name.is_none();
                    let quoted = Quoted {
                        raw,
                        at: from,
                        name,
                        in_list: matches!(open.last(), Some(Open::List(_))),
                    };
                    if is_name {
                        name = Some(raw);
                    }
                    return Some(quoted);
                }
                _ => {}
            }
        }
        None
    }))
}

fn listed<'a>(open: &[Open<'a>]) -> Option<&'a str> {
    match open.last() {
        Some(Open::List(name)) => *name,
        _ => None,
    }
}

/// Where the quote is that ends the string.
fn closing(bytes: &[u8], from: usize) -> usize {
    let mut at = from;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'"' => return at,
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
    bytes.len()
}

impl<'a> Quoted<'a> {
    pub(super) fn text(&self) -> Cow<'a, str> {
        unescaped(self.raw)
    }

    /// All inputs to the rules, except the byte offset in the original line.
    /// Compare only the part of a name we inspect, even in a very long list.
    pub(super) fn context(&self) -> (&'a str, Option<&'a str>, bool) {
        (self.raw, self.name.map(suffix), self.in_list)
    }

    /// What is secret in it, by itself and by the name of its field.
    pub(super) fn marked(&self, text: &str) -> Marked {
        let Some(name) = self.name.map(end_of_name) else {
            return marked(text);
        };
        let marks = Marks::of(&name);
        if marks.is_empty() || text.len() < SHORTEST {
            return marked(text);
        }
        let kind = more::field_kind(&name, marks, self.in_list);
        // Only a complete onod block has its own structure. Neither a
        // tag inside a credential nor a suffix after the close qualifies.
        if kind == more::Field::Vague
            && text.starts_with("<ono-assignment ")
            && text.split_once('\n').is_some_and(|(_, body)| {
                body.starts_with("Your current assignment in ono. It replaces any earlier one.\n")
            })
            && crate::context::behind_block(text) == Some("")
        {
            return marked(text);
        }
        // Keep the text rules for e.g. cookies and individual tokens in descriptions.
        // Only the JSON parser knows where a field ends, including embedded quotes.
        let before = format!("\"{name}\": \"");
        let mut found = marked(&format!("{before}{text}\""));
        for spans in [&mut found.old, &mut found.more] {
            spans.retain_mut(|span| {
                span.from = span.from.max(before.len()) - before.len();
                span.to = span.to.saturating_sub(before.len()).min(text.len());
                span.from < span.to
            });
        }
        more::field(kind, text, &mut found.more);
        found.vague_field = kind == more::Field::Vague && !more::strong_value(text);
        let alone = marked(text);
        found.old.extend(alone.old);
        found.more.extend(alone.more);
        found
    }

    pub(super) fn places(&self) -> Places<'a> {
        Places {
            raw: self.raw,
            begin: self.at,
            text: 0,
            at: 0,
        }
    }
}

fn suffix(raw: &str) -> &str {
    &raw[raw.ceil_char_boundary(raw.len().saturating_sub(NAME))..]
}

fn end_of_name(raw: &str) -> Cow<'_, str> {
    unescaped(suffix(raw))
}

/// Finds the places of a text in the line that it was read from. They have to be asked for in
/// order.
pub(super) struct Places<'a> {
    raw: &'a str,
    begin: usize,
    /// How far it has read, in the text and in `raw`.
    text: usize,
    at: usize,
}

impl Places<'_> {
    pub(super) fn of(&mut self, place: usize) -> usize {
        while self.text < place {
            let rest = &self.raw[self.at..];
            // No further than asked for, or each place would read all of the string.
            let near = rest.bytes().take(place - self.text);
            let plain = near.take_while(|b| *b != b'\\').count();
            if plain > 0 {
                self.text += plain;
                self.at += plain;
                continue;
            }
            let Some((char, length)) = escape(rest) else {
                break;
            };
            self.text += char.len_utf8();
            self.at += length;
        }
        self.begin + self.at
    }
}

fn unescaped(raw: &str) -> Cow<'_, str> {
    if !raw.contains('\\') {
        return Cow::Borrowed(raw);
    }
    let mut text = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(plain) = rest.find('\\') {
        text.push_str(&rest[..plain]);
        rest = &rest[plain..];
        let Some((char, length)) = escape(rest) else {
            break;
        };
        text.push(char);
        rest = &rest[length..];
    }
    text.push_str(rest);
    Cow::Owned(text)
}

/// The character that begins with this `\`, and how long it is in the line. Half of a
/// character, which some harnesses write when they cut a text, is a replacement for one.
fn escape(raw: &str) -> Option<(char, usize)> {
    let char = match raw.as_bytes().get(1)? {
        b'n' => '\n',
        b'r' => '\r',
        b't' => '\t',
        b'b' => '\u{8}',
        b'f' => '\u{c}',
        b'u' => {
            let unit = |at: usize| u32::from_str_radix(raw.get(at..at + 4)?, 16).ok();
            let one = unit(2)?;
            if let Some(char) = char::from_u32(one) {
                return Some((char, 6));
            }
            let other = raw[6..].starts_with("\\u").then(|| unit(8)).flatten();
            let units = [one, other.unwrap_or(0)].map(|unit| unit as u16);
            // One that is no pair gives an error first, and is half of a character.
            let pair = char::decode_utf16(units).next().and_then(Result::ok);
            return Some(pair.map_or((char::REPLACEMENT_CHARACTER, 6), |char| (char, 12)));
        }
        other => char::from(*other),
    };
    Some((char, 2))
}
