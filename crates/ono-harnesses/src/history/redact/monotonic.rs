use super::{Secrets, line, merged, spans};

// A bit per original byte, including the exact source bytes of JSON escapes.
// Counting labels would miss a shorter replacement or an exposed repeat.
pub fn text_mask(text: &str) -> Vec<bool> {
    let mut hidden = vec![false; text.len()];
    for span in spans(text) {
        hidden[span.from..span.to].fill(true);
    }
    hidden
}

pub fn session_mask(lines: &[String; 2]) -> Vec<bool> {
    let mut secrets = Secrets::new();
    for line in lines {
        secrets.gather_line(line);
    }
    let mut hidden = Vec::new();
    for raw in lines {
        let mut bytes = vec![false; raw.len()];
        let mut expected = String::new();
        let mut cursor = 0;
        for string in line::strings(raw).unwrap() {
            let text = string.text();
            let found = secrets.spans(&text, string.marked(&text));
            let mut places = string.places();
            for (from, to, rule) in merged(&found) {
                let (from, to) = (places.of(from), places.of(to));
                bytes[from..to].fill(true);
                expected.push_str(&raw[cursor..from]);
                expected.push_str(&format!("[REDACTED:{rule}]"));
                cursor = to;
            }
        }
        let out = secrets.redact_line(raw);
        serde_json::from_str::<serde_json::Value>(&out).expect("redaction broke JSON");
        expected.push_str(&raw[cursor..]);
        assert_eq!(out, expected);
        hidden.extend(bytes);
    }
    hidden
}

#[test]
fn no_byte_hidden_by_main_or_the_reviewed_session_rules_becomes_visible() {
    use super::corpus::{Input, corpus};
    // The snapshots are generated from the actual two Git revisions. Ordinary
    // test runs need neither Git history nor a network connection.
    let masks = include_str!("baselines.txt")
        .lines()
        .flat_map(|row| {
            let (n, masks) = row.split_once(' ').unwrap();
            std::iter::repeat_n(masks, n.parse().unwrap())
        })
        .collect::<Vec<_>>();
    let cases = corpus();
    assert_eq!(cases.len(), masks.len());
    let mut misses = Vec::new();
    for (i, (case, masks)) in cases.iter().zip(masks).enumerate() {
        let now = match case {
            Input::Text(t) => text_mask(t),
            Input::Lines(lines) => session_mask(lines),
        };
        let (main, reviewed) = masks.split_once('|').unwrap();
        for (source, ranges) in [("main", main), ("1e81ebe", reviewed)] {
            for range in ranges.split(',').filter(|s| !s.is_empty()) {
                let (from, to) = range.split_once('-').unwrap();
                let from = from.parse::<usize>().unwrap();
                let to = to.parse::<usize>().unwrap();
                if now[from..to].contains(&false) {
                    misses.push((i, source, from, to, case));
                }
            }
        }
    }
    assert!(
        misses.is_empty(),
        "{} uncovered intervals, first ones (case, baseline, start, end, input): {:?}",
        misses.len(),
        &misses[..misses.len().min(12)]
    );
}
