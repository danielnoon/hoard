//! The strings catalog, `strings/catalog.toml`: reading it and enforcing its rules.
//! The rules are in docs/design/strings.md.

use serde::Deserialize;

use super::capitals::title_case;

/// What a placeholder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    /// Any text: `%s` on Android, `&str` in Rust.
    Text,
    /// A whole number: `%d` on Android, `u64` in Rust.
    Number,
}

/// A piece of a string: literal text, or a placeholder by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Literal(String),
    Placeholder(String),
}

/// A string with its placeholders found.
pub type Text = Vec<Segment>;

/// A key's forms: one string, or the two English plural forms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Forms {
    Single(Text),
    Plural { one: Text, other: Text },
}

/// One key of the catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub note: String,
    /// The placeholders, in the order the catalog declares them.
    pub args: Vec<(String, ArgKind)>,
    /// Android's forms: the text as written, or its `android` override.
    pub android: Forms,
    /// GNOME's forms: a label raised to title case, or the `gnome` override.
    pub gnome: Forms,
}

impl Entry {
    /// Where a placeholder sits in `args`, counted from 1, as Android numbers them.
    pub fn position(&self, name: &str) -> usize {
        self.args
            .iter()
            .position(|(arg, _)| arg == name)
            .map(|index| index + 1)
            .expect("a validated entry declares every placeholder it uses")
    }

    /// The kind of a declared placeholder.
    pub fn kind(&self, name: &str) -> ArgKind {
        self.args[self.position(name) - 1].1
    }
}

/// A valid catalog, in the order of the file.
#[derive(Debug)]
pub struct Catalog {
    pub entries: Vec<Entry>,
}

/// One key's table as written in the file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    note: Option<String>,
    #[serde(default)]
    args: toml::Table,
    text: Option<String>,
    one: Option<String>,
    other: Option<String>,
    label: Option<bool>,
    dialog: Option<bool>,
    gnome: Option<String>,
    android: Option<String>,
}

/// Reads a catalog, or lists every rule it breaks, one message per problem.
pub fn parse(source: &str) -> Result<Catalog, Vec<String>> {
    let table: toml::Table =
        toml::from_str(source).map_err(|error| vec![format!("not valid TOML: {error}")])?;
    let mut entries = Vec::new();
    let mut problems = Vec::new();
    for (key, value) in table {
        let mut found = Vec::new();
        if let Some(entry) = parse_entry(&key, value, &mut found)
            && found.is_empty()
        {
            entries.push(entry);
        }
        problems.extend(
            found
                .into_iter()
                .map(|problem| format!("key `{key}`: {problem}")),
        );
    }
    if problems.is_empty() {
        Ok(Catalog { entries })
    } else {
        Err(problems)
    }
}

/// Checks one key's table, adding to `problems`. Returns the entry when it could be
/// read at all; it is valid only if `problems` stayed empty.
fn parse_entry(key: &str, value: toml::Value, problems: &mut Vec<String>) -> Option<Entry> {
    if !valid_name(key) {
        problems.push(format!("not a valid key; {NAME_RULE}"));
    }
    if !value.is_table() {
        problems.push("must be a table with a `note` and a `text`".to_owned());
        return None;
    }
    let raw: RawEntry = match value.try_into() {
        Ok(raw) => raw,
        Err(error) => {
            problems.push(error.to_string().trim().to_owned());
            return None;
        }
    };

    let note = raw.note.unwrap_or_default();
    if note.trim().is_empty() {
        problems.push("needs a `note` saying where the string appears".to_owned());
    } else if note.chars().any(|c| c.is_control() && c != '\n') {
        problems.push(
            "`note` holds a tab or another control character other than a line break".to_owned(),
        );
    }

    // Every name declared, valid or not, so a bad kind is reported once and not again
    // as an undeclared placeholder.
    let mut declared = Vec::new();
    let mut args = Vec::new();
    for (name, kind) in raw.args {
        if !valid_name(&name) {
            problems.push(format!(
                "argument `{name}` is not a valid name; {NAME_RULE}"
            ));
            continue;
        }
        match kind.as_str() {
            Some("text") => args.push((name.clone(), ArgKind::Text)),
            Some("number") => args.push((name.clone(), ArgKind::Number)),
            _ => problems.push(format!(
                "argument `{name}` is {kind}; it must be \"text\" or \"number\""
            )),
        }
        declared.push(name);
    }

    let platform = Platform {
        label: raw.label,
        dialog: raw.dialog,
        gnome: raw.gnome,
        android: raw.android,
    };
    let plural = match (raw.text, raw.one, raw.other) {
        (Some(text), None, None) => {
            let (android, gnome) = single_forms(&text, platform, &declared, problems)?;
            return Some(entry(
                key,
                note,
                args,
                Forms::Single(android),
                Forms::Single(gnome),
            ));
        }
        (None, Some(one), Some(other)) => (one, other),
        (Some(_), _, _) => {
            problems.push(
                "has both `text` and a plural form; use `text` alone, or `one` and `other`"
                    .to_owned(),
            );
            return None;
        }
        (None, None, None) => {
            problems.push("has no `text`, or `one` and `other`".to_owned());
            return None;
        }
        (None, _, _) => {
            problems.push("a plural needs both `one` and `other`".to_owned());
            return None;
        }
    };

    for (field, present) in [
        ("dialog", platform.dialog.is_some()),
        ("gnome", platform.gnome.is_some()),
        ("android", platform.android.is_some()),
    ] {
        if present {
            problems.push(format!(
                "a plural takes no `{field}`; `dialog`, `gnome` and `android` go only with \
                 `text`"
            ));
        }
    }
    if !args.contains(&("count".to_owned(), ArgKind::Number)) {
        problems.push(
            "a plural must declare `count = \"number\"` in `args`; the count chooses the form"
                .to_owned(),
        );
    }
    let label = platform.label.unwrap_or(false);
    if label && (plural.0.contains('\n') || plural.1.contains('\n')) {
        problems.push(
            "a `label` holds no line break; its words are raised to title case on one line"
                .to_owned(),
        );
    }
    let one = check_form("one", &plural.0, &declared, true, problems);
    let other = check_form("other", &plural.1, &declared, false, problems);
    let (one, other) = (one?, other?);
    // GNOME raises a label's forms by the rule for a text; Android takes them as written.
    let gnome = if label {
        Forms::Plural {
            one: parse_text(&title_case(&plural.0)).ok()?,
            other: parse_text(&title_case(&plural.1)).ok()?,
        }
    } else {
        Forms::Plural {
            one: one.clone(),
            other: other.clone(),
        }
    };
    let android = Forms::Plural { one, other };
    Some(entry(key, note, args, android, gnome))
}

fn entry(
    key: &str,
    note: String,
    args: Vec<(String, ArgKind)>,
    android: Forms,
    gnome: Forms,
) -> Entry {
    Entry {
        key: key.to_owned(),
        note: note.trim().to_owned(),
        args,
        android,
        gnome,
    }
}

/// The fields that make a text's platform forms differ.
struct Platform {
    label: Option<bool>,
    dialog: Option<bool>,
    gnome: Option<String>,
    android: Option<String>,
}

/// Android's and GNOME's form of a single text: each derived from `text` by the rule in
/// docs/design/strings.md ("Capitals"), or that platform's override.
fn single_forms(
    text: &str,
    platform: Platform,
    declared: &[String],
    problems: &mut Vec<String>,
) -> Option<(Text, Text)> {
    let label = platform.label.unwrap_or(false);
    let dialog = platform.dialog.unwrap_or(false);
    if dialog && !label {
        problems.push("`dialog` goes only with `label = true`".to_owned());
    }
    if dialog && (text.ends_with('…') || text.ends_with("...")) {
        problems.push("`dialog` adds the \"…\" itself; remove it from `text`".to_owned());
    }
    if label && text.contains('\n') {
        problems.push(
            "a `label` holds no line break; its words are raised to title case on one line"
                .to_owned(),
        );
    }
    let parsed = check_form("text", text, declared, false, problems);

    let android = text.to_owned();
    let gnome = match (label, dialog) {
        (true, true) => format!("{}…", title_case(text)),
        (true, false) => title_case(text),
        (false, _) => text.to_owned(),
    };
    let android = platform_form("android", platform.android, android, declared, problems);
    let gnome = platform_form("gnome", platform.gnome, gnome, declared, problems);
    parsed?;
    Some((android?, gnome?))
}

/// A platform's form: its override, checked as a text and refused when it equals the
/// derived form, or else the derived form.
fn platform_form(
    field: &str,
    override_text: Option<String>,
    derived: String,
    declared: &[String],
    problems: &mut Vec<String>,
) -> Option<Text> {
    match override_text {
        Some(text) if text == derived => {
            problems.push(format!(
                "`{field}` is the form derived from `text` already; remove it"
            ));
            None
        }
        Some(text) => check_form(field, &text, declared, false, problems),
        // Checked as `text` was: raising capitals and adding "…" break no rule.
        None => parse_text(&derived).ok(),
    }
}

/// Checks one form's text against the whitespace and placeholder rules. `may_omit_count`
/// is set for a plural's `one` form.
fn check_form(
    form: &str,
    text: &str,
    declared: &[String],
    may_omit_count: bool,
    problems: &mut Vec<String>,
) -> Option<Text> {
    if let Some(problem) = whitespace_problem(text) {
        problems.push(format!("`{form}` {problem}"));
        return None;
    }
    let parsed = match parse_text(text) {
        Ok(parsed) => parsed,
        Err(problem) => {
            problems.push(format!("`{form}`: {problem}"));
            return None;
        }
    };
    let used: Vec<&str> = parsed
        .iter()
        .filter_map(|segment| match segment {
            Segment::Placeholder(name) => Some(name.as_str()),
            Segment::Literal(_) => None,
        })
        .collect();
    let before = problems.len();
    for name in &used {
        if !declared.iter().any(|arg| arg == name) {
            problems.push(format!(
                "`{form}` uses {{{name}}}, which `args` does not declare"
            ));
        }
    }
    for name in declared {
        if !used.contains(&name.as_str()) && !(may_omit_count && name == "count") {
            problems.push(format!("`{form}` does not use {{{name}}}"));
        }
    }
    (problems.len() == before).then_some(parsed)
}

/// What is wrong with a text's whitespace, if anything. Android trims whitespace at the
/// ends and collapses runs of spaces, so those would not survive.
fn whitespace_problem(text: &str) -> Option<&'static str> {
    if text.is_empty() {
        return Some("is empty");
    }
    if text.starts_with(char::is_whitespace) {
        return Some("starts with whitespace");
    }
    if text.ends_with(char::is_whitespace) {
        return Some("ends with whitespace");
    }
    if text.contains('\t') {
        return Some("holds a tab");
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return Some("holds a control character other than a line break");
    }
    // A line break is written as the escape `\n`, which Android keeps; only literal
    // spaces collapse.
    if text.contains("  ") {
        return Some("holds two spaces in a row, which Android would collapse to one");
    }
    None
}

const NAME_RULE: &str = "a name is lowercase ASCII letters, digits and single underscores, \
     starts with a letter, does not end with an underscore, and is not a Rust, Kotlin or \
     Java keyword";

/// Keywords of Rust, Kotlin (hard keywords) and Java, which a key or placeholder becomes
/// a name in.
const KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "assert",
    "async",
    "await",
    "become",
    "boolean",
    "box",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "crate",
    "default",
    "do",
    "double",
    "dyn",
    "else",
    "enum",
    "extends",
    "extern",
    "false",
    "final",
    "finally",
    "float",
    "fn",
    "for",
    "fun",
    "gen",
    "goto",
    "if",
    "impl",
    "implements",
    "import",
    "in",
    "instanceof",
    "int",
    "interface",
    "is",
    "let",
    "long",
    "loop",
    "macro",
    "match",
    "mod",
    "move",
    "mut",
    "native",
    "new",
    "null",
    "object",
    "override",
    "package",
    "priv",
    "private",
    "protected",
    "pub",
    "public",
    "ref",
    "return",
    "self",
    "short",
    "static",
    "strictfp",
    "struct",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "trait",
    "transient",
    "true",
    "try",
    "type",
    "typealias",
    "typeof",
    "unsafe",
    "unsized",
    "use",
    "val",
    "var",
    "virtual",
    "void",
    "volatile",
    "when",
    "where",
    "while",
    "yield",
];

/// Whether `name` may be a key or a placeholder name.
pub fn valid_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !name.ends_with('_')
        && !name.contains("__")
        && !KEYWORDS.contains(&name)
}

/// Splits a string into literal text and placeholders. `{{` and `}}` are literal braces.
pub fn parse_text(text: &str) -> Result<Text, String> {
    let mut segments = Vec::new();
    let mut literal = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                literal.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                literal.push('}');
            }
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => name.push(c),
                        None => {
                            return Err(format!(
                                "`{{{name}` is not closed; write `{{{{` for a literal brace"
                            ));
                        }
                    }
                }
                if !valid_name(&name) {
                    return Err(format!(
                        "`{{{name}}}` is not a placeholder; {NAME_RULE}. Write `{{{{` and \
                         `}}}}` for literal braces"
                    ));
                }
                if !literal.is_empty() {
                    segments.push(Segment::Literal(std::mem::take(&mut literal)));
                }
                segments.push(Segment::Placeholder(name));
            }
            '}' => return Err("a lone `}`; write `}}` for a literal brace".to_owned()),
            c => literal.push(c),
        }
    }
    if !literal.is_empty() {
        segments.push(Segment::Literal(literal));
    }
    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(text: &str) -> Segment {
        Segment::Literal(text.to_owned())
    }

    fn ph(name: &str) -> Segment {
        Segment::Placeholder(name.to_owned())
    }

    /// The problems with a catalog that must not parse.
    fn problems(source: &str) -> Vec<String> {
        match parse(source) {
            Ok(catalog) => panic!("parsed, but should not have: {catalog:?}"),
            Err(problems) => problems,
        }
    }

    /// Asserts that the catalog fails with exactly one problem mentioning `expected`.
    fn fails_with(source: &str, expected: &str) {
        let problems = problems(source);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains(expected),
            "{:?} does not mention {expected:?}",
            problems[0]
        );
    }

    #[test]
    fn text_without_placeholders_is_one_literal() {
        assert_eq!(parse_text("Hoard").unwrap(), vec![lit("Hoard")]);
    }

    #[test]
    fn placeholders_are_found_between_literals() {
        assert_eq!(
            parse_text("{done} of {total} files").unwrap(),
            vec![ph("done"), lit(" of "), ph("total"), lit(" files")]
        );
    }

    #[test]
    fn doubled_braces_are_literal_braces() {
        assert_eq!(
            parse_text("a {{b}} {c}").unwrap(),
            vec![lit("a {b} "), ph("c")]
        );
    }

    #[test]
    fn broken_placeholders_are_refused() {
        for text in ["{", "a }", "{name", "{}", "{Name}", "{two words}", "x}y"] {
            assert!(parse_text(text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn names_are_lowercase_words_joined_by_single_underscores() {
        for name in ["app_name", "a", "item2", "upload_progress_3"] {
            assert!(valid_name(name), "{name:?} was refused");
        }
        for name in [
            "", "App", "2fast", "_a", "a_", "a__b", "a-b", "a b", "é", "type", "class", "fun",
            "self",
        ] {
            assert!(!valid_name(name), "{name:?} was accepted");
        }
    }

    #[test]
    fn a_catalog_keeps_the_file_order_and_declared_argument_order() {
        let catalog = parse(
            r#"
            [zebra]
            note = "Last alphabetically, first in the file"
            text = "Z"

            [upload_progress]
            note = "Upload queue header"
            args = { total = "number", done = "number" }
            text = "{done} of {total}"

            [tag_added]
            note = "Toast"
            args = { tag = "text", count = "number" }
            one = "Added {tag} to one item"
            other = "Added {tag} to {count} items"
            "#,
        )
        .unwrap();
        let keys: Vec<&str> = catalog.entries.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["zebra", "upload_progress", "tag_added"]);

        let progress = &catalog.entries[1];
        assert_eq!(
            progress.args,
            [
                ("total".to_owned(), ArgKind::Number),
                ("done".to_owned(), ArgKind::Number)
            ]
        );
        assert_eq!(progress.position("done"), 2);

        let tag = &catalog.entries[2];
        assert_eq!(tag.note, "Toast");
        assert_eq!(
            tag.android,
            Forms::Plural {
                one: vec![lit("Added "), ph("tag"), lit(" to one item")],
                other: vec![
                    lit("Added "),
                    ph("tag"),
                    lit(" to "),
                    ph("count"),
                    lit(" items")
                ],
            }
        );
        assert_eq!(tag.kind("tag"), ArgKind::Text);
    }

    #[test]
    fn toml_syntax_errors_are_reported() {
        fails_with("[a\nnote = ", "TOML");
    }

    #[test]
    fn a_key_must_be_a_valid_name() {
        fails_with("[AppName]\nnote = \"n\"\ntext = \"t\"", "AppName");
    }

    #[test]
    fn a_key_must_be_a_table() {
        fails_with("app_name = \"Hoard\"", "app_name");
    }

    #[test]
    fn unknown_fields_are_refused() {
        fails_with(
            "[a]\nnote = \"n\"\ntext = \"t\"\ncomment = \"c\"",
            "comment",
        );
    }

    #[test]
    fn a_note_is_required_and_not_empty() {
        fails_with("[a]\ntext = \"t\"", "note");
        fails_with("[a]\nnote = \" \"\ntext = \"t\"", "note");
    }

    #[test]
    fn a_note_holds_no_control_character_but_line_breaks() {
        fails_with("[a]\nnote = \"a\\u0007b\"\ntext = \"t\"", "note");
        fails_with("[a]\nnote = \"a\\rb\"\ntext = \"t\"", "note");
        fails_with("[a]\nnote = \"a\\tb\"\ntext = \"t\"", "note");
        parse("[a]\nnote = \"a\\nb\"\ntext = \"t\"").unwrap();
    }

    #[test]
    fn a_placeholder_must_be_declared() {
        fails_with("[a]\nnote = \"n\"\ntext = \"Hello {name}\"", "{name}");
    }

    #[test]
    fn a_declared_placeholder_must_be_used() {
        fails_with(
            "[a]\nnote = \"n\"\nargs = { name = \"text\" }\ntext = \"Hello\"",
            "{name}",
        );
    }

    #[test]
    fn an_argument_kind_is_text_or_number() {
        fails_with(
            "[a]\nnote = \"n\"\nargs = { name = \"string\" }\ntext = \"{name}\"",
            "string",
        );
        fails_with(
            "[a]\nnote = \"n\"\nargs = { name = 1 }\ntext = \"{name}\"",
            "name",
        );
    }

    #[test]
    fn an_argument_name_must_be_valid() {
        fails_with(
            "[a]\nnote = \"n\"\nargs = { Name = \"text\" }\ntext = \"x\"",
            "Name",
        );
    }

    #[test]
    fn a_key_has_text_or_both_plural_forms() {
        fails_with("[a]\nnote = \"n\"", "text");
        fails_with(
            "[a]\nnote = \"n\"\nargs = { count = \"number\" }\ntext = \"{count}\"\nother = \"{count}\"",
            "text",
        );
        fails_with(
            "[a]\nnote = \"n\"\nargs = { count = \"number\" }\nother = \"{count}\"",
            "one",
        );
    }

    #[test]
    fn a_plural_declares_a_count_number() {
        fails_with(
            "[a]\nnote = \"n\"\nargs = { n = \"number\" }\none = \"{n}\"\nother = \"{n}\"",
            "count",
        );
        fails_with(
            "[a]\nnote = \"n\"\nargs = { count = \"text\" }\none = \"{count}\"\nother = \"{count}\"",
            "count",
        );
    }

    #[test]
    fn a_plural_one_form_may_leave_out_only_the_count() {
        let catalog = parse(
            "[a]\nnote = \"n\"\nargs = { count = \"number\" }\none = \"One\"\nother = \"{count}\"",
        )
        .unwrap();
        assert_eq!(catalog.entries.len(), 1);

        fails_with(
            "[a]\nnote = \"n\"\nargs = { count = \"number\" }\none = \"{count}\"\nother = \"Many\"",
            "other",
        );
        fails_with(
            "[a]\nnote = \"n\"\nargs = { tag = \"text\", count = \"number\" }\none = \"One\"\nother = \"{tag} {count}\"",
            "{tag}",
        );
    }

    #[test]
    fn text_whitespace_must_survive_android() {
        for text in [
            "",
            " leading",
            "trailing ",
            "two  spaces",
            "tab\there",
            "bell\u{7}",
        ] {
            let source = format!("[a]\nnote = \"n\"\ntext = {text:?}");
            let problems = problems(&source);
            assert_eq!(problems.len(), 1, "{text:?}: {problems:?}");
        }
        for text in ["line\\nbreak", "One.\\n\\nTwo.", "line \\nbreak"] {
            let source = format!("[a]\nnote = \"n\"\ntext = \"{text}\"");
            let catalog = parse(&source).unwrap();
            let Forms::Single(parsed) = &catalog.entries[0].android else {
                panic!("not a single form");
            };
            assert_eq!(parsed.len(), 1);
        }
    }

    /// A catalog of one key, `a`, with a note and the given fields.
    fn one_key(fields: &str) -> String {
        format!("[a]\nnote = \"n\"\n{fields}")
    }

    /// The single forms of a catalog's only key: Android's, then GNOME's.
    fn single_forms(fields: &str) -> (Text, Text) {
        let catalog = parse(&one_key(fields)).unwrap();
        match (&catalog.entries[0].android, &catalog.entries[0].gnome) {
            (Forms::Single(android), Forms::Single(gnome)) => (android.clone(), gnome.clone()),
            other => panic!("not single forms: {other:?}"),
        }
    }

    #[test]
    fn a_text_is_both_platforms_form_unless_a_label() {
        let (android, gnome) = single_forms("text = \"Details copied to clipboard\"");
        assert_eq!(android, vec![lit("Details copied to clipboard")]);
        assert_eq!(gnome, android);
    }

    #[test]
    fn a_label_is_raised_to_title_case_for_gnome_only() {
        let (android, gnome) = single_forms("text = \"Show or hide the sidebar\"\nlabel = true");
        assert_eq!(android, vec![lit("Show or hide the sidebar")]);
        assert_eq!(gnome, vec![lit("Show or Hide the Sidebar")]);

        let (_, gnome) = single_forms(
            "args = { name = \"text\" }\ntext = \"open {name} in another app\"\nlabel = true",
        );
        assert_eq!(
            gnome,
            vec![lit("Open "), ph("name"), lit(" in Another App")]
        );
    }

    #[test]
    fn a_dialog_label_ends_in_an_ellipsis_on_gnome() {
        let (android, gnome) =
            single_forms("text = \"Open in another app\"\nlabel = true\ndialog = true");
        assert_eq!(android, vec![lit("Open in another app")]);
        assert_eq!(gnome, vec![lit("Open in Another App…")]);
    }

    #[test]
    fn an_override_replaces_its_platforms_form() {
        let (android, gnome) =
            single_forms("text = \"Turn on sharing\"\nlabel = true\ngnome = \"Turn On Sharing\"");
        assert_eq!(android, vec![lit("Turn on sharing")]);
        assert_eq!(gnome, vec![lit("Turn On Sharing")]);

        let (android, gnome) = single_forms("text = \"Sign in\"\nandroid = \"Log in\"");
        assert_eq!(android, vec![lit("Log in")]);
        assert_eq!(gnome, vec![lit("Sign in")]);
    }

    #[test]
    fn a_dialog_must_be_a_label() {
        fails_with(&one_key("text = \"Open\"\ndialog = true"), "dialog");
        fails_with(
            &one_key("text = \"Open\"\nlabel = false\ndialog = true"),
            "dialog",
        );
    }

    #[test]
    fn a_dialog_text_ending_in_an_ellipsis_is_refused() {
        fails_with(
            &one_key("text = \"Open in another app…\"\nlabel = true\ndialog = true"),
            "remove it",
        );
        fails_with(
            &one_key("text = \"Open in another app...\"\nlabel = true\ndialog = true"),
            "remove it",
        );
        parse(&one_key("text = \"Opening…\"\nlabel = true")).unwrap();
    }

    #[test]
    fn a_label_holds_no_line_break() {
        fails_with(
            &one_key("text = \"Try\\nagain\"\nlabel = true"),
            "line break",
        );
        parse(&one_key("text = \"Try\\nagain\"")).unwrap();
    }

    #[test]
    fn a_plural_takes_no_dialog_or_override() {
        let plural = "args = { count = \"number\" }\none = \"One\"\nother = \"{count}\"";
        for (field, value) in [
            ("dialog", "false"),
            ("gnome", "\"{count}\""),
            ("android", "\"{count}\""),
        ] {
            fails_with(&one_key(&format!("{plural}\n{field} = {value}")), field);
        }
    }

    #[test]
    fn a_plural_label_is_raised_for_gnome_only() {
        let catalog = parse(&one_key(
            "args = { count = \"number\" }\none = \"Drop to add 1 file\"\nother = \"Drop to add {count} files\"\nlabel = true",
        ))
        .unwrap();
        let entry = &catalog.entries[0];
        assert_eq!(
            entry.android,
            Forms::Plural {
                one: vec![lit("Drop to add 1 file")],
                other: vec![lit("Drop to add "), ph("count"), lit(" files")],
            }
        );
        assert_eq!(
            entry.gnome,
            Forms::Plural {
                one: vec![lit("Drop to Add 1 File")],
                other: vec![lit("Drop to Add "), ph("count"), lit(" Files")],
            }
        );
        fails_with(
            &one_key(
                "args = { count = \"number\" }\none = \"A\\nb\"\nother = \"{count}\"\nlabel = true",
            ),
            "line break",
        );
    }

    #[test]
    fn an_override_uses_the_same_placeholders_as_the_text() {
        let text = "args = { name = \"text\" }\ntext = \"Open {name}\"\nlabel = true";
        fails_with(&one_key(&format!("{text}\ngnome = \"Open It\"")), "gnome");
        fails_with(
            &one_key(&format!("{text}\nandroid = \"Open {{name}} {{other}}\"")),
            "android",
        );
    }

    #[test]
    fn an_override_equal_to_the_form_it_replaces_is_refused() {
        fails_with(
            &one_key("text = \"Try again\"\nlabel = true\ngnome = \"Try Again\""),
            "gnome",
        );
        fails_with(
            &one_key("text = \"Open\"\nlabel = true\ndialog = true\ngnome = \"Open…\""),
            "gnome",
        );
        fails_with(
            &one_key("text = \"Try again\"\ngnome = \"Try again\""),
            "gnome",
        );
        fails_with(
            &one_key("text = \"Try again\"\nandroid = \"Try again\""),
            "android",
        );
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let problems = problems("[a]\ntext = \"t\"\n\n[b]\nnote = \"n\"\ntext = \"{x}\"");
        assert_eq!(problems.len(), 2, "{problems:?}");
    }
}
