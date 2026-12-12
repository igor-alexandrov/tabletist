//! Which tables an Ask request is about: the ones its words name.

use tabletist_db::ObjectRef;

/// The most tables whose columns go with one request.
pub const MAX_TABLES: usize = 20;

/// The tables of `known` that the request or the script names, the
/// request's first, each once, in the order they are first named, and
/// [`MAX_TABLES`] at most. A name matches as a whole word, whatever its
/// case; `schema.name` picks that schema's table, and a bare name picks
/// every known table of that name.
pub fn tables(request: &str, script: &str, known: &[ObjectRef]) -> Vec<ObjectRef> {
    let mut chosen: Vec<ObjectRef> = Vec::new();
    for text in [request, script] {
        let words = words(text);
        for (at, word) in words.iter().enumerate() {
            let schema = (at > 0 && words[at - 1].dotted).then(|| words[at - 1].text.as_str());
            for object in known {
                let named = object.name.eq_ignore_ascii_case(&word.text)
                    && schema.is_none_or(|schema| object.schema.eq_ignore_ascii_case(schema));
                if named && !chosen.contains(object) {
                    chosen.push(object.clone());
                    if chosen.len() == MAX_TABLES {
                        return chosen;
                    }
                }
            }
        }
    }
    chosen
}

/// A run of letters, digits and underscores.
struct Word {
    text: String,
    /// A dot follows the word at once, and the next word follows the dot
    /// at once: `audit.users`, not the full stop that ends a sentence.
    dotted: bool,
}

fn words(text: &str) -> Vec<Word> {
    let mut words = Vec::new();
    let mut word = String::new();
    // The blank ends a word the text ends with.
    let mut chars = text.chars().chain([' ']).peekable();
    while let Some(ch) = chars.next() {
        if in_word(ch) {
            word.push(ch);
        } else if !word.is_empty() {
            words.push(Word {
                text: std::mem::take(&mut word),
                dotted: ch == '.' && chars.peek().is_some_and(|next| in_word(*next)),
            });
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
        let chosen = tables("Revenue per customers. Orders of this year", "", &known);
        assert_eq!(chosen, known);
        assert_eq!(tables("customers.", "", &known), known[..1]);
    }

    fn object(schema: &str, name: &str) -> ObjectRef {
        ObjectRef::new(schema, name)
    }

    #[test]
    fn a_table_named_in_the_request_or_the_script_is_chosen_once_in_order() {
        let known = [
            object("public", "publishers"),
            object("public", "book_covers"),
            object("public", "orders"),
        ];
        let chosen = tables(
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
        assert!(tables("reorder the borders", "", &known).is_empty());
    }

    #[test]
    fn a_schema_before_a_dot_picks_that_schemas_table() {
        let known = [object("public", "users"), object("audit", "users")];
        assert_eq!(
            tables("", "select * from audit.users", &known),
            [object("audit", "users")]
        );
    }

    #[test]
    fn a_bare_name_picks_every_schemas_table_of_that_name() {
        let known = [object("public", "users"), object("audit", "users")];
        assert_eq!(tables("all users", "", &known), known);
    }

    #[test]
    fn no_more_than_the_limit_are_chosen() {
        let known: Vec<_> = (0..40)
            .map(|n| object("public", &format!("t{n}")))
            .collect();
        let request: String = (0..40).map(|n| format!("t{n} ")).collect();
        assert_eq!(tables(&request, "", &known).len(), MAX_TABLES);
    }
}
