//! Which tables an Ask request is about: the ones its words name.

use tabletist_db::ObjectRef;

/// The most tables whose columns go with one request.
pub const MAX_TABLES: usize = 20;

/// The tables of `known` that the request or the script names, the
/// request's first, each once, in the order they are first named. A name
/// matches as a whole word, whatever its case; `schema.name` picks that
/// schema's table and names no table called as the schema is, and a bare
/// name picks every known table of that name. In the script a quoted
/// identifier (`"Order Items"`, or between backticks) is one name. No more
/// than [`MAX_TABLES`] of those that `counts` are chosen: one that goes
/// nowhere (hidden from agents) takes no other's place.
pub fn tables(
    request: &str,
    script: &str,
    known: &[ObjectRef],
    counts: impl Fn(&ObjectRef) -> bool,
) -> Vec<ObjectRef> {
    let folded: Vec<(String, String)> = known
        .iter()
        .map(|object| (fold(&object.schema), fold(&object.name)))
        .collect();
    let mut chosen: Vec<ObjectRef> = Vec::new();
    let mut counted = 0;
    for words in [words(request, false), words(script, true)] {
        for (at, word) in words.iter().enumerate() {
            let schema = (at > 0 && words[at - 1].dotted).then(|| words[at - 1].text.as_str());
            // The schema of `schema.name` is no table's name here.
            let qualifies = word.dotted
                && words.get(at + 1).is_some_and(|next| {
                    let mut folded = folded.iter();
                    folded.any(|(schema, name)| *schema == word.text && *name == next.text)
                });
            if qualifies {
                continue;
            }
            for (object, (own, name)) in known.iter().zip(&folded) {
                let named = *name == word.text && schema.is_none_or(|schema| own == schema);
                if !named || chosen.contains(object) {
                    continue;
                }
                chosen.push(object.clone());
                counted += usize::from(counts(object));
                if counted == MAX_TABLES {
                    return chosen;
                }
            }
        }
    }
    chosen
}

/// A name as names are compared: whatever its case, in any alphabet.
fn fold(name: &str) -> String {
    name.to_lowercase()
}

/// A run of letters, digits and underscores, or a quoted identifier of a
/// script, folded.
struct Word {
    text: String,
    /// A dot follows the word at once, and the next word follows the dot
    /// at once: `audit.users`, not the full stop that ends a sentence.
    dotted: bool,
}

/// The words of `text`. With `sql`, what stands between two double quotes
/// or two backticks is one word, a doubled quote in it being the quote.
fn words(text: &str, sql: bool) -> Vec<Word> {
    let mut words = Vec::new();
    let mut word = String::new();
    let starts = |ch: char| in_word(ch) || (sql && matches!(ch, '"' | '`'));
    // The blank ends a word the text ends with.
    let mut chars = text.chars().chain([' ']).peekable();
    while let Some(ch) = chars.next() {
        if sql && matches!(ch, '"' | '`') && word.is_empty() {
            let mut quoted = String::new();
            while let Some(next) = chars.next() {
                if next != ch {
                    quoted.push(next);
                } else if chars.peek() == Some(&ch) {
                    quoted.push(ch);
                    chars.next();
                } else {
                    break;
                }
            }
            if !quoted.is_empty() {
                let mut after = chars.clone();
                let dotted = after.next() == Some('.') && after.next().is_some_and(starts);
                words.push(Word {
                    text: fold(&quoted),
                    dotted,
                });
            }
        } else if in_word(ch) {
            word.push(ch);
        } else if !word.is_empty() {
            words.push(Word {
                text: fold(&word),
                dotted: ch == '.' && chars.peek().is_some_and(|next| starts(*next)),
            });
            word.clear();
        }
    }
    words
}

fn in_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_stop_that_ends_a_sentence_is_no_schema() {
        let known = [object("public", "customers"), object("public", "orders")];
        let chosen = all("Revenue per customers. Orders of this year", "", &known);
        assert_eq!(chosen, known);
        assert_eq!(all("customers.", "", &known), known[..1]);
    }

    fn object(schema: &str, name: &str) -> ObjectRef {
        ObjectRef::new(schema, name)
    }

    /// `tables`, where every table counts.
    fn all(request: &str, script: &str, known: &[ObjectRef]) -> Vec<ObjectRef> {
        tables(request, script, known, |_| true)
    }

    #[test]
    fn a_schema_before_a_dot_is_not_the_table_of_its_name() {
        let known = [object("public", "audit"), object("audit", "users")];
        assert_eq!(
            all("", "select * from audit.users", &known),
            [object("audit", "users")]
        );
        // Alone, and before a column, it is the table.
        assert_eq!(all("the audit", "", &known), [object("public", "audit")]);
        assert_eq!(
            all("", "select audit.id from audit", &known),
            [object("public", "audit")]
        );
    }

    #[test]
    fn a_name_matches_whatever_its_case_in_any_alphabet() {
        let known = [object("public", "Éditions"), object("public", "ЗАКАЗЫ")];
        assert_eq!(all("éditions et заказы", "", &known), known);
    }

    #[test]
    fn a_quoted_identifier_of_the_script_is_one_name() {
        let known = [
            object("public", "Order Items"),
            object("audit", "say \"hi\""),
            object("public", "order"),
        ];
        assert_eq!(all("", "select * from \"Order Items\"", &known), known[..1]);
        assert_eq!(
            all("", "select * from `audit`.`say \"hi\"`", &known),
            known[1..2]
        );
        assert_eq!(
            all("", "select * from \"audit\".\"say \"\"hi\"\"\"", &known),
            known[1..2]
        );
        // The request's words are words: its quotes set nothing apart.
        assert_eq!(all("\"order\" items", "", &known), known[2..]);
    }

    #[test]
    fn a_table_that_does_not_count_takes_no_others_place() {
        let known: Vec<_> = (0..40)
            .map(|n| object("public", &format!("t{n}")))
            .collect();
        let request: String = (0..40).map(|n| format!("t{n} ")).collect();
        let chosen = tables(&request, "", &known, |object| object.name != "t0");
        assert_eq!(chosen.len(), MAX_TABLES + 1);
        assert_eq!(chosen.last(), Some(&object("public", "t20")));
    }

    #[test]
    fn a_table_named_in_the_request_or_the_script_is_chosen_once_in_order() {
        let known = [
            object("public", "publishers"),
            object("public", "book_covers"),
            object("public", "orders"),
        ];
        let chosen = all(
            "covers per Publishers, most first",
            "select * from book_covers; select 1 from publishers",
            &known,
        );
        assert_eq!(
            chosen,
            [
                object("public", "publishers"),
                object("public", "book_covers")
            ]
        );
    }

    #[test]
    fn a_word_inside_another_word_names_nothing() {
        let known = [object("public", "order")];
        assert!(all("reorder the borders", "", &known).is_empty());
    }

    #[test]
    fn a_schema_before_a_dot_picks_that_schemas_table() {
        let known = [object("public", "users"), object("audit", "users")];
        assert_eq!(
            all("", "select * from audit.users", &known),
            [object("audit", "users")]
        );
    }

    #[test]
    fn a_bare_name_picks_every_schemas_table_of_that_name() {
        let known = [object("public", "users"), object("audit", "users")];
        assert_eq!(all("all users", "", &known), known);
    }

    #[test]
    fn no_more_than_the_limit_are_chosen() {
        let known: Vec<_> = (0..40)
            .map(|n| object("public", &format!("t{n}")))
            .collect();
        let request: String = (0..40).map(|n| format!("t{n} ")).collect();
        assert_eq!(all(&request, "", &known).len(), MAX_TABLES);
    }
}
