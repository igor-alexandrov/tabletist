use std::collections::BTreeSet;

use super::*;

fn scope(prefixes: &[&str]) -> Scope {
    let prefixes = prefixes
        .iter()
        .map(|prefix| Prefix::new(prefix.as_bytes().to_vec()).unwrap())
        .collect();
    Scope::new(Prefixes::new(prefixes).unwrap())
}

/// A server's keyspace: a step gives the next `step` names of all of it,
/// those that begin with what was asked, whatever the count said.
struct Keyspace {
    names: Vec<Vec<u8>>,
    step: usize,
    /// Each literal asked for, with its cursor.
    asked: Vec<(Vec<u8>, u64)>,
    /// Gives every name of a step, whatever was asked.
    careless: bool,
    /// The step that fails, by its place.
    fails_at: Option<usize>,
    takes: Duration,
    /// What each step says it read past: names that were asked for, and
    /// bytes.
    past: (u64, usize),
}

impl Keyspace {
    fn of(names: impl IntoIterator<Item = String>, step: usize) -> Self {
        Self {
            names: names.into_iter().map(String::into_bytes).collect(),
            step,
            asked: Vec::new(),
            careless: false,
            fails_at: None,
            takes: Duration::ZERO,
            past: (0, 0),
        }
    }
}

impl KeyReader for Keyspace {
    async fn scan(
        &mut self,
        literal: &[u8],
        _: Option<&Pattern>,
        cursor: u64,
        _: u32,
    ) -> Result<Step, ReadError> {
        tokio::time::sleep(self.takes).await;
        let at = self.asked.len();
        self.asked.push((literal.to_vec(), cursor));
        if self.fails_at == Some(at) {
            return Err(ReadError::Lost);
        }
        // A scope of its own, which admits what it is told to.
        let any = Scope::new(
            Prefixes::new(
                (0..32u8)
                    .map(|high| Prefix::new(vec![b'a' + high]).unwrap())
                    .collect(),
            )
            .unwrap(),
        );
        let from = cursor as usize;
        let to = (from + self.step).min(self.names.len());
        let found = self.names[from..to]
            .iter()
            .filter(|name| self.careless || name.starts_with(literal))
            .filter_map(|name| any.admit(name.clone()))
            .collect();
        let next = if to == self.names.len() { 0 } else { to as u64 };
        Ok(Step {
            next,
            keys: found,
            long: self.past.0,
            passed: self.past.1,
        })
    }

    async fn ttl(&mut self, _: &ScopedKey) -> Result<Ttl, ReadError> {
        Err(ReadError::Refused)
    }

    async fn inspect(&mut self, _: &ScopedKey, _: Option<Bounds>) -> Result<Inspected, ReadError> {
        Err(ReadError::Refused)
    }
}

fn bounds(keys: u32, steps: u32) -> PageBounds {
    PageBounds {
        keys,
        steps,
        until: Instant::now() + Duration::from_secs(5),
    }
}

fn names(page: &KeysPage) -> Vec<&str> {
    page.keys.iter().map(|named| named.key.as_str()).collect()
}

fn numbered(prefix: &str, many: usize) -> impl Iterator<Item = String> {
    (0..many).map(move |at| format!("{prefix}{at:04}"))
}

/// Every page of a listing, to its end.
async fn all(server: &mut Keyspace, scope: &Scope, bounds: PageBounds) -> Vec<KeysPage> {
    let mut listing = Listing::new(None);
    let mut pages = Vec::new();
    loop {
        let read = page(server, scope, &mut listing, bounds).await.unwrap();
        assert!(pages.len() < 500, "it never ends");
        let done = read.complete;
        assert_eq!(done, read.stopped.is_none());
        pages.push(read);
        if done {
            return pages;
        }
    }
}

#[tokio::test]
async fn names_past_the_page_are_carried_not_skipped() {
    // A step gives 30 names, whatever a page takes.
    let mut server = Keyspace::of(numbered("session:", 100), 30);
    let pages = all(&mut server, &scope(&["session:"]), bounds(7, 100)).await;
    let given: Vec<&str> = pages.iter().flat_map(names).collect();
    assert_eq!(given, numbered("session:", 100).collect::<Vec<_>>());
    assert_eq!(pages.len(), 15);
    for full in &pages[..14] {
        assert_eq!((full.keys.len(), full.stopped), (7, Some(Stopped::Page)));
    }
    // The server was asked for each step once.
    assert_eq!(server.asked.len(), 4);
}

#[tokio::test]
async fn an_empty_page_can_continue_and_the_last_is_complete() {
    let others = numbered("other:", 95);
    let mut server = Keyspace::of(others.chain(numbered("session:", 5)), 10);
    let pages = all(&mut server, &scope(&["session:"]), bounds(50, 3)).await;
    let sizes: Vec<_> = pages
        .iter()
        .map(|page| (page.keys.len(), page.stopped))
        .collect();
    assert_eq!(
        sizes,
        [
            (0, Some(Stopped::Work)),
            (0, Some(Stopped::Work)),
            (0, Some(Stopped::Work)),
            (5, None)
        ]
    );
    // A page that ends as the listing does says so, and no more is asked.
    let mut server = Keyspace::of(numbered("session:", 10), 10);
    let pages = all(&mut server, &scope(&["session:"]), bounds(10, 3)).await;
    assert_eq!(pages.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn time_ends_a_page_but_never_before_a_step() {
    let mut server = Keyspace::of(numbered("other:", 50), 10);
    server.takes = Duration::from_secs(2);
    let mut listing = Listing::new(None);
    let scope = scope(&["session:"]);
    let read = page(&mut server, &scope, &mut listing, bounds(5, 100))
        .await
        .unwrap();
    assert_eq!(read.stopped, Some(Stopped::Time));
    assert_eq!(server.asked.len(), 3);
    // Its time gone before it began: one step all the same.
    let late = PageBounds {
        until: Instant::now(),
        ..bounds(5, 100)
    };
    page(&mut server, &scope, &mut listing, late).await.unwrap();
    assert_eq!(server.asked.len(), 4);
    assert_eq!(server.asked[3].1, 30);
}

#[tokio::test]
async fn prefixes_are_walked_once_each_and_a_pattern_rules_some_out() {
    let everything = || {
        Keyspace::of(
            numbered("cart:", 12)
                .chain(numbered("queue:", 12))
                .chain(numbered("session:", 12)),
            100,
        )
    };
    let scope = scope(&["session:", "cart:"]);
    let mut server = everything();
    let pages = all(&mut server, &scope, bounds(100, 100)).await;
    assert_eq!(
        names(&pages[0]),
        numbered("cart:", 12)
            .chain(numbered("session:", 12))
            .collect::<Vec<_>>()
    );
    assert_eq!(server.asked.len(), 2);

    let mut server = everything();
    let pattern = Pattern::parse(b"session:000[13]").unwrap();
    let mut listing = Listing::new(Some(pattern));
    let read = page(&mut server, &scope, &mut listing, bounds(100, 100))
        .await
        .unwrap();
    assert_eq!(names(&read), ["session:0001", "session:0003"]);
    assert!(read.complete);
    // Only what the pattern can be under is asked for, by its beginning.
    assert_eq!(server.asked, [(b"session:000".to_vec(), 0)]);

    // Under no granted prefix: nothing is asked at all.
    let mut server = everything();
    let mut listing = Listing::new(Pattern::parse(b"queue:*"));
    let read = page(&mut server, &scope, &mut listing, bounds(100, 100))
        .await
        .unwrap();
    assert!(read.complete && read.keys.is_empty() && server.asked.is_empty());
}

#[tokio::test]
async fn a_name_comes_once_in_a_page() {
    let twice = numbered("session:", 4).chain(numbered("session:", 4));
    let mut server = Keyspace::of(twice, 4);
    let pages = all(&mut server, &scope(&["session:"]), bounds(100, 100)).await;
    assert_eq!(pages[0].keys.len(), 4);
}

#[tokio::test]
async fn a_reader_that_returns_too_much_is_checked_again() {
    let mut server = Keyspace::of(numbered("other:", 3).chain(numbered("session:", 3)), 100);
    server.careless = true;
    let pages = all(&mut server, &scope(&["session:"]), bounds(100, 100)).await;
    assert_eq!(
        names(&pages[0]),
        numbered("session:", 3).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_long_name_is_counted_and_a_page_fits_an_answer() {
    let long = |at: usize, bytes: usize| format!("session:{at:04}{}", "\u{1}".repeat(bytes - 12));
    let server = (0..200)
        .map(|at| long(at, MAX_NAME_BYTES))
        .chain((200..203).map(|at| long(at, MAX_NAME_BYTES + 1)))
        .chain([format!("other:{}", "x".repeat(MAX_NAME_BYTES))]);
    let mut server = Keyspace::of(server, 100);
    let pages = all(&mut server, &scope(&["session:"]), bounds(1000, 100)).await;
    // Each control character is six in JSON.
    assert!(pages.len() > 4);
    let given: BTreeSet<&str> = pages.iter().flat_map(names).collect();
    assert_eq!(given.len(), 200);
    assert_eq!(pages.iter().map(|page| page.long_names).sum::<u64>(), 3);
    for page in &pages {
        assert!(serde_json::to_vec(page).unwrap().len() < MAX_ANSWER_BYTES);
    }
}

#[tokio::test]
async fn a_page_reads_past_so_much_and_the_next_one_goes_on() {
    let mut server = Keyspace::of(numbered("session:", 60), 10);
    // Two steps' are under the limit, three are not.
    server.past = (2, MAX_SCAN_BYTES / 3 + 1);
    let pages = all(&mut server, &scope(&["session:"]), bounds(100, 100)).await;
    let told: Vec<_> = pages
        .iter()
        .map(|page| (page.keys.len(), page.stopped, page.long_names))
        .collect();
    assert_eq!(told, [(30, Some(Stopped::Work), 6), (30, None, 6)]);
}

#[tokio::test]
async fn a_failed_page_leaves_the_listing_it_was_given_to_be_read_again() {
    let mut server = Keyspace::of(numbered("session:", 60), 10);
    let scope = scope(&["session:"]);
    let mut listing = Listing::new(None);
    let first = page(&mut server, &scope, &mut listing, bounds(5, 100))
        .await
        .unwrap();
    // As a gateway does: a copy is continued.
    server.fails_at = Some(3);
    let mut copy = listing.clone();
    let failed = page(&mut server, &scope, &mut copy, bounds(100, 100)).await;
    assert_eq!(failed.unwrap_err(), ReadError::Lost);
    server.fails_at = None;
    let rest = page(&mut server, &scope, &mut listing, bounds(100, 100))
        .await
        .unwrap();
    let given: Vec<&str> = [&first, &rest].into_iter().flat_map(names).collect();
    assert_eq!(given, numbered("session:", 60).collect::<Vec<_>>());
}

fn cut(bytes: &[u8], length: u64) -> Cut {
    Cut {
        bytes: bytes.to_vec(),
        length,
    }
}

fn found(kind: KeyType, content: Content, whole: bool) -> serde_json::Value {
    let info = key_info(
        b"cart:9",
        Inspected::Found {
            length: Some(7),
            ttl: Ttl::Persistent,
            preview: Ok(Preview { content, whole }),
            kind,
        },
    );
    serde_json::to_value(info).unwrap()
}

use tabletist_db::redis::restricted::Preview;

#[test]
fn a_key_is_told_with_its_state_its_length_and_its_preview() {
    use serde_json::json;
    let pair = (cut(b"sku", 3), cut(b"b-17", 4));
    assert_eq!(
        found(KeyType::Hash, Content::Pairs(vec![pair.clone()]), false),
        json!({
            "key": "cart:9", "encoding": "utf8", "state": "persistent", "ttl_ms": null,
            "type": "hash", "length": 7, "length_unit": "fields",
            "preview": {"fields": [{
                "field": {"value": "sku", "encoding": "utf8"},
                "value": {"value": "b-17", "encoding": "utf8"},
            }]},
            "preview_complete": false, "preview_omitted": null,
        })
    );
    let part = |kind, content| found(kind, content, true)["preview"].clone();
    let one = json!({"value": "sku", "encoding": "utf8"});
    assert_eq!(
        part(KeyType::List, Content::Items(vec![cut(b"sku", 3)])),
        json!({"items": [one]})
    );
    assert_eq!(
        part(KeyType::Set, Content::Items(vec![cut(b"sku", 3)])),
        json!({"members": [one]})
    );
    assert_eq!(
        part(
            KeyType::ZSet,
            Content::Scored(vec![(cut(b"sku", 3), 1.5), (cut(b"sku", 3), f64::INFINITY)])
        ),
        json!({"scored": [{"member": one, "score": "1.5"}, {"member": one, "score": "inf"}]})
    );
    assert_eq!(
        part(
            KeyType::Stream,
            Content::Entries(vec![("7-0".into(), vec![pair])])
        ),
        json!({"entries": [{"id": "7-0", "fields": [{
            "field": one, "value": {"value": "b-17", "encoding": "utf8"},
        }]}]})
    );
    let missing = serde_json::to_value(key_info(b"cart:\xff", Inspected::Missing)).unwrap();
    assert_eq!(
        (&missing["key"], &missing["encoding"], &missing["state"]),
        (&json!("Y2FydDr/"), &json!("base64"), &json!("missing"))
    );
    assert_eq!(missing["type"], json!(null));
}

#[test]
fn a_cut_value_ends_before_a_character_it_went_through() {
    let part = |bytes: &[u8], length| {
        let mut room = Room {
            left: 10_000,
            whole: true,
        };
        let part = room.part(cut(bytes, length)).unwrap();
        (part.value, part.encoding, part.cut_of, room.whole)
    };
    let text = "книга";
    assert_eq!(
        part(&text.as_bytes()[..5], 10),
        ("кн".into(), Encoding::Utf8, Some(10), false)
    );
    assert_eq!(
        part(text.as_bytes(), 10),
        (text.into(), Encoding::Utf8, None, true)
    );
    // The same bytes, not cut, are no text; nor is what breaks before.
    assert_eq!(part(&text.as_bytes()[..5], 5).1, Encoding::Base64);
    assert_eq!(part(b"\xffabc", 9).1, Encoding::Base64);
    assert_eq!(
        part(b"\xff\0", 2),
        ("/wA=".into(), Encoding::Base64, None, true)
    );
}

#[test]
fn a_preview_fits_an_answer_whatever_its_bytes_are() {
    for bytes in [
        vec![1u8; 128 * 1024],
        vec![0xff; 256 * 1024],
        "\u{2028}\"".repeat(60_000).into_bytes(),
    ] {
        let length = bytes.len() as u64;
        let info = found(KeyType::String, Content::Text(cut(&bytes, length)), true);
        assert!(info.to_string().len() < MAX_ANSWER_BYTES);
        assert_eq!(info["preview_complete"], false);
        assert_eq!(info["preview"]["string"]["cut_of"], length);
        let elements: Vec<Cut> = bytes
            .chunks(400)
            .map(|chunk| cut(chunk, chunk.len() as u64))
            .collect();
        let info = found(KeyType::List, Content::Items(elements), true);
        assert!(info.to_string().len() < MAX_ANSWER_BYTES);
        assert_eq!(info["preview_complete"], false);
    }
}

/// The key's name comes back in the answer, and with it whatever is about
/// the preview: the whole line is what is bounded.
#[test]
fn an_answer_is_bounded_with_the_longest_key_in_it() {
    // Six bytes of JSON for each of these.
    let key = vec![1u8; MAX_KEY_BYTES];
    let binary = vec![0xff; MAX_KEY_BYTES];
    let long = vec![1u8; 256 * 1024];
    let each: Vec<Cut> = (0..500).map(|_| cut(&[1; 400], 400)).collect();
    let pairs: Vec<(Cut, Cut)> = each.iter().map(|cut| (cut.clone(), cut.clone())).collect();
    let small = vec![(cut(b"", 0), cut(b"", 0)); 1500];
    let contents = [
        (KeyType::String, Content::Text(cut(&long, 256 * 1024))),
        (KeyType::List, Content::Items(each.clone())),
        (KeyType::Set, Content::Items(each.clone())),
        (KeyType::Hash, Content::Pairs(pairs.clone())),
        (KeyType::Hash, Content::Pairs(small.clone())),
        // A score of more than three hundred digits, each time.
        (
            KeyType::ZSet,
            Content::Scored(vec![(cut(b"m", 1), -5e-324); 1000]),
        ),
        (
            KeyType::Stream,
            Content::Entries(vec![
                (
                    "18446744073709551615-18446744073709551615".into(),
                    small[..2].to_vec()
                );
                1000
            ]),
        ),
        (
            KeyType::Stream,
            Content::Entries(vec![("7-0".into(), pairs)]),
        ),
    ];
    for key in [&key, &binary] {
        for (kind, content) in contents.clone() {
            let info = key_info(
                key,
                Inspected::Found {
                    kind: kind.clone(),
                    length: Some(u64::MAX),
                    ttl: Ttl::Left(u64::MAX),
                    preview: Ok(Preview {
                        content,
                        whole: true,
                    }),
                },
            );
            assert!(!info.preview_complete, "{kind:?}");
            assert!(info.preview.is_some(), "{kind:?}");
            let line = json_size(&Response::KeyInspected { key: info });
            assert!(line < MAX_ANSWER_BYTES, "{kind:?}: {line}");
            if kind == KeyType::String {
                // And no less is given than fits.
                assert!(line > MAX_ANSWER_BYTES - 2 * AROUND, "{line}");
            }
        }
    }
}

#[test]
fn nothing_that_prints_these_says_what_they_hold() {
    let scope = scope(&["PRIVATE"]);
    let key = scope.admit(b"PRIVATE-1".to_vec()).unwrap();
    let mut listing = Listing::new(Pattern::parse(b"PRIVATE*"));
    listing.carried.push_back(key.clone());
    let info = found(KeyType::String, Content::Text(cut(b"PRIVATE", 7)), true);
    let info: KeyInfo = serde_json::from_value(info).unwrap();
    let asked = crate::wire::KeysAsked {
        connection: "Cache".into(),
        pattern: Some(KeyBytes::of(b"PRIVATE")),
        continuation: Some("PRIVATE".into()),
        limit: None,
        timeout_ms: None,
    };
    let said = format!(
        "{listing:?} {:?} {:?} {info:?} {:?} {:?}",
        KeysWhat::Ttl(key.clone()),
        KeysAsk {
            what: KeysWhat::Continue {
                token: "PRIVATE".into(),
                keys: 1
            },
            timeout: Duration::ZERO
        },
        NamedKey::of(key.bytes()),
        crate::wire::Request::Keys(asked),
    );
    assert!(!said.contains("PRIVATE"), "{said}");
}
