//! What the rows of the tag entry's suggestions and of the search's share
//! (docs/design/gnome-screens.md, Suggestions).

use gtk::prelude::*;
use hoard_core::query::{Suggestion, SuggestionKind, TextSpan};

use crate::strings;

/// The bytes of `shown` the run `bold` (in characters) covers; none for an empty run.
pub fn bold_bytes(shown: &str, bold: TextSpan) -> Option<(usize, usize)> {
    let chars = shown.chars().count();
    let start = (bold.start as usize).min(chars);
    let end = (bold.end as usize).clamp(start, chars);
    let byte = |at: usize| shown.char_indices().nth(at).map_or(shown.len(), |(i, _)| i);
    (start != end).then(|| (byte(start), byte(end)))
}

/// A label of `text` with the bytes `bold` in bold, dimmed when `dim`; the text is shown
/// as it is, cut with an ellipsis when the row is narrower than it.
pub fn label(text: &str, bold: Option<(usize, usize)>, dim: bool) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    if dim {
        label.add_css_class("dim-label");
    }
    if let Some((start, end)) = bold {
        let attributes = gtk::pango::AttrList::new();
        let mut weight = gtk::pango::AttrInt::new_weight(gtk::pango::Weight::Bold);
        weight.set_start_index(start as u32);
        weight.set_end_index(end as u32);
        attributes.insert(weight);
        label.set_attributes(Some(&attributes));
    }
    label
}

/// A suggestion's row: the tag icon, its name with the typed part in bold, a dimmed
/// "in anatomy" or "also called sketchbook", and at the end the items it has.
pub fn tag_row(suggestion: &Suggestion) -> gtk::Box {
    let row = gtk::Box::builder().spacing(8).build();
    row.append(&gtk::Image::from_icon_name("tag-symbolic"));
    let SuggestionKind::Tag {
        name,
        parent,
        item_count,
        alias,
        ..
    } = &suggestion.kind
    else {
        return row;
    };
    let bold = bold_bytes(&suggestion.shown, suggestion.bold);
    if *alias {
        row.append(&label(name, None, false));
        // The alias ends the words, and the typed run is bold inside it.
        let words = strings::search_tag_alias(&suggestion.shown);
        let bold = words
            .strip_suffix(suggestion.shown.as_str())
            .zip(bold)
            .map(|(before, (start, end))| (before.len() + start, before.len() + end));
        row.append(&label(&words, bold, true));
    } else {
        row.append(&label(&suggestion.shown, bold, false));
        if let Some(parent) = parent {
            row.append(&label(&strings::search_tag_parent(parent), None, true));
        }
    }
    row.append(&gtk::Box::builder().hexpand(true).build());
    let count = label(&item_count.to_string(), None, true);
    // The count stays whole.
    count.set_ellipsize(gtk::pango::EllipsizeMode::None);
    row.append(&count);
    row
}

/// A search key's row: the key with the typed part in bold, no icon, nothing at its end.
pub fn field_row(suggestion: &Suggestion) -> gtk::Box {
    let row = gtk::Box::builder().spacing(8).build();
    let bold = bold_bytes(&suggestion.shown, suggestion.bold);
    row.append(&label(&suggestion.shown, bold, false));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_matched_run_is_bold_in_bytes() {
        let bold = |shown, start, end| bold_bytes(shown, TextSpan { start, end });
        assert_eq!(bold("ab", 0, 1), Some((0, 1)));
        assert_eq!(bold("éé x", 1, 3), Some((2, 5)));
        assert_eq!(bold("ab", 1, 90), Some((1, 2)));
        assert_eq!(bold("ab", 1, 1), None);
    }
}
