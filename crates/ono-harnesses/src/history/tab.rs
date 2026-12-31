//! What a transcript of Claude Code says of the tab that wrote it, before the tab is closed
//! (RFD 0014, section 4). The format is not documented (seen with 2.1.358), so a line that
//! cannot be read is an error, and never the same as one that says nothing.
use super::lines::{Forward, last_end};
use serde::{Deserialize, de::IgnoredAny};
use std::{fmt, fs::File, io};

/// Something a person chose in the tab that ends with its process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Model,
    Effort,
    Directory,
    Permission,
}
impl Choice {
    const COMMANDS: [(&str, Self); 3] = [
        ("<command-name>/model</command-name>", Self::Model),
        ("<command-name>/effort</command-name>", Self::Effort),
        ("<command-name>/add-dir</command-name>", Self::Directory),
    ];

    /// `text` is that of an entry of type `user`. A prompt that only quotes a command does
    /// not begin like one.
    fn made_by(text: &str) -> Option<Self> {
        let text = text.trim_start();
        if !text.starts_with("<command-") {
            return None;
        }
        let made = Self::COMMANDS.iter().find(|(name, _)| text.contains(name));
        made.map(|(_, choice)| *choice)
    }
}
impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Model => "the model was changed in the tab with /model",
            Self::Effort => "the effort was changed in the tab with /effort",
            Self::Directory => "a directory was added in the tab with /add-dir",
            Self::Permission => "a permission was granted for the session",
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    subtype: Option<String>,
    message: Option<Message>,
    permission_decision: Option<Permission>,
    compact_metadata: Option<Compacted>,
}
#[derive(Deserialize)]
struct Message {
    content: Option<Content>,
    model: Option<String>,
    usage: Option<Usage>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
    Other(IgnoredAny),
}
#[derive(Deserialize)]
struct Block {
    text: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Permission {
    grant_scope: Option<String>,
    rule_source: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compacted {
    post_tokens: Option<u64>,
}
#[derive(Deserialize)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}
impl Usage {
    fn total(&self) -> u64 {
        [
            self.cache_creation_input_tokens,
            self.cache_read_input_tokens,
            self.output_tokens,
        ]
        .into_iter()
        .fold(self.input_tokens, u64::saturating_add)
    }
}

/// What Claude Code writes in place of a reply when the service gave none.
const NO_MODEL: &str = "<synthetic>";

/// One file from a place on, as far as it has been read. Reading on costs only what is new.
#[derive(Debug, Clone)]
pub struct OwnLines {
    /// The beginning of the first line that is not read yet.
    at: u64,
    /// Where the first and the last entry of type `assistant` end.
    replies: Option<(u64, u64)>,
    choice: Option<Choice>,
    context: Option<u64>,
}

impl OwnLines {
    /// The line that `begin` is in the middle of counts as the tab's.
    pub fn from(file: &File, begin: u64) -> io::Result<Self> {
        if begin > file.metadata()?.len() {
            return Err(damaged("it has become shorter"));
        }
        Ok(Self {
            at: last_end(file, 0, begin)?,
            replies: None,
            choice: None,
            context: None,
        })
    }

    /// Reads up to the end of the file. After an error it must not be asked anything.
    pub fn read_on(&mut self, file: &File) -> io::Result<()> {
        let length = file.metadata()?.len();
        if length < self.at {
            return Err(damaged("it has become shorter"));
        }
        if last_end(file, self.at, length)? != length {
            return Err(damaged("its last line is not complete"));
        }
        let mut lines = Forward::new(file, self.at, length);
        while let Some(line) = lines.next()? {
            let text = line.text.ok_or_else(|| damaged("a line is too long"))?;
            let end = line.end;
            if !text.is_empty() {
                let entry = serde_json::from_slice(text)
                    .map_err(|e| damaged(&format!("a line cannot be read: {e}")))?;
                self.take(entry, end);
            }
            self.at = end;
        }
        Ok(())
    }

    fn take(&mut self, entry: Entry, end: u64) {
        let session = Some("session");
        if let Some(granted) = entry.permission_decision
            && (granted.grant_scope.as_deref() == session
                || granted.rule_source.as_deref() == session)
        {
            self.choice.get_or_insert(Choice::Permission);
        }
        match (entry.kind.as_str(), entry.message) {
            ("assistant", message) => {
                let first = self.replies.map_or(end, |(first, _)| first);
                self.replies = Some((first, end));
                let real = message.filter(|m| m.model.as_deref() != Some(NO_MODEL));
                if let Some(usage) = real.and_then(|m| m.usage) {
                    self.context = Some(usage.total());
                }
            }
            ("user", Some(message)) => {
                let made = match &message.content {
                    Some(Content::Text(text)) => Choice::made_by(text),
                    Some(Content::Blocks(blocks)) => {
                        let mut texts = blocks.iter().filter_map(|b| b.text.as_deref());
                        texts.find_map(Choice::made_by)
                    }
                    Some(Content::Other(_)) | None => None,
                };
                self.choice = self.choice.or(made);
            }
            ("system", _) if entry.subtype.as_deref() == Some("compact_boundary") => {
                // Without its size the one before it stands, which is no smaller.
                let size = entry.compact_metadata.and_then(|c| c.post_tokens);
                self.context = size.or(self.context);
            }
            _ => {}
        }
    }

    /// Whether the agent has written a reply up to `place`.
    pub fn replied_by(&self, place: u64) -> bool {
        self.replies.is_some_and(|(first, _)| first <= place)
    }
    /// Whether any of a reply is behind `place`.
    pub fn replied_after(&self, place: u64) -> bool {
        self.replies.is_some_and(|(_, last)| last > place)
    }
    pub fn choice(&self) -> Option<Choice> {
        self.choice
    }
    /// How many tokens the conversation has, as of the last reply or compaction.
    pub fn context(&self) -> Option<u64> {
        self.context
    }
}

fn damaged(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Transcript(std::path::PathBuf, File);
    impl Transcript {
        fn new(name: &str) -> Self {
            let id = std::process::id();
            let path = std::env::temp_dir().join(format!("ono-own-lines-{name}-{id}"));
            let file = File::options()
                .create_new(true)
                .append(true)
                .read(true)
                .open(&path)
                .unwrap();
            Self(path, file)
        }
        /// Where the file ends then.
        fn add(&mut self, text: &str) -> u64 {
            self.1.write_all(text.as_bytes()).unwrap();
            self.1.metadata().unwrap().len()
        }
        fn read(&self, from: u64) -> io::Result<OwnLines> {
            let mut own = OwnLines::from(&self.1, from)?;
            own.read_on(&self.1).map(|()| own)
        }
    }
    impl Drop for Transcript {
        fn drop(&mut self) {
            std::fs::remove_file(&self.0).unwrap();
        }
    }

    fn reply(tokens: u64) -> String {
        format!(
            "{{\"type\":\"assistant\",\"message\":{{\"model\":\"m\",\"content\":[{{\"type\":\
             \"text\",\"text\":\"ok\"}}],\"usage\":{{\"input_tokens\":1,\
             \"cache_read_input_tokens\":{},\"output_tokens\":2}}}}}}\n",
            tokens - 3
        )
    }
    fn said(text: &str) -> String {
        format!("{{\"type\":\"user\",\"message\":{{\"content\":\"{text}\"}}}}\n")
    }

    #[test]
    fn a_reply_counts_by_where_it_ends() {
        let mut file = Transcript::new("replies");
        let begin = file.add(&reply(10));
        let prompted = file.add(&said("go on"));
        let place = file.add(&reply(20));
        let mut own = file.read(begin).unwrap();
        assert!(own.replied_by(place) && !own.replied_by(prompted));
        assert!(!own.replied_after(place));
        // One that the place is in the middle of is not finished there.
        assert!(own.replied_after(place - 1));

        file.add("{\"type\":\"attachment\"}\n");
        own.read_on(&file.1).unwrap();
        assert!(!own.replied_after(place));
        file.add(&reply(30));
        own.read_on(&file.1).unwrap();
        assert!(own.replied_after(place));
        assert_eq!(own.context(), Some(30));
    }

    #[test]
    fn a_line_that_the_tabs_part_begins_in_is_its_own() {
        let mut file = Transcript::new("begin");
        let first = file.add(&said("before"));
        file.add(&said("<command-name>/model</command-name>"));
        for begin in [first, first + 1] {
            let own = file.read(begin).unwrap();
            assert_eq!(own.choice(), Some(Choice::Model), "{begin}");
        }
        let end = file.1.metadata().unwrap().len();
        assert_eq!(file.read(end).unwrap().choice(), None);
    }

    #[test]
    fn each_choice_is_found_and_a_text_about_one_is_none() {
        let granted = |what: &str| {
            format!(
                "{{\"type\":\"user\",\"permissionDecision\":{{{what},\"decision\":\"accept\"}}}}\n"
            )
        };
        let blocks = "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\
                      \"<command-message>effort</command-message><command-name>/effort</command-name>\"}]}}\n";
        for (at, (line, choice)) in [
            (said("<command-name>/model</command-name>\\n  <command-args>x</command-args>"), Some(Choice::Model)),
            (blocks.to_owned(), Some(Choice::Effort)),
            (said("<command-name>/add-dir</command-name>"), Some(Choice::Directory)),
            (granted("\"grantScope\":\"session\""), Some(Choice::Permission)),
            (granted("\"ruleSource\":\"session\""), Some(Choice::Permission)),
            (granted("\"grantScope\":\"once\",\"ruleSource\":\"userSettings\""), None),
            (said("<command-name>/clear</command-name>"), None),
            (said("What does <command-name>/model</command-name> do?"), None),
            ("{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"tool_result\",\"content\":\"<command-name>/model</command-name>\"}]}}\n".into(), None),
        ].into_iter().enumerate() {
            let mut file = Transcript::new(&format!("choice-{at}"));
            file.add(&line);
            assert_eq!(file.read(0).unwrap().choice(), choice, "{line}");
        }
    }

    #[test]
    fn a_compaction_makes_the_conversation_smaller_and_no_reply() {
        let mut file = Transcript::new("compaction");
        let place = file.add(&reply(400_000));
        assert_eq!(file.read(0).unwrap().context(), Some(400_000));
        file.add("{\"type\":\"system\",\"subtype\":\"compact_boundary\",\"compactMetadata\":{\"postTokens\":21000}}\n");
        file.add(
            "{\"type\":\"user\",\"isCompactSummary\":true,\"message\":{\"content\":\"so far\"}}\n",
        );
        let own = file.read(0).unwrap();
        assert_eq!(own.context(), Some(21_000));
        assert!(!own.replied_after(place));
        // What stands there for a reply that never came has no size, and is an entry.
        file.add("{\"type\":\"assistant\",\"message\":{\"model\":\"<synthetic>\",\"usage\":{\"input_tokens\":0}}}\n");
        let own = file.read(0).unwrap();
        assert_eq!(own.context(), Some(21_000));
        assert!(own.replied_after(place));
    }

    #[test]
    fn what_cannot_be_read_is_an_error() {
        for (at, broken) in ["not json\n", "{\"type\":\"user\"}", "{\"no\":\"type\"}\n"]
            .into_iter()
            .enumerate()
        {
            let mut file = Transcript::new(&format!("broken-{at}"));
            file.add(&reply(10));
            file.add(broken);
            assert!(file.read(0).is_err(), "{broken}");
        }
        let mut file = Transcript::new("shorter");
        let end = file.add(&reply(10));
        assert!(file.read(end + 1).is_err());
        let mut own = file.read(0).unwrap();
        file.1.set_len(0).unwrap();
        assert!(own.read_on(&file.1).is_err());
    }
}
