//! The Hoard GNOME app.

/// User-facing text, generated from `strings/catalog.toml` by `cargo xtask strings`.
mod strings;

fn main() {}

#[cfg(test)]
mod tests {
    use super::strings;

    #[test]
    fn generated_strings_fill_their_placeholders() {
        assert_eq!(strings::app_name(), "Hoard");
        assert_eq!(strings::core_version("1.2.3"), "hoard-core 1.2.3");
        assert_eq!(strings::upload_progress(3, 10), "3 of 10 files uploaded");
        assert_eq!(
            strings::server_disk_full(95),
            "The server's disk is 95% full"
        );
    }

    #[test]
    fn generated_plurals_choose_their_form_by_count() {
        assert_eq!(strings::items_selected(1), "One item selected");
        assert_eq!(strings::items_selected(0), "0 items selected");
        assert_eq!(strings::items_selected(2), "2 items selected");
        assert_eq!(strings::tag_added("cats", 1), "Added cats to one item");
        assert_eq!(strings::tag_added("cats", 7), "Added cats to 7 items");
    }
}
