//! The Tiling layouts as pictures: the thumbnail of each layout, the picker that shows them as a
//! grid of small cards and the one-colour icon the Ilha's Widget of the Tiling wears. One
//! component for the Painel de Configurações' Tiling page and for the Painel do Widget of the Ilha.
//!
//! Every picture is drawn from [`koema_config::layout_shapes`], the arrangement Koema Comp makes
//! with no gap: rounded rectangles in the Tema's colours (CSS nodes, `layout-tile`, the first of
//! them, the Janela principal, with the accent), not images.
use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*, subclass::prelude::*};
use koema_config::{
    koema_comp::{CustomLayout, TilingLayout},
    layout_shapes::{SAMPLE, Tile, shapes},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
/// One layout to choose.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// Its name as Koema Comp knows it: `bsp`, `columns`, or the file of `layouts/`.
    pub name: String,
    /// What the user reads.
    pub label: String,
    /// Where each window of a sample goes.
    pub tiles: Vec<Tile>,
}
/// The pieces of `name`, a layout of the seven or one of `custom`, those of `layouts/`; one that
/// is none of them (a name Koema Comp told that the folder no longer has) is a single window.
pub fn tiles_of(name: &str, count: usize, custom: &[Arc<CustomLayout>]) -> Vec<Tile> {
    let layout = TilingLayout::VALUES
        .iter()
        .find(|(_, builtin)| *builtin == name)
        .map(|(layout, _)| layout.clone())
        .or_else(|| {
            let found = custom.iter().find(|layout| layout.name == name)?;
            Some(TilingLayout::Custom(found.clone()))
        });
    match layout {
        Some(layout) => shapes(&layout, count),
        None => shapes(&TilingLayout::Columns, 1),
    }
}
/// The layouts of `names`, in their order, each with its label and its thumbnail.
pub fn choices(names: &[String], custom: &[Arc<CustomLayout>]) -> Vec<Choice> {
    names
        .iter()
        .map(|name| Choice {
            name: name.clone(),
            label: TilingLayout::label(name),
            tiles: tiles_of(name, SAMPLE, custom),
        })
        .collect()
}
/// The seven layouts of Koema Comp and then those of `layouts/`: what a Painel offers when it has
/// no list from Koema Comp.
pub fn names_with(custom: &[Arc<CustomLayout>]) -> Vec<String> {
    let seven = TilingLayout::VALUES.iter().map(|(_, name)| (*name).to_owned());
    seven
        .chain(custom.iter().map(|layout| layout.name.clone()))
        .collect()
}
/// How a [`Thumb`] is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The card of the picker: a small screen with the windows in it.
    Card,
    /// The Widget's icon: the windows alone, in the colour of the text.
    Icon,
    /// The same icon, twice the size, for the card that says a change.
    IconLarge,
}
impl Look {
    /// The size in pixels, the room between two windows and the room around them.
    fn measures(self) -> ((i32, i32), i32, i32) {
        match self {
            Look::Card => ((72, 44), 4, 6),
            Look::Icon => ((16, 16), 2, 1),
            Look::IconLarge => ((32, 32), 4, 2),
        }
    }
    fn class(self) -> &'static str {
        match self {
            Look::Card => "layout-thumb",
            Look::Icon | Look::IconLarge => "layout-glyph",
        }
    }
}
mod imp {
    use super::*;
    /// A fixed-size box that puts a rounded rectangle for each tile.
    #[derive(Default)]
    pub struct Thumb {
        pub look: Cell<Option<Look>>,
        pub tiles: RefCell<Vec<(Tile, gtk::Box)>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Thumb {
        const NAME: &'static str = "KoemaLayoutThumb";
        type Type = super::Thumb;
        type ParentType = gtk::Widget;
        fn class_init(class: &mut Self::Class) {
            class.set_css_name("layout-thumb");
            // a picture: the name of what it shows is its parent's
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }
    impl ObjectImpl for Thumb {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }
    impl WidgetImpl for Thumb {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let ((width, height), ..) = self.look.get().unwrap_or(Look::Card).measures();
            let size = if orientation == gtk::Orientation::Horizontal {
                width
            } else {
                height
            };
            (size, size, -1, -1)
        }
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let _ = baseline;
            let (_, gap, around) = self.look.get().unwrap_or(Look::Card).measures();
            let (inner_w, inner_h) = (width - 2 * around, height - 2 * around);
            // the edges of the cuts are rounded once, so that two neighbours share one
            let edge = |from: f64, whole: i32| (from * f64::from(whole)).round() as i32;
            for (tile, view) in self.tiles.borrow().iter() {
                let (x0, x1) = (edge(tile.x, inner_w), edge(tile.x + tile.w, inner_w));
                let (y0, y1) = (edge(tile.y, inner_h), edge(tile.y + tile.h, inner_h));
                // half the gap off each side that has a neighbour, none at the picture's edge
                let (left, top) = (if x0 > 0 { gap / 2 } else { 0 }, if y0 > 0 { gap / 2 } else { 0 });
                let right = if x1 < inner_w { gap - gap / 2 } else { 0 };
                let bottom = if y1 < inner_h { gap - gap / 2 } else { 0 };
                let (w, h) = ((x1 - x0 - left - right).max(1), (y1 - y0 - top - bottom).max(1));
                let at = gtk::graphene::Point::new((around + x0 + left) as f32, (around + y0 + top) as f32);
                view.allocate(w, h, -1, Some(gtk::gsk::Transform::new().translate(&at)));
            }
        }
    }
}
glib::wrapper! {
    /// A picture of a layout: one rounded rectangle for each window, the first the Janela
    /// principal. The Tema colours it by the nodes `layout-thumb` (or `layout-glyph`) and, in
    /// them, `layout-tile` and `layout-tile.main`.
    pub struct Thumb(ObjectSubclass<imp::Thumb>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Thumb {
    pub fn new(look: Look) -> Self {
        let thumb: Self = glib::Object::new();
        thumb.imp().look.set(Some(look));
        thumb.add_css_class(look.class());
        if look == Look::IconLarge {
            thumb.add_css_class("large");
        }
        thumb.set_can_target(false);
        thumb.set_can_focus(false);
        // a picture is its own size, in the middle of what holds it, not stretched to it: the
        // thumbnails of the cards are all alike, whatever the width of the names under them
        thumb.set_halign(gtk::Align::Center);
        thumb.set_valign(gtk::Align::Center);
        thumb
    }
    /// Draws `tiles`, in place of what it drew.
    pub fn show(&self, tiles: &[Tile]) {
        let imp = self.imp();
        if imp.tiles.borrow().iter().map(|(tile, _)| tile).eq(tiles) {
            return;
        }
        for (_, view) in imp.tiles.borrow_mut().drain(..) {
            view.unparent();
        }
        for (place, tile) in tiles.iter().enumerate() {
            let view = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            view.add_css_class("layout-tile");
            if place == 0 {
                view.add_css_class("main");
            }
            view.set_parent(self);
            imp.tiles.borrow_mut().push((*tile, view));
        }
        self.queue_resize();
    }
    /// The look it was made with.
    pub fn look(&self) -> Look {
        self.imp().look.get().unwrap_or(Look::Card)
    }
}
/// How many windows the icon of the layout `name` draws: three, or four where three would look like
/// another layout (BSP and the stacks, which only tell apart from four) and in the grid.
fn windows_in_icon(name: &str) -> usize {
    match name {
        "bsp" | "vertical_stack" | "horizontal_stack" | "grid" => 4,
        _ => 3,
    }
}
/// The icon of a layout: its windows in a few, in the colour of the text, for the Ilha.
pub fn icon_of(name: &str, custom: &[Arc<CustomLayout>]) -> Thumb {
    let icon = Thumb::new(Look::Icon);
    show_icon(&icon, Some(name), custom);
    icon
}
/// Draws in `icon`, made by [`icon_of`], the layout `name`, or the icon of the Tiling off for
/// none: a window with nothing in it.
pub fn show_icon(icon: &Thumb, name: Option<&str>, custom: &[Arc<CustomLayout>]) {
    let tiles = match name {
        Some(name) => tiles_of(name, windows_in_icon(name), custom),
        None => vec![Tile {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        }],
    };
    icon.show(&tiles);
    match name {
        Some(_) => icon.remove_css_class("off"),
        None => icon.add_css_class("off"),
    }
}
/// The button of the Ilha's Widget of the Tiling, with the icon of the layout `name` (the Tiling
/// off for none) and its icon, to be changed with [`show_icon`]. The Tema colours it by
/// `island-tiling` and, in it, `on` or `off`.
pub fn island_button(name: Option<&str>) -> (gtk::Button, Thumb) {
    let icon = Thumb::new(Look::Icon);
    show_icon(&icon, name, &[]);
    let button = gtk::Button::builder().child(&icon).build();
    button.add_css_class("flat");
    button.add_css_class("island-tiling");
    button.add_css_class(if name.is_some() { "on" } else { "off" });
    (button, icon)
}
/// A grid of cards, one for each layout: the thumbnail, the name under it, the chosen one marked.
/// The arrows go between the cards and Enter chooses; each card is read as its layout's name.
#[derive(Clone)]
pub struct Picker {
    root: gtk::FlowBox,
    /// The names of the cards now, in order, so that a card is not made again for the same list.
    names: Rc<RefCell<Vec<String>>>,
    /// Set while the picker is moved to what it is told, which chooses nothing.
    showing: Rc<Cell<bool>>,
}
impl Picker {
    /// A picker that calls `chosen` with the name of a layout the user chooses.
    pub fn new(chosen: impl Fn(&str) + 'static) -> Self {
        let root = gtk::FlowBox::builder()
            // the mark is the Área's layout and nothing else: the arrows go over the cards without
            // marking each one, and only Enter or a click chooses
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(true)
            .homogeneous(true)
            .min_children_per_line(2)
            .max_children_per_line(4)
            .row_spacing(8)
            .column_spacing(8)
            .valign(gtk::Align::Start)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        root.add_css_class("layout-picker");
        root.update_property(&[gtk::accessible::Property::Label(&gettext("Layout"))]);
        let names: Rc<RefCell<Vec<String>>> = Rc::default();
        let showing = Rc::new(Cell::new(false));
        let (list, moved) = (names.clone(), showing.clone());
        root.connect_child_activated(move |_, card| {
            if moved.get() {
                return;
            }
            if let Some(name) = list.borrow().get(card.index() as usize) {
                chosen(name);
            }
        });
        Self { root, names, showing }
    }
    /// The grid, to put where it goes.
    pub fn widget(&self) -> &gtk::FlowBox {
        &self.root
    }
    /// Shows `choices`, the layout `selected` marked, to be chosen or not (`sensitive`).
    pub fn show(&self, choices: &[Choice], selected: Option<&str>, sensitive: bool) {
        self.showing.set(true);
        let same = (self.names.borrow().iter()).eq(choices.iter().map(|choice| &choice.name));
        if !same {
            self.root.remove_all();
            for choice in choices {
                self.root.append(&card(choice));
            }
            *self.names.borrow_mut() = choices.iter().map(|choice| choice.name.clone()).collect();
        } else {
            // the tiles of a layout of `layouts/` edited since
            for (place, choice) in choices.iter().enumerate() {
                let thumb = self
                    .root
                    .child_at_index(place as i32)
                    .and_then(|card| thumb_of(&card));
                if let Some(thumb) = thumb {
                    thumb.show(&choice.tiles);
                }
            }
        }
        for (place, choice) in choices.iter().enumerate() {
            if let Some(card) = self.root.child_at_index(place as i32) {
                mark(&card, selected == Some(choice.name.as_str()));
            }
        }
        self.root.set_sensitive(sensitive);
        self.showing.set(false);
    }
}
/// A card of the picker: the thumbnail and the layout's name.
fn card(choice: &Choice) -> gtk::FlowBoxChild {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.set_halign(gtk::Align::Center);
    let thumb = Thumb::new(Look::Card);
    thumb.show(&choice.tiles);
    let name = gtk::Label::builder()
        .label(&choice.label)
        // a long name takes a second line, as "Pilha para ultrawide" does: nothing is cut
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::Word)
        .justify(gtk::Justification::Center)
        .lines(2)
        .max_width_chars(12)
        .valign(gtk::Align::Start)
        .build();
    name.add_css_class("layout-name");
    column.append(&thumb);
    column.append(&name);
    let card = gtk::FlowBoxChild::builder().child(&column).build();
    card.add_css_class("layout-card");
    card.update_property(&[gtk::accessible::Property::Label(&choice.label)]);
    card.set_tooltip_text(Some(&choice.label));
    // the state a screen reader hears is put again once the card is on the screen: a mark made
    // while it was being built is not heard
    card.connect_map(|card| {
        card.update_state(&[gtk::accessible::State::Selected(Some(
            card.has_css_class("chosen"),
        ))]);
    });
    card
}
/// Marks `card` as the layout the Área has, or takes the mark off: for the Tema (`chosen`) and for
/// a screen reader.
fn mark(card: &gtk::FlowBoxChild, chosen: bool) {
    match chosen {
        true => card.add_css_class("chosen"),
        false => card.remove_css_class("chosen"),
    }
    card.update_state(&[gtk::accessible::State::Selected(Some(chosen))]);
}
fn thumb_of(card: &gtk::FlowBoxChild) -> Option<Thumb> {
    card.child()?.first_child()?.downcast().ok()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_choices_are_the_seven_and_then_the_folder_with_their_names_in_portuguese() {
        let custom = vec![Arc::new(CustomLayout {
            name: "leitura".into(),
            columns: vec![],
        })];
        let names = names_with(&custom);
        assert_eq!(names.len(), 8);
        assert_eq!(names[0], "bsp");
        assert_eq!(names[7], "leitura");
        let again: Vec<String> = names;
        let all = choices(&again[..2], &custom);
        assert_eq!(all[1].name, "columns");
        assert_eq!(all[1].tiles.len(), SAMPLE);
        assert_eq!(all[1].label, TilingLayout::label("columns"));
    }
    #[test]
    fn a_layout_that_is_not_there_is_a_single_window() {
        assert_eq!(tiles_of("gone", SAMPLE, &[]).len(), 1);
    }
}
