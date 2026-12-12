//! The View Options button and its popover: the sort, its direction, and the tile size
//! (docs/design/gnome-screens.md, View options). The choices are radio items and toggles
//! on the window's actions; this part draws what `order::options` says.

use std::cell::{Cell, RefCell};

use adw::prelude::*;

use super::layout::TileSize;
use super::order::{DirectionRow, Options, SortRow};
use crate::strings;

/// The most the sort list measures high before it scrolls.
const LIST_HEIGHT: i32 = 360;

/// The popover's button, and the parts of the popover that change.
pub struct ViewOptions {
    button: gtk::MenuButton,
    sort_heading: gtk::Label,
    sort_list: gtk::ScrolledWindow,
    sorts: gtk::Box,
    first_separator: gtk::Separator,
    direction: gtk::Box,
    second_separator: gtk::Separator,
    sizes: adw::ToggleGroup,
    shown_sorts: RefCell<Vec<SortRow>>,
    shown_direction: RefCell<DirectionRow>,
    /// Up while the toggle group is set from the window's size, which is not a choice.
    setting: Cell<bool>,
}

/// A heading above a section.
fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["heading"])
        .build()
}

/// A radio item that sets `action` to `target`, in the group of `first`.
fn radio(
    label: &str,
    action: &str,
    target: &str,
    first: Option<&gtk::CheckButton>,
) -> gtk::CheckButton {
    let item = gtk::CheckButton::builder()
        .label(label)
        .action_name(action)
        .action_target(&target.to_variant())
        .build();
    item.set_group(first);
    item
}

/// Removes every child of `container`.
fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

/// Whether the direction's section has anything in it, and so its separator.
fn has_direction(direction: &DirectionRow) -> bool {
    *direction != DirectionRow::None
}

impl ViewOptions {
    pub fn new() -> ViewOptions {
        let sort_heading = heading(strings::view_options_sort());
        let sorts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let sort_list = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(LIST_HEIGHT)
            .child(&sorts)
            .build();
        let first_separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        let direction = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let second_separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        let sizes = adw::ToggleGroup::new();
        for size in TileSize::ALL {
            let icon = gtk::Image::builder()
                .icon_name("view-grid-symbolic")
                .pixel_size(size.icon_pixels())
                .build();
            sizes.add(
                adw::Toggle::builder()
                    .name(size.name())
                    .tooltip(match size {
                        TileSize::Small => strings::tile_size_small(),
                        TileSize::Medium => strings::tile_size_medium(),
                        TileSize::Large => strings::tile_size_large(),
                        TileSize::ExtraLarge => strings::tile_size_extra_large(),
                    })
                    .child(&icon)
                    .build(),
            );
        }

        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        content.set_margin_top(12);
        content.set_margin_bottom(12);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.append(&sort_heading);
        content.append(&sort_list);
        content.append(&first_separator);
        content.append(&direction);
        content.append(&second_separator);
        content.append(&heading(strings::tile_size()));
        content.append(&sizes);
        let popover = gtk::Popover::new();
        popover.set_child(Some(&content));
        let button = gtk::MenuButton::builder()
            .icon_name("view-sort-descending-symbolic")
            .tooltip_text(strings::view_options())
            .popover(&popover)
            .build();

        let options = ViewOptions {
            button,
            sort_heading,
            sort_list,
            sorts,
            first_separator,
            direction,
            second_separator,
            sizes,
            shown_sorts: RefCell::new(Vec::new()),
            shown_direction: RefCell::new(DirectionRow::None),
            setting: Cell::new(false),
        };
        options.show(None);
        options
    }

    pub fn button(&self) -> &gtk::MenuButton {
        &self.button
    }

    /// Connects the toggle group to `choose`, called with the size the person chose.
    pub fn connect_size(self: &std::rc::Rc<Self>, choose: impl Fn(TileSize) + 'static) {
        let options = std::rc::Rc::downgrade(self);
        self.sizes.connect_active_name_notify(move |group| {
            let Some(options) = options.upgrade() else {
                return;
            };
            if options.setting.get() {
                return;
            }
            if let Some(size) = group
                .active_name()
                .and_then(|name| TileSize::from_name(&name))
            {
                choose(size);
            }
        });
    }

    /// Pops the popover up.
    pub fn popup(&self) {
        self.button.popup();
    }

    /// Marks `size` as the active one, which is not a choice.
    pub fn set_size(&self, size: TileSize) {
        self.setting.set(true);
        self.sizes.set_active_name(Some(size.name()));
        self.setting.set(false);
    }

    /// Shows the sort and direction sections for `options`, rebuilding only what changed;
    /// with none, Tile Size alone.
    pub fn show(&self, options: Option<&Options>) {
        let offered = options.is_some();
        self.sort_heading.set_visible(offered);
        self.sort_list.set_visible(offered);
        self.second_separator.set_visible(offered);
        let has_direction = options.is_some_and(|options| has_direction(&options.direction));
        self.first_separator.set_visible(has_direction);
        self.direction.set_visible(has_direction);
        let Some(options) = options else {
            return;
        };
        if *self.shown_sorts.borrow() != options.sorts {
            clear(&self.sorts);
            let mut first: Option<gtk::CheckButton> = None;
            for row in &options.sorts {
                let item = radio(&row.name, "win.sort", &row.target, first.as_ref());
                self.sorts.append(&item);
                first.get_or_insert(item);
            }
            *self.shown_sorts.borrow_mut() = options.sorts.clone();
        }
        // The pair's words and order, and the item chosen: the item follows the action.
        let wanted = match &options.direction {
            DirectionRow::Pair {
                descending,
                ascending,
                ascending_first,
                ..
            } => DirectionRow::Pair {
                descending,
                ascending,
                ascending_first: *ascending_first,
                chosen_descending: true,
            },
            other => other.clone(),
        };
        if *self.shown_direction.borrow() != wanted {
            clear(&self.direction);
            match &wanted {
                DirectionRow::None => {}
                DirectionRow::ShuffleAgain => {
                    let label = gtk::Label::builder()
                        .label(strings::shuffle_again())
                        .xalign(0.0)
                        .halign(gtk::Align::Start)
                        .build();
                    let again = gtk::Button::builder()
                        .child(&label)
                        .action_name("win.shuffle-again")
                        .css_classes(["flat"])
                        .build();
                    self.direction.append(&again);
                }
                DirectionRow::Pair {
                    descending,
                    ascending,
                    ascending_first,
                    ..
                } => {
                    let down = (*descending, "desc");
                    let up = (*ascending, "asc");
                    let (first, second) = if *ascending_first {
                        (up, down)
                    } else {
                        (down, up)
                    };
                    let first = radio(first.0, "win.sort-direction", first.1, None);
                    let second = radio(second.0, "win.sort-direction", second.1, Some(&first));
                    self.direction.append(&first);
                    self.direction.append(&second);
                }
            }
            *self.shown_direction.borrow_mut() = wanted;
        }
    }
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_with_no_direction_has_no_section_for_it() {
        assert!(!has_direction(&DirectionRow::None));
        assert!(has_direction(&DirectionRow::ShuffleAgain));
        assert!(has_direction(&DirectionRow::Pair {
            descending: "a",
            ascending: "b",
            ascending_first: false,
            chosen_descending: true,
        }));
    }
}
