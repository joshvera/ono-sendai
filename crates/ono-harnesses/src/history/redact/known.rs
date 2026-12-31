//! Secrets that are looked for where nothing marks them, all of them in one go.

use super::{
    Span,
    more::{has_digit, is_usual, is_whole},
};

/// A shorter one is never looked for: its letters come up by chance.
const LEAST: usize = 8;
/// How much of a secret the table has. Longer ones are only looked for in a text that has
/// their beginning. If the table had them whole, a text that repeats itself could make each
/// of its places cost as much as the longest secret.
const KEY: usize = 64;
/// Bits that say which 8 bytes a secret begins with.
const BITS: u32 = 16;

struct Key {
    /// The first bytes of a secret, or all of it.
    bytes: Vec<u8>,
    /// If a secret ends here: its rule, and whether it also counts inside a word.
    whole: Option<(&'static str, bool)>,
    /// Those that go on, in `Known::long`.
    longer: Vec<usize>,
}

struct Long {
    secret: String,
    rule: &'static str,
    anywhere: bool,
}

#[derive(Default)]
pub(super) struct Known {
    begins: Vec<u64>,
    /// In the order of their bytes.
    keys: Vec<Key>,
    long: Vec<Long>,
}

fn bit(bytes: &[u8]) -> Option<usize> {
    let first = u64::from_le_bytes(*bytes.first_chunk()?);
    Some((first.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (u64::BITS - BITS)) as usize)
}

impl Known {
    pub(super) fn has(&self, secret: &str) -> bool {
        let bytes = secret.as_bytes();
        let key = &bytes[..bytes.len().min(KEY)];
        let Ok(at) = self.keys.binary_search_by(|k| k.bytes.as_slice().cmp(key)) else {
            return false;
        };
        let key = &self.keys[at];
        if bytes.len() <= KEY {
            return key.whole.is_some();
        }
        key.longer.iter().any(|at| self.long[*at].secret == secret)
    }

    /// Anywhere, or only where it is no part of a longer word.
    pub(super) fn add(&mut self, secret: &str, rule: &'static str, anywhere: bool) {
        let bytes = secret.as_bytes();
        let Some(bit) = bit(bytes).filter(|_| bytes.len() >= LEAST) else {
            return;
        };
        if self.begins.is_empty() {
            self.begins = vec![0; 1 << (BITS - u64::BITS.ilog2())];
        }
        self.begins[bit / 64] |= 1 << (bit % 64);
        let key = &bytes[..bytes.len().min(KEY)];
        let at = match self.keys.binary_search_by(|k| k.bytes.as_slice().cmp(key)) {
            Ok(at) => at,
            Err(at) => {
                let key = Key {
                    bytes: key.to_vec(),
                    whole: None,
                    longer: vec![],
                };
                self.keys.insert(at, key);
                at
            }
        };
        let key = &mut self.keys[at];
        if bytes.len() <= KEY {
            let whole = key.whole.get_or_insert((rule, anywhere));
            whole.1 |= anywhere;
            return;
        }
        let same = key
            .longer
            .iter()
            .find(|at| self.long[**at].secret == secret);
        if let Some(at) = same {
            self.long[*at].anywhere |= anywhere;
            return;
        }
        key.longer.push(self.long.len());
        self.long.push(Long {
            secret: secret.to_owned(),
            rule,
            anywhere,
        });
    }

    /// Where they stand in the text. Those that overlap are one.
    pub(super) fn find(&self, text: &str) -> Vec<Span> {
        let bytes = text.as_bytes();
        let mut spans: Vec<Span> = vec![];
        if self.keys.is_empty() {
            return spans;
        }
        // Where the beginning of a long one stands first.
        let mut begun = vec![None; self.long.len()];
        for at in 0..(bytes.len() + 1).saturating_sub(LEAST) {
            let is_one = |bit: usize| self.begins[bit / 64] >> (bit % 64) & 1 == 1;
            if !bit(&bytes[at..]).is_some_and(is_one) {
                continue;
            }
            // The longest that stands here is enough, since it has the others in it.
            let mut near = &bytes[at..bytes.len().min(at + KEY)];
            while let Some(key) = self.longest(near) {
                for long in &key.longer {
                    begun[*long].get_or_insert(at);
                }
                let to = at + key.bytes.len();
                if let Some((rule, anywhere)) = key.whole
                    && (anywhere || is_whole(text, &text[at..to], at))
                {
                    push(&mut spans, at, to, rule);
                    break;
                }
                near = &near[..key.bytes.len() - 1];
            }
        }
        for (long, first) in self.long.iter().zip(begun) {
            let Some(first) = first else { continue };
            let mut found = vec![];
            for (at, secret) in text[first..].match_indices(&long.secret) {
                let from = first + at;
                if long.anywhere || is_whole(text, secret, from) {
                    push(&mut found, from, from + secret.len(), long.rule);
                }
            }
            spans.extend(found);
        }
        spans
    }

    /// The longest key that these bytes begin with.
    fn longest(&self, mut bytes: &[u8]) -> Option<&Key> {
        while bytes.len() >= LEAST {
            let behind = self
                .keys
                .partition_point(|key| key.bytes.as_slice() <= bytes);
            let key = &self.keys[behind.checked_sub(1)?];
            let same = key.bytes.iter().zip(bytes).take_while(|(a, b)| a == b);
            let same = same.count();
            if same == key.bytes.len() {
                return Some(key);
            }
            // One before it can only have what both of them begin with.
            bytes = &bytes[..same];
        }
        None
    }
}

fn push(spans: &mut Vec<Span>, from: usize, to: usize, rule: &'static str) {
    match spans.last_mut() {
        Some(last) if from < last.to => last.to = last.to.max(to),
        _ => spans.push(Span {
            from,
            to,
            rule,
            named: false,
        }),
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
    fn secrets_that_overlap_are_taken_out_to_the_last_ones_end() {
        let mut known = Known::default();
        known.add("aaaa1111bbbb", "named-secret", true);
        known.add("1111bbbb2222", "named-secret", true);
        assert_eq!(found(&known, "x aaaa1111bbbb2222 x"), ["aaaa1111bbbb2222"]);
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
