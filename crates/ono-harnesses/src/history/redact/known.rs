//! Secrets that are looked for where nothing marks them.

use super::{
    Span,
    more::{has_digit, is_usual, is_whole},
};

use std::{
    collections::{BTreeMap, VecDeque},
    sync::OnceLock,
};

/// A shorter one is never looked for: its letters come up by chance.
const LEAST: usize = 8;
/// A value can span a whole line. Do not keep a trie node per byte for such
/// values. Each byte budget permits at most 16 of these.
const LARGE: usize = 1024 * 1024;

#[derive(Clone, Copy)]
struct Secret {
    rule: &'static str,
    anywhere: bool,
}

#[derive(Default)]
pub(super) struct Known {
    words: BTreeMap<String, Secret>,
    large: BTreeMap<String, Secret>,
    // Gather many times, then search the same set in every string of the session.
    search: OnceLock<Search>,
}

impl Known {
    pub(super) fn count(&self) -> usize {
        self.words.len() + self.large.len()
    }

    pub(super) fn has(&self, secret: &str) -> bool {
        self.words.contains_key(secret) || self.large.contains_key(secret)
    }

    pub(super) fn add(&mut self, secret: &str, rule: &'static str, anywhere: bool) {
        if secret.len() < LEAST {
            return;
        }
        let words = if secret.len() >= LARGE {
            &mut self.large
        } else {
            &mut self.words
        };
        if let Some(old) = words.get_mut(secret) {
            if old.anywhere || !anywhere {
                return;
            }
            old.anywhere = true;
        } else {
            words.insert(secret.to_owned(), Secret { rule, anywhere });
        }
        self.search.take();
    }

    pub(super) fn find(&self, text: &str) -> Vec<Span> {
        if text.len() < LEAST {
            return vec![];
        }
        let mut spans = if self.words.is_empty() {
            vec![]
        } else {
            self.search
                .get_or_init(|| Search::new(&self.words))
                .find(text)
        };
        for (word, &secret) in &self.large {
            if word.len() <= text.len() {
                spans.extend(find_large(text, word, secret));
            }
        }
        if !spans.is_empty() && text.contains("<ono-assignment ") {
            keep_tags(text, &mut spans);
        }
        spans
    }
}

// A credential can coincide with a nonce, a revision or even a whole tag.
// Only a match wholly inside a pair of real tags is structural. Direct
// redactions and copies of the credential outside the tags still apply.
fn keep_tags(text: &str, spans: &mut Vec<Span>) {
    let mut tags = Vec::new();
    let mut opening = None;
    let mut end = 0;
    for piece in text.split_inclusive('>') {
        end += piece.len();
        let Some(at) = piece.rfind('<') else { continue };
        let tag = &piece[at..];
        let start = end - tag.len();
        if tag.starts_with("<ono-assignment ") {
            opening = Some(start..end);
        } else if tag.starts_with("</ono-assignment")
            && let Some(open) = opening.take()
        {
            // Hook output is itself JSON inside a JSON string.
            let pair = format!("{}\n{tag}", &text[open.clone()]).replace("\\\"", "\"");
            if crate::context::behind_block(&pair) == Some("") {
                tags.push(open);
                tags.push(start..end);
            }
        }
    }
    spans.retain(|span| {
        let i = tags.partition_point(|tag| tag.end <= span.from);
        !tags
            .get(i)
            .is_some_and(|tag| tag.start <= span.from && span.to <= tag.end)
    });
}

/// Most very large values occur only once. If there are more, use the
/// Knuth-Morris-Pratt prefix table to catch overlaps in linear time. Only
/// one such table is in memory at a time, and it never stays in the session.
fn find_large(text: &str, word: &str, secret: Secret) -> Vec<Span> {
    let Some(first) = text.find(word) else {
        return vec![];
    };
    let mut spans = vec![];
    let bytes = word.as_bytes();
    let mut record = |from: usize| {
        if secret.anywhere || is_whole(text, word, from) {
            push(&mut spans, from, from + bytes.len(), secret.rule);
        }
    };
    record(first);
    if first + bytes.len() == text.len() || text.rfind(word) == Some(first) {
        return spans;
    }
    let mut prefix = vec![0; bytes.len()];
    let advance = |mut length: usize, byte: u8, prefix: &[usize]| {
        while length > 0 && bytes[length] != byte {
            length = prefix[length - 1];
        }
        length + usize::from(bytes[length] == byte)
    };
    for i in 1..bytes.len() {
        prefix[i] = advance(prefix[i - 1], bytes[i], &prefix);
    }
    let overlap = prefix[bytes.len() - 1];
    let mut length = overlap;
    for (offset, byte) in text[first + bytes.len()..].bytes().enumerate() {
        length = advance(length, byte, &prefix);
        if length == bytes.len() {
            record(first + offset + 1);
            length = overlap;
        }
    }
    spans
}

/// Ends arrive in order, starts need not. A later match can join several.
fn push(spans: &mut Vec<Span>, mut from: usize, to: usize, mut rule: &'static str) {
    while let Some(last) = spans.last().filter(|last| last.to > from) {
        if last.from < from {
            from = last.from;
            rule = last.rule;
        }
        spans.pop();
    }
    spans.push(Span {
        from,
        to,
        rule,
        named: false,
    });
}

/// Aho-Corasick. Each prefix has a link to its longest proper suffix that is also a
/// prefix. Following one costs a byte already read, even on a repeated common prefix.
#[derive(Default)]
struct Node {
    fallback: usize,
    // The first child is always the next node in storage. Only forks need a map.
    next: Option<u8>,
    fork: bool,
    // Longest secret ending here, including those reached by fallback. Zero means none.
    hit: usize,
}

struct Hit {
    length: usize,
    secret: Secret,
    whole: usize,
    anywhere: usize,
}

struct Search {
    nodes: Vec<Node>,
    forks: BTreeMap<(usize, u8), usize>,
    hits: Vec<Hit>,
    // Most bytes are read at the root.
    first: [usize; 256],
}

impl Search {
    fn new(words: &BTreeMap<String, Secret>) -> Self {
        let mut search = Self {
            nodes: vec![Node::default()],
            forks: BTreeMap::new(),
            hits: vec![],
            first: [0; 256],
        };
        let mut suffixes = vec![0; words.len()];
        for (word, &secret) in words {
            let mut at = 0;
            for byte in word.bytes() {
                if let Some(child) = search.child(at, byte) {
                    at = child;
                    continue;
                }
                let child = search.nodes.len();
                if at == 0 {
                    search.first[usize::from(byte)] = child;
                } else if child == at + 1 {
                    search.nodes[at].next = Some(byte);
                } else {
                    search.nodes[at].fork = true;
                    search.forks.insert((at, byte), child);
                }
                search.nodes.push(Node::default());
                at = child;
            }
            search.hits.push(Hit {
                length: word.len(),
                secret,
                whole: 0,
                anywhere: 0,
            });
            search.nodes[at].hit = search.hits.len();
        }
        // By depth, so every shorter suffix already knows its own links.
        let mut queue: VecDeque<_> = search.first.into_iter().filter(|&n| n != 0).collect();
        while let Some(at) = queue.pop_front() {
            let node = &search.nodes[at];
            let first = node.next.map(|byte| (byte, at + 1));
            let others = node.fork.then(|| search.forks.range((at, 0)..=(at, 255)));
            let others = others.into_iter().flatten().map(|(&(_, b), &to)| (b, to));
            for (byte, child) in first.into_iter().chain(others) {
                let fallback = search.step(search.nodes[at].fallback, byte);
                let shorter = search.nodes[fallback].hit;
                search.nodes[child].fallback = fallback;
                match search.nodes[child].hit {
                    0 => search.nodes[child].hit = shorter,
                    hit => suffixes[hit - 1] = shorter,
                }
                queue.push_back(child);
            }
        }
        // When many phrases end at the same byte, do not try every suffix
        // there. Their starts are already known inside the longest match.
        // Even a '\n' crossing its start would put the longest at a word
        // boundary too. All suffixes share the same end boundary.
        for (i, word) in words.keys().enumerate() {
            let mut suffix = suffixes[i];
            while suffix != 0 {
                let hit = &search.hits[suffix - 1];
                if hit.secret.anywhere {
                    search.hits[i].anywhere = suffix;
                    break;
                }
                let from = word.len() - hit.length;
                if search.hits[i].whole == 0 && is_whole(word, &word[from..], from) {
                    search.hits[i].whole = suffix;
                }
                suffix = suffixes[suffix - 1];
            }
        }
        search
    }

    fn child(&self, at: usize, byte: u8) -> Option<usize> {
        if at == 0 {
            let child = self.first[usize::from(byte)];
            return (child != 0).then_some(child);
        }
        let node = &self.nodes[at];
        if node.next == Some(byte) {
            Some(at + 1)
        } else if node.fork {
            self.forks.get(&(at, byte)).copied()
        } else {
            None
        }
    }

    fn step(&self, mut at: usize, byte: u8) -> usize {
        while at != 0 {
            if let Some(child) = self.child(at, byte) {
                return child;
            }
            at = self.nodes[at].fallback;
        }
        self.first[usize::from(byte)]
    }

    fn find(&self, text: &str) -> Vec<Span> {
        let mut spans: Vec<Span> = vec![];
        let mut at = 0;
        for (offset, byte) in text.bytes().enumerate() {
            at = self.step(at, byte);
            let hit = self.nodes[at].hit;
            if hit == 0 {
                continue;
            }
            let longest = &self.hits[hit - 1];
            for candidate in [hit, longest.whole, longest.anywhere] {
                if candidate == 0 {
                    continue;
                }
                let found = &self.hits[candidate - 1];
                let to = offset + 1;
                let from = to - found.length;
                if !found.secret.anywhere && !is_whole(text, &text[from..to], from) {
                    continue;
                }
                push(&mut spans, from, to, found.secret.rule);
                break;
            }
        }
        spans
    }
}

/// Whether a secret of one line is looked for in all others. Without a digit it can be a
/// word that others need, as in `password: something`.
pub(super) fn is_for_all(secret: &str) -> bool {
    has_digit(secret)
        || (!is_usual(secret)
            && secret.chars().count() >= 12
            && secret.contains(|c: char| !c.is_alphabetic()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(known: &Known, text: &'a str) -> Vec<&'a str> {
        let spans = known.find(text);
        spans.iter().map(|span| &text[span.from..span.to]).collect()
    }

    #[test]
    fn of_secrets_that_begin_alike_the_longest_is_found() {
        let mut known = Known::default();
        let long = format!("abcdefgh1{}", "x1".repeat(100));
        for secret in [
            "abcdefgh1",
            "abcdefgh123",
            "abcdefgh1234z",
            "abcdefgh2",
            &long,
        ] {
            known.add(secret, "named-secret", true);
        }
        assert_eq!(found(&known, "abcdefgh1234"), ["abcdefgh123"]);
        assert_eq!(found(&known, "abcdefgh1234zz"), ["abcdefgh1234z"]);
        assert_eq!(
            found(&known, "abcdefgh12abcdefgh2"),
            ["abcdefgh1", "abcdefgh2"]
        );
        assert_eq!(
            found(&known, &format!("é{long}é")).last(),
            Some(&long.as_str())
        );
        // Its beginning is another secret, and the rest of it is not there.
        assert_eq!(found(&known, &long[..long.len() - 1]), ["abcdefgh1"]);
        assert!(found(&known, "abcdefgh abcdefg").is_empty());
        assert!(found(&known, "abcdefg").is_empty());
    }

    #[test]
    fn very_large_values_keep_overlaps_and_respect_word_boundaries() {
        let mut known = Known::default();
        let word = "a1".repeat(LARGE / 2);
        let phrase = "horse-".repeat(LARGE / 6 + 1);
        known.add(&word, "cookie", true);
        known.add(&phrase, "named-secret", false);
        known.add("swordfish", "cookie", false);
        let overlap = format!("{word}a1");
        let text = format!("x{phrase} {overlap} {phrase} swordfish");
        let mut matches = found(&known, &text);
        matches.sort_unstable();
        assert_eq!(matches, [overlap.as_str(), phrase.as_str(), "swordfish"]);
    }

    #[test]
    fn long_overlaps_are_hidden_even_after_the_first_search() {
        let mut known = Known::default();
        let word = "a1".repeat(80);
        known.add(&word, "named-secret", true);
        let overlap = format!("{word}a1");
        assert_eq!(found(&known, &overlap), [overlap.as_str()]);
        let longer = format!("{word}-end");
        known.add(&longer, "cookie", false);
        assert_eq!(found(&known, &longer), [longer.as_str()]);
        assert_eq!(found(&known, &format!("{longer}s")), [word.as_str()]);
    }

    #[test]
    fn secrets_that_overlap_are_taken_out_to_the_last_ones_end() {
        let mut known = Known::default();
        known.add("aaaa1111bbbb", "named-secret", true);
        known.add("1111bbbb2222", "named-secret", true);
        assert_eq!(found(&known, "x aaaa1111bbbb2222 x"), ["aaaa1111bbbb2222"]);
    }

    #[test]
    fn a_later_end_can_cover_several_earlier_matches() {
        let mut known = Known::default();
        for value in ["aaaa1111", "bbbb2222", "1111 gap bbbb2222é"] {
            known.add(value, "cookie", true);
        }
        let text = "aaaa1111 gap bbbb2222é";
        assert_eq!(found(&known, text), [text]);
    }

    #[test]
    fn a_suffix_can_still_match_when_the_longest_word_cannot() {
        let mut known = Known::default();
        known.add("two-sword-fishes", "cookie", false);
        known.add("sword-fishes", "cookie", false);
        assert_eq!(found(&known, "xtwo-sword-fishes"), ["sword-fishes"]);
        known.add("two-sword-fishes", "cookie", true);
        assert_eq!(found(&known, "xtwo-sword-fishes"), ["two-sword-fishes"]);
    }

    #[test]
    fn the_longest_suffix_depends_on_both_word_boundaries() {
        let mut known = Known::default();
        known.add("blue-seashells", "cookie", false);
        known.add("lue-seashells", "cookie", false);
        known.add("seashells", "cookie", false);
        known.add("eashells", "cookie", true);
        assert_eq!(found(&known, "blue-seashells"), ["blue-seashells"]);
        assert_eq!(found(&known, "xblue-seashells"), ["seashells"]);
        assert_eq!(found(&known, "xblue-seashellsy"), ["eashells"]);
    }

    #[test]
    fn a_word_is_not_found_inside_another_and_a_shorter_one_still_is() {
        let mut known = Known::default();
        known.add("sword-fishes", "named-secret", false);
        known.add("sword-fish", "named-secret", true);
        assert_eq!(found(&known, "my sword-fishes"), ["sword-fishes"]);
        assert_eq!(found(&known, "my sword-fishesx"), ["sword-fish"]);
    }
}
