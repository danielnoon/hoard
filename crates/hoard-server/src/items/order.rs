//! How a grid or a search is sorted (docs/design/server.md, "Grids"): a `Sort` resolved
//! against the library's fields, and from it the `ORDER BY`, the sort value's expression
//! and what the snapshot is.
//!
//! One total order: items with no value come last both ways, and ties are broken by the
//! item's ID in the same direction. A key reads its value as a search reads it
//! (`search::compile::value_sql` for a built-in key, a custom field through a
//! `LEFT JOIN` on its row of `item_fields`). Where the value is never null (`added_at`,
//! and `trashed_at` in the Trash) no missing-value term is written, so the indexes of
//! migration 0007 still serve those sorts.

use hoard_api::{FieldValue, Sort};
use rusqlite::Connection;
use rusqlite::types::Value;

use crate::fields;
use crate::names::{fold, is_mark};
use crate::search::compile::{bind, value_sql};
use crate::search::validate::{Key, Of, built_in, custom};

/// What a grid's snapshot is in a sort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snapshot {
    /// The newest added date: every sort but the two below.
    Added,
    /// The newest trashed date: the Trash's `trashed`.
    Trashed,
    /// The greatest position: a collection's own order.
    Position,
}

/// A sort resolved against the library.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// The sort, its key as the library spells it.
    pub sort: Sort,
    by: By,
}

#[derive(Clone, Copy, Debug)]
enum By {
    Value { of: Of, how: How, descending: bool },
    Random(u32),
    Collection,
    Trashed(bool),
}

/// How a value sorts.
#[derive(Clone, Copy, Debug)]
enum How {
    /// As it is: numbers, dates, a kind's name.
    Plain,
    /// Text, by `hoard_sort_key`.
    Text,
    /// A user, by the sort key of the name.
    User,
    /// A choice, by its position among its field's choices.
    Choice,
    /// Yes/no: no before yes, answered as a boolean.
    YesNo,
}

/// Resolves `sort` against the library: an unknown key, and one no value sorts by (`in`,
/// `is`, `text`), are refused with the reason. Which place offers `collection` and
/// `trashed` is the caller's to check.
pub fn resolve(connection: &Connection, sort: &Sort) -> rusqlite::Result<Result<Resolved, String>> {
    let (key, descending) = match sort {
        Sort::Field { key, descending } => (key, *descending),
        Sort::Random { seed } => {
            return Ok(Ok(Resolved {
                sort: sort.clone(),
                by: By::Random(*seed),
            }));
        }
        Sort::Collection => {
            return Ok(Ok(Resolved {
                sort: Sort::Collection,
                by: By::Collection,
            }));
        }
        Sort::Trashed { descending } => {
            return Ok(Ok(Resolved {
                sort: sort.clone(),
                by: By::Trashed(*descending),
            }));
        }
    };
    let folded = fold(key);
    let found = match built_in(&folded) {
        Some(found) => Some((folded.clone(), found)),
        None => fields::list(connection)?
            .iter()
            .find(|field| fold(&field.key) == folded)
            .and_then(|field| Some((field.key.clone(), custom(field)?))),
    };
    let (name, (of, how)) = match found {
        Some((name, Key::Text(of))) => (name, (of, How::Text)),
        Some((name, Key::Ordered(of, _))) => (name, (of, How::Plain)),
        Some((name, Key::Kind)) => (name, (Of::FirstVersion("kind"), How::Plain)),
        Some((name, Key::User(of))) => (name, (of, How::User)),
        Some((name, Key::YesNo(of))) => (name, (of, How::YesNo)),
        Some((name, Key::Choice(of, _))) => (name, (of, How::Choice)),
        Some((_, Key::Is | Key::In | Key::Words)) => {
            return Ok(Err(format!("`{key}` is not a key to sort by")));
        }
        None => return Ok(Err(format!("no field has the key `{key}`"))),
    };
    Ok(Ok(Resolved {
        sort: Sort::Field {
            key: name,
            descending,
        },
        by: By::Value {
            of,
            how,
            descending,
        },
    }))
}

/// The SQL of a resolved sort.
#[derive(Clone, Debug)]
pub struct Ordering {
    /// What follows `FROM items`: the custom field's row, or nothing.
    pub join: String,
    /// The sort value's expression.
    pub value: String,
    /// The terms of the `ORDER BY`.
    pub order_by: String,
    /// Whether the value is a yes/no, read as a boolean.
    boolean: bool,
}

impl Resolved {
    pub fn snapshot(&self) -> Snapshot {
        match self.by {
            By::Collection => Snapshot::Position,
            By::Trashed(_) => Snapshot::Trashed,
            By::Value { .. } | By::Random(_) => Snapshot::Added,
        }
    }

    /// The ordering's SQL, binding its values (a custom field's ID, a seed) after those
    /// in `parameters`. A collection's own order is over `collection_items` joined to
    /// `items`; every other over `items`.
    pub fn sql(&self, parameters: &mut Vec<Value>) -> Ordering {
        let direction = |descending: bool| if descending { "DESC" } else { "ASC" };
        match self.by {
            By::Collection => Ordering {
                join: String::new(),
                value: "collection_items.position".into(),
                order_by: "collection_items.position, collection_items.item_id".into(),
                boolean: false,
            },
            By::Trashed(descending) => Ordering {
                join: String::new(),
                value: "items.trashed_at".into(),
                order_by: format!("items.trashed_at {0}, items.id {0}", direction(descending)),
                boolean: false,
            },
            By::Random(seed) => Ordering {
                join: String::new(),
                value: "NULL".into(),
                order_by: format!(
                    "hoard_shuffle({}, items.id), items.id",
                    bind(parameters, Value::Integer(i64::from(seed)))
                ),
                boolean: false,
            },
            By::Value {
                of,
                how,
                descending,
            } => {
                let (join, value) = match of {
                    Of::Field { id, column } => (
                        format!(
                            " LEFT JOIN item_fields AS sorted ON sorted.item_id = items.id \
                             AND sorted.field_id = {}",
                            bind(parameters, Value::Integer(id))
                        ),
                        format!("sorted.{column}"),
                    ),
                    of => (String::new(), value_sql(of)),
                };
                let (value, key) = match how {
                    How::Plain | How::YesNo => (value.clone(), value),
                    How::Text => (value.clone(), format!("hoard_sort_key({value})")),
                    How::User => {
                        let name =
                            format!("(SELECT users.name FROM users WHERE users.id = {value})");
                        (name.clone(), format!("hoard_sort_key({name})"))
                    }
                    How::Choice => {
                        let choice = |column| {
                            format!(
                                "(SELECT field_choices.{column} FROM field_choices \
                                 WHERE field_choices.id = {value})"
                            )
                        };
                        (choice("name"), choice("position"))
                    }
                };
                let never_null = matches!(
                    of,
                    Of::Item("added_at") | Of::Item("changed_at") | Of::Pages
                );
                let missing = if never_null {
                    String::new()
                } else {
                    format!("{key} IS NULL, ")
                };
                let direction = direction(descending);
                Ordering {
                    join,
                    value,
                    order_by: format!("{missing}{key} {direction}, items.id {direction}"),
                    boolean: matches!(how, How::YesNo),
                }
            }
        }
    }
}

impl Ordering {
    /// The sort value as the API writes it, from the column of [`Ordering::value`].
    pub fn read(&self, value: Value) -> Option<FieldValue> {
        match value {
            Value::Null | Value::Blob(_) => None,
            Value::Integer(value) if self.boolean => Some(FieldValue::Bool(value != 0)),
            Value::Integer(value) => Some(FieldValue::Integer(value)),
            Value::Real(value) => Some(FieldValue::Number(value)),
            Value::Text(value) => Some(FieldValue::Text(value)),
        }
    }
}

/// The key `text` sorts by, as bytes: a letter by its base letter first, then the whole.
/// The first part is the text folded by `names::fold`, so case is ignored, decomposed with
/// its combining marks removed, and each run of ASCII digits written so that runs compare
/// by their value: a `0`, the number of digits after any leading zeros as four bytes, then
/// those digits. A digit appears nowhere else, so a run compares only with a run, and a
/// longer number is a greater one. A zero byte, then the folded text itself, break the
/// ties, so that "Emile" sorts before "Émile". Folded text that is all ASCII has no marks
/// to remove, and no tie to break. `hoard_sort_key(text)` in SQL.
pub fn sort_key(text: &str) -> Vec<u8> {
    let folded = fold(text);
    let mut key = Vec::with_capacity(folded.len() + 8);
    if folded.is_ascii() {
        push_base(&mut key, &folded);
        return key;
    }
    let decomposed = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd().normalize(&folded);
    let base: String = decomposed.chars().filter(|&c| !is_mark(c)).collect();
    push_base(&mut key, &base);
    key.push(0);
    escape(&mut key, &folded);
    key
}

/// Appends `text`'s bytes with 0x00 as 0x01 0x01 and 0x01 as 0x01 0x02, so that the zero
/// byte that separates the two parts of a key appears nowhere else in it.
fn escape(key: &mut Vec<u8>, text: &str) {
    for &byte in text.as_bytes() {
        match byte {
            0 => key.extend_from_slice(&[1, 1]),
            1 => key.extend_from_slice(&[1, 2]),
            byte => key.push(byte),
        }
    }
}

/// Appends `text` to `key` with each run of ASCII digits written by its value.
fn push_base(key: &mut Vec<u8>, text: &str) {
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        escape(key, &rest[..start]);
        let run = &rest[start..];
        let end = run.find(|c: char| !c.is_ascii_digit()).unwrap_or(run.len());
        let digits = run[..end].trim_start_matches('0');
        key.push(b'0');
        key.extend_from_slice(
            &u32::try_from(digits.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        );
        key.extend_from_slice(digits.as_bytes());
        rest = &run[end..];
    }
    escape(key, rest);
}

/// A 64-bit number mixing `seed` and an item's ID, whose order is a shuffle that the same
/// seed always gives: SplitMix64's finalizer over the seed and each half of the ID in
/// turn. `hoard_shuffle(seed, id)` in SQL.
pub fn shuffle(seed: i64, id: &[u8]) -> i64 {
    fn mix(mut z: u64) -> u64 {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    let mut state = mix(seed as u64);
    for half in id.chunks(8) {
        let mut bytes = [0; 8];
        bytes[..half.len()].copy_from_slice(half);
        state = mix(state ^ u64::from_be_bytes(bytes));
    }
    state as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(texts: &[&str]) -> Vec<String> {
        let mut texts: Vec<&str> = texts.to_vec();
        texts.sort_by_key(|text| sort_key(text));
        texts.into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn a_letter_sorts_by_its_base_letter_first() {
        assert_eq!(
            sorted(&["Fay", "\u{c9}mile", "Eli"]),
            ["Eli", "\u{c9}mile", "Fay"]
        );
        assert_eq!(sorted(&["\u{c9}mile", "Emile"]), ["Emile", "\u{c9}mile"]);
        // Decomposed and composed spellings are one text.
        assert_eq!(sort_key("E\u{301}mile"), sort_key("\u{c9}mile"));
        // Digit runs still compare by value beside accents.
        assert_eq!(sorted(&["\u{e9}10", "\u{e9}9"]), ["\u{e9}9", "\u{e9}10"]);
    }

    #[test]
    fn a_nul_in_text_cannot_order_against_the_separator() {
        // "e\0x" has the base "e\0x"; "\u{e9}" the base "e", then the separator.
        assert!(sort_key("\u{e9}") < sort_key("e\0x"));
        assert_eq!(sorted(&["e\0x", "\u{e9}"]), ["\u{e9}", "e\0x"]);
        assert!(sort_key("e\u{1}") != sort_key("e\0\u{1}"));
        assert!(!sort_key("e\0x").contains(&0));
    }

    #[test]
    fn text_sorts_ignoring_case() {
        assert_eq!(sort_key("Apple"), sort_key("apple"));
        assert_eq!(sort_key("ΟΔΟΣ"), sort_key("οδος"));
        assert_eq!(sorted(&["b", "B", "a", "C"])[..2], ["a", "b"]);
        assert_eq!(
            sorted(&["Banana", "apple", "cherry"]),
            ["apple", "Banana", "cherry"]
        );
    }

    #[test]
    fn digit_runs_sort_by_their_value() {
        assert_eq!(
            sorted(&["Part 10", "part 2", "Part 1"]),
            ["Part 1", "part 2", "Part 10"]
        );
        assert_eq!(
            sorted(&["a100", "a20", "a3", "a0", "a"]),
            ["a", "a0", "a3", "a20", "a100"]
        );
        assert_eq!(sort_key("x007"), sort_key("x7"));
        assert_eq!(sorted(&["1.10", "1.9", "1.2"]), ["1.2", "1.9", "1.10"]);
        assert_eq!(sorted(&["v2b", "v2a", "v10"]), ["v2a", "v2b", "v10"]);
        // A run of 256 digits is longer, so greater, than one of nine.
        let long = "1".repeat(256);
        assert_eq!(sorted(&[&long, "999999999"]), ["999999999", long.as_str()]);
    }

    #[test]
    fn a_digit_run_sorts_among_other_characters_as_a_digit_does() {
        // '0' (0x30) is after ' ', '-' and '.', and before letters.
        assert_eq!(
            sorted(&["a b", "a1", "ab", "a-"]),
            ["a b", "a-", "a1", "ab"]
        );
    }

    #[test]
    fn a_shuffle_is_stable_for_a_seed_and_differs_between_seeds() {
        let ids: Vec<[u8; 16]> = (0..64_u8).map(|n| [n; 16]).collect();
        let order = |seed: i64| {
            let mut ids = ids.clone();
            ids.sort_by_key(|id| shuffle(seed, id));
            ids
        };
        assert_eq!(order(42), order(42));
        assert_ne!(order(42), order(43));
        assert_ne!(order(42), ids, "a shuffle moves the IDs");
        assert_eq!(shuffle(7, &[1; 16]), shuffle(7, &[1; 16]));
    }

    #[test]
    fn a_shuffle_spreads_ids_that_differ_little() {
        // IDs that differ in one bit land on both sides of zero about evenly.
        let negative = (0..1000_u32)
            .filter(|n| {
                let mut id = [0_u8; 16];
                id[12..].copy_from_slice(&n.to_be_bytes());
                shuffle(1, &id) < 0
            })
            .count();
        assert!((400..600).contains(&negative), "{negative}");
    }
}
