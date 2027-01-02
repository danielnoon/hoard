//! The header shown in the content header's place while items are being selected
//! (docs/design/gnome-screens.md, The header while selecting).

use adw::prelude::*;

use crate::search::Width;
use crate::strings;

/// The header's title with `count` items selected.
fn title(count: u64) -> String {
    match count {
        0 => strings::select_items().to_owned(),
        _ => strings::selected_count(count),
    }
}

pub struct SelectionHeader {
    bar: adw::HeaderBar,
    sidebar: gtk::ToggleButton,
    select_all: gtk::Button,
    title: adw::WindowTitle,
}

impl SelectionHeader {
    /// The header, hidden, over the sidebar `split` shows; `select_all` and `cancel` are
    /// called by its buttons.
    pub fn new(
        split: &adw::OverlaySplitView,
        select_all: impl Fn() + 'static,
        cancel: impl Fn() + 'static,
    ) -> SelectionHeader {
        let title = adw::WindowTitle::new("", "");
        let bar = adw::HeaderBar::builder()
            .title_widget(&title)
            .visible(false)
            .build();
        let sidebar = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text(strings::show_sidebar())
            .build();
        split
            .bind_property("show-sidebar", &sidebar, "active")
            .bidirectional()
            .sync_create()
            .build();
        bar.pack_start(&sidebar);
        let all = gtk::Button::new();
        all.connect_clicked(move |_| select_all());
        bar.pack_start(&all);
        let stop = gtk::Button::with_label(strings::cancel());
        stop.connect_clicked(move |_| cancel());
        bar.pack_end(&stop);
        let header = SelectionHeader {
            bar,
            sidebar,
            select_all: all,
            title,
        };
        header.set_width(Width::Wide);
        header
    }

    pub fn widget(&self) -> &adw::HeaderBar {
        &self.bar
    }

    /// Lays the header out for a window as wide as `width`: the sidebar's button while the
    /// sidebar slides over the content, and Select All as an icon in the narrowest.
    pub fn set_width(&self, width: Width) {
        self.sidebar.set_visible(width != Width::Wide);
        if width == Width::Narrow {
            self.select_all.set_icon_name("edit-select-all-symbolic");
            self.select_all
                .set_tooltip_text(Some(strings::select_all()));
        } else {
            self.select_all.set_label(strings::select_all());
            self.select_all.set_tooltip_text(None);
        }
    }

    /// Whether the window controls at the end are the header's.
    pub fn set_show_end_title_buttons(&self, shown: bool) {
        self.bar.set_show_end_title_buttons(shown);
    }

    /// Shows the header with `count` items selected, or hides it with none being.
    pub fn show(&self, count: Option<u64>) {
        if let Some(count) = count {
            self.title.set_title(&title(count));
        }
        self.bar.set_visible(count.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_says_how_many_are_selected() {
        assert_eq!(title(0), "Select Items");
        assert_eq!(title(1), "1 Selected");
        assert_eq!(title(12), "12 Selected");
        // Digits are not grouped.
        assert_eq!(title(1204), "1204 Selected");
    }
}
