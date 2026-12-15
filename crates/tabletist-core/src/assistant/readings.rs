//! The readings a person picked when a request read two ways: kept per
//! saved connection and sent with its later requests, so the assistant
//! does not ask again. They are the person's choices, never values read
//! from the database.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The most readings a connection keeps: a new one past it drops the
/// oldest. Every request of the connection carries them all.
pub const LIMIT: usize = 50;

/// One pick: the request's words and the column they were read as.
/// `Debug` is written by hand and prints no text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    pub phrase: String,
    pub reading: String,
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reading")
            .field("phrase_bytes", &self.phrase.len())
            .field("reading_bytes", &self.reading.len())
            .finish()
    }
}

/// Whether `a` and `b` are the same phrase: case and the space around
/// them aside.
pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Keeps `new`, trimmed, in place of a reading of the same phrase, last.
pub fn remember(kept: &mut Vec<Reading>, new: Reading) {
    let new = Reading {
        phrase: new.phrase.trim().to_owned(),
        reading: new.reading.trim().to_owned(),
    };
    kept.retain(|old| !same(&old.phrase, &new.phrase));
    kept.push(new);
    if kept.len() > LIMIT {
        let over = kept.len() - LIMIT;
        kept.drain(..over);
    }
}

/// Forgets the reading of `phrase`. Whether there was one.
pub fn forget(kept: &mut Vec<Reading>, phrase: &str) -> bool {
    let before = kept.len();
    kept.retain(|old| !same(&old.phrase, phrase));
    kept.len() != before
}

/// What goes before the request in the user message. Empty when there
/// are none.
pub fn said(kept: &[Reading]) -> String {
    if kept.is_empty() {
        return String::new();
    }
    let mut text = String::from("Known readings:\n");
    for reading in kept {
        text.push_str(&format!(
            "- \"{}\" means {}\n",
            reading.phrase, reading.reading
        ));
    }
    text.push('\n');
    text
}

/// Each connection's readings, by its id.
pub type Kept = BTreeMap<String, Vec<Reading>>;
/// The file's other values, as it had them: a newer version may have
/// written them.
pub type Unread = BTreeMap<String, serde_json::Value>;

/// The file's values this version reads, and the others kept aside.
pub fn from_file(file: Unread) -> (Kept, Unread) {
    let mut kept = Kept::new();
    let mut unread = Unread::new();
    for (id, value) in file {
        match serde_json::from_value::<Vec<Reading>>(value.clone()) {
            // Through `remember`, as a pick would be: trimmed, one per
            // phrase, the newest `LIMIT`.
            Ok(readings) => {
                let mut list = Vec::new();
                for reading in readings {
                    remember(&mut list, reading);
                }
                kept.insert(id, list);
            }
            Err(_) => {
                unread.insert(id, value);
            }
        }
    }
    (kept, unread)
}

/// The file's contents on their way to be saved. `Debug` prints how many
/// connections it holds, no words.
#[derive(Clone, PartialEq)]
pub struct File(pub Unread);

impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("File").field(&self.0.len()).finish()
    }
}

/// The file as it is written: `unread` as it was, `kept` over it.
pub fn to_file(kept: &Kept, unread: &Unread) -> Unread {
    let mut file = unread.clone();
    for (id, readings) in kept {
        if !readings.is_empty() {
            file.insert(id.clone(), serde_json::json!(readings));
        }
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(phrase: &str, reading: &str) -> Reading {
        Reading {
            phrase: phrase.into(),
            reading: reading.into(),
        }
    }

    #[test]
    fn a_new_pick_for_the_same_phrase_replaces_the_old() {
        let mut kept = vec![read("published", "book_editions.created_at")];
        remember(&mut kept, read(" Published ", "book_editions.published_on"));
        assert_eq!(kept, vec![read("Published", "book_editions.published_on")]);
    }

    #[test]
    fn past_the_limit_the_oldest_goes() {
        let mut kept: Vec<Reading> = (0..LIMIT).map(|n| read(&format!("p{n}"), "t.c")).collect();
        remember(&mut kept, read("new", "t.d"));
        assert_eq!(kept.len(), LIMIT);
        assert_eq!(kept[0].phrase, "p1");
        assert_eq!(kept.last().unwrap().phrase, "new");
    }

    #[test]
    fn forgetting_matches_the_phrase_whatever_its_case() {
        let mut kept = vec![read("published", "a.b"), read("this year", "c.d")];
        assert!(forget(&mut kept, "PUBLISHED"));
        assert_eq!(kept, vec![read("this year", "c.d")]);
        assert!(!forget(&mut kept, "nothing"));
    }

    #[test]
    fn the_text_sent_names_each_reading_and_none_says_nothing() {
        assert_eq!(said(&[]), "");
        assert_eq!(
            said(&[read("published", "book_editions.published_on")]),
            "Known readings:\n- \"published\" means book_editions.published_on\n\n"
        );
    }

    #[test]
    fn a_file_keeps_the_newest_readings_up_to_the_limit() {
        let many: Vec<Reading> = (0..LIMIT + 3)
            .map(|n| read(&format!("p{n}"), "t.c"))
            .collect();
        let file = Unread::from([("c1".to_owned(), serde_json::json!(many))]);
        let (kept, _) = from_file(file);
        assert_eq!(kept["c1"].len(), LIMIT);
        assert_eq!(kept["c1"][0].phrase, "p3");
    }

    #[test]
    fn a_file_value_this_version_cannot_read_is_kept_aside() {
        let file: std::collections::BTreeMap<String, serde_json::Value> = serde_json::from_str(
            r#"{"a":[{"phrase":"p","reading":"t.c"}],"b":"from a newer version"}"#,
        )
        .unwrap();
        let (read_back, unread) = from_file(file);
        assert_eq!(read_back["a"], vec![read("p", "t.c")]);
        assert!(unread.contains_key("b"));
        let written = to_file(&read_back, &unread);
        assert_eq!(written["b"], "from a newer version");
        assert_eq!(written["a"][0]["reading"], "t.c");
    }

    #[test]
    fn debug_prints_no_words() {
        let shown = format!("{:?}", read("secret words", "secret.column"));
        assert!(!shown.contains("secret"), "{shown}");
    }
}
