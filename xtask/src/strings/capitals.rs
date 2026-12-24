//! GNOME's header capitalization, derived from a text written in sentence case. The rule
//! is in docs/design/strings.md ("Capitals").

/// Short function words kept lower unless first or last, as the GNOME HIG lists them.
const SMALL_WORDS: &[&str] = &[
    "a", "an", "and", "as", "at", "but", "by", "for", "in", "nor", "of", "off", "on", "or", "per",
    "so", "the", "to", "via", "yet",
];

/// What parts a word, each part of which is capitalised on its own.
const SEPARATORS: [char; 3] = ['-', '/', '–'];

/// Raises a sentence-case text to title case: each word, and each part of a word split by
/// a hyphen, a slash or an en dash, starts with a capital, except the small words when
/// neither first nor last. A word or part that does not start with a lowercase letter, a
/// `{placeholder}` included, or has a capital later in it ("iPhone"), is left as it is.
/// Each part of a split word is judged on its own, by its own first letter and its own
/// later capitals: "wi-Fi" gives "Wi-Fi", "iPhone-ready" gives "iPhone-Ready", and in
/// "(mon–fri)" only "fri" is raised. Punctuation around a word is ignored when it is
/// looked up in the list.
pub fn title_case(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    let last = words.len() - 1;
    words
        .iter()
        .enumerate()
        .map(|(index, word)| {
            if index != 0 && index != last && SMALL_WORDS.contains(&bare(word)) {
                (*word).to_owned()
            } else {
                word.split_inclusive(SEPARATORS)
                    .map(capitalize)
                    .collect::<String>()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A word without the punctuation around it, to look it up in [SMALL_WORDS].
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// A word with its first character raised, if that is a lowercase letter and no capital
/// follows it.
fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) if first.is_lowercase() && !chars.as_str().contains(char::is_uppercase) => {
            first.to_uppercase().chain(chars).collect()
        }
        _ => word.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::title_case;

    fn raises(text: &str, expected: &str) {
        assert_eq!(title_case(text), expected, "from {text:?}");
    }

    #[test]
    fn each_word_starts_with_a_capital() {
        raises("try again", "Try Again");
        raises("quit", "Quit");
    }

    #[test]
    fn small_words_stay_lower_in_the_middle() {
        raises("open in another app", "Open in Another App");
        raises("find and replace", "Find and Replace");
        raises("create a document", "Create a Document");
        raises("show or hide the sidebar", "Show or Hide the Sidebar");
    }

    #[test]
    fn a_small_word_first_or_last_is_capitalised() {
        raises("in use", "In Use");
        raises("log in", "Log In");
        raises("the end", "The End");
    }

    #[test]
    fn each_part_of_a_hyphenated_word_is_capitalised() {
        raises("self-test", "Self-Test");
        raises("run a self-test now", "Run a Self-Test Now");
    }

    #[test]
    fn each_side_of_a_slash_or_an_en_dash_is_capitalised() {
        raises("show/hide sidebar", "Show/Hide Sidebar");
        raises("sort a–z", "Sort A–Z");
    }

    #[test]
    fn a_part_with_a_capital_inside_is_left_alone() {
        raises("open on iPhone", "Open on iPhone");
        raises("use iPhone/iPad", "Use iPhone/iPad");
    }

    #[test]
    fn each_part_of_a_split_word_is_judged_on_its_own() {
        raises("wi-Fi", "Wi-Fi");
        raises("iPhone-ready", "iPhone-Ready");
        raises("open (mon–fri)", "Open (mon–Fri)");
    }

    #[test]
    fn a_word_not_starting_with_a_lowercase_letter_is_left_alone() {
        raises("about Hoard", "About Hoard");
        raises("open {name} now", "Open {name} Now");
        raises("{count} items", "{count} Items");
        raises("keep (optional) 2 files", "Keep (optional) 2 Files");
    }

    #[test]
    fn punctuation_around_a_small_word_is_ignored_for_the_list() {
        raises("turn it on, then off", "Turn It on, Then Off");
        raises("keep this (and that) safe", "Keep This (and That) Safe");
        raises("try again, or not", "Try Again, or Not");
    }

    #[test]
    fn trailing_punctuation_travels_with_its_word() {
        raises("starting the library…", "Starting the Library…");
    }
}
