//! The pieces every page of the Painel is drawn with, so that the 25 of them look like one:
//! a page is a [`page_head`] (its title and the line of what it is for), its [`section`]s, each a
//! title over a [`Group`], which is one card whose [`line`]s are the options, set apart by a
//! hairline. (The Glossary calls a section with its card a Grupo, an option group; the names here
//! stay as the pages already use them.) A line has its icon, its name and its description on the left and its control on
//! the right, or on a strip of its own under them when the control is too wide to sit there.
//! The page's column is a [`Clamp`], which is never wider than [`COLUMN`].
//!
//! Spaces are the identity's, multiples of 4: 24 between sections, 8 between a title and its
//! card, 32 around the page (`painel.css` has the other measures).

use std::cell::Cell;

use gtk4::{self as gtk, gio, glib, graphene, gsk, prelude::*, subclass::prelude::*};

/// The widest the content of a page is, in pixels: past it, a control would sit far from its
/// name on a wide monitor.
pub const COLUMN: i32 = 720;
/// The space around a page's content, and the most the column takes besides [`COLUMN`].
pub const MARGIN: i32 = 32;
/// Between the sections of a page.
pub const SECTION_GAP: i32 = 24;
/// The style classes of a [`section`] and of a [`line`]: what the search reads off a page to find
/// the lines on it and the section each is in.
pub const SECTION: &str = "section";
pub const LINE: &str = "setting";
/// The second class of a line that stands for something in a list a service gives (a network in
/// range, a paired device, an update): drawn as a line, and not one the search finds.
pub const ITEM: &str = "item";

mod imp {
    use super::*;

    /// Its one child as wide as there is, up to `max`, in the middle.
    #[derive(Default)]
    pub struct Clamp {
        pub max: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Clamp {
        const NAME: &'static str = "KoemaClamp";
        type Type = super::Clamp;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("clamp");
        }
    }

    impl ObjectImpl for Clamp {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Clamp {
        // as the child's: with the default, constant size, the page's height would be asked of the
        // child with no width, as if no text wrapped, and a long page could not be scrolled to its end
        fn request_mode(&self) -> gtk::SizeRequestMode {
            self.obj()
                .first_child()
                .map_or(gtk::SizeRequestMode::ConstantSize, |child| child.request_mode())
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().first_child() else {
                return (0, 0, -1, -1);
            };
            let max = self.max.get();
            match orientation {
                gtk::Orientation::Horizontal => {
                    let (minimum, natural, _, _) = child.measure(orientation, for_size);
                    (minimum, natural.min(max).max(minimum), -1, -1)
                }
                _ => {
                    // the child is that wide when it is given more than it takes
                    let width = if for_size < 0 { -1 } else { for_size.min(max) };
                    child.measure(orientation, width)
                }
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let Some(child) = self.obj().first_child() else {
                return;
            };
            let wide = width
                .min(self.max.get())
                .max(child.measure(gtk::Orientation::Horizontal, -1).0);
            let at = graphene::Point::new(((width - wide) / 2).max(0) as f32, 0.0);
            child.allocate(wide, height, baseline, Some(gsk::Transform::new().translate(&at)));
        }
    }
}

glib::wrapper! {
    /// A box for one child that keeps it from growing past a width and puts it in the middle.
    pub struct Clamp(ObjectSubclass<imp::Clamp>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Clamp {
    pub fn new(child: &impl IsA<gtk::Widget>, max: i32) -> Self {
        let clamp: Self = glib::Object::new();
        clamp.imp().max.set(max);
        child.set_parent(&clamp);
        clamp
    }
}

/// The top of a page: its title, large, and under it, in a secondary colour, one line on what
/// the page is for.
pub fn page_head(title: &str, about: &str) -> gtk::Box {
    let head = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let title = gtk::Label::builder().label(title).xalign(0.0).wrap(true).build();
    title.add_css_class("page-title");
    head.append(&title);
    // no line for a head with nothing to say: an empty one is a line's height of space
    let about = gtk::Label::builder()
        .label(about)
        .xalign(0.0)
        .wrap(true)
        .visible(!about.is_empty())
        .build();
    about.add_css_class("page-about");
    head.append(&about);
    head
}

/// The one line a page says when every line of it is out of reach for the same reason (see
/// `view::sync_notice`): hidden until then, under the title.
pub fn notice() -> gtk::Label {
    let notice = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .visible(false)
        .build();
    notice.add_css_class("page-notice");
    notice
}

/// A section: its small title, 8 above its card, and the card. The title is the section's first
/// child, which is how the search says what section a line is in.
pub fn section(title: &str) -> (gtk::Box, Group) {
    let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
    section.add_css_class(SECTION);
    let label = gtk::Label::builder().label(title).xalign(0.0).wrap(true).build();
    label.add_css_class("section-title");
    section.append(&label);
    let group = Group::new();
    section.append(&group.root);
    (section, group)
}

/// One card for the lines of a section, with a hairline between each and the next.
#[derive(Clone)]
pub struct Group {
    pub root: gtk::Box,
    /// What each line is wrapped in, with the hairline over it.
    wrapped: std::rc::Rc<std::cell::RefCell<Vec<(gtk::Box, gtk::Separator)>>>,
}

impl Group {
    pub fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("card");
        root.add_css_class("group");
        root.set_overflow(gtk::Overflow::Hidden);
        Self {
            root,
            wrapped: Default::default(),
        }
    }

    /// Puts `line` last in the card. Whatever its own visibility says, the hairline goes only
    /// between two lines that are shown.
    pub fn append(&self, line: &impl IsA<gtk::Widget>) {
        let hairline = gtk::Separator::new(gtk::Orientation::Horizontal);
        hairline.add_css_class("hairline");
        let wrapper = gtk::Box::new(gtk::Orientation::Vertical, 0);
        wrapper.append(&hairline);
        wrapper.append(line);
        // the line hides and shows its place in the card
        line.bind_property("visible", &wrapper, "visible")
            .sync_create()
            .build();
        self.root.append(&wrapper);
        self.wrapped.borrow_mut().push((wrapper.clone(), hairline));
        let group = self.clone();
        wrapper.connect_visible_notify(move |_| group.place_hairlines());
        self.place_hairlines();
    }

    /// Takes `line`, put in with [`Group::append`], out of the card.
    pub fn remove(&self, line: &impl IsA<gtk::Widget>) {
        if let Some(wrapper) = line.parent().and_downcast::<gtk::Box>() {
            self.root.remove(&wrapper);
            self.wrapped.borrow_mut().retain(|(w, _)| *w != wrapper);
            self.place_hairlines();
        }
    }

    /// The hairline over every shown line but the first.
    fn place_hairlines(&self) {
        let mut first = true;
        for (wrapper, hairline) in self.wrapped.borrow().iter() {
            if wrapper.is_visible() {
                hairline.set_visible(!first);
                first = false;
            }
        }
    }
}

impl Default for Group {
    fn default() -> Self {
        Self::new()
    }
}

/// The parts of a line of a [`Group`].
pub struct Line {
    pub root: gtk::Box,
    pub icon: Option<gtk::Image>,
    pub name: gtk::Label,
    pub description: gtk::Label,
    /// The name, and after it what goes beside the name (the button that puts the option back to
    /// its default).
    pub heading: gtk::Box,
    /// The name and the description, with whatever else says something of the option.
    pub text: gtk::Box,
    /// At the right of the text, centred up and down: where a control that is short goes.
    pub end: gtk::Box,
    /// Under the text, as wide as the line: where a control that is long goes.
    pub strip: gtk::Box,
}

/// A line of a card: the `icon` (if it has one) at the left, the `name` and under it the
/// `description` (three lines at the column's width, more when the window is narrow or the text
/// large: never cut), and room for a control on the right or on a strip.
pub fn line(icon: Option<&str>, name: &str, description: &str) -> Line {
    // a group: what is inside one option's line is read as that option's
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    root.add_css_class(LINE);
    let main = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    main.add_css_class("setting-main");
    let icon = icon.map(|icon| {
        let image = self::icon(icon);
        image.set_pixel_size(20);
        image.set_valign(gtk::Align::Center);
        image.add_css_class("card-icon");
        main.append(&image);
        image
    });
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let name = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build();
    name.add_css_class("card-name");
    let description = gtk::Label::builder()
        .label(description)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .visible(!description.is_empty())
        .build();
    description.add_css_class("card-description");
    let heading = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    heading.append(&name);
    text.append(&heading);
    text.append(&description);
    main.append(&text);
    let end = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    end.set_valign(gtk::Align::Center);
    end.set_halign(gtk::Align::End);
    main.append(&end);
    root.append(&main);
    let strip = gtk::Box::new(gtk::Orientation::Vertical, 0);
    strip.set_visible(false);
    root.append(&strip);
    Line {
        root,
        icon,
        name,
        description,
        heading,
        text,
        end,
        strip,
    }
}

/// The image of the icon called `name`, an Adwaita name, or of its Breeze name when the icon
/// theme lacks it (Breeze has no `bluetooth-symbolic`, ...: seen broken on a KDE machine).
pub fn icon(name: &str) -> gtk::Image {
    let breeze = match name {
        "bluetooth-symbolic" => "network-bluetooth-symbolic",
        "preferences-desktop-appearance-symbolic" => "preferences-desktop-theme-global-symbolic",
        "preferences-desktop-keyboard-shortcuts-symbolic" => "preferences-desktop-keyboard-shortcut-symbolic",
        "video-display-symbolic" => "monitor-symbolic",
        "view-pin-symbolic" => "pin-symbolic",
        "preferences-system-time-symbolic" => "clock-symbolic",
        "power-profile-balanced-symbolic" => "speedometer-symbolic",
        "software-update-available-symbolic" => "system-software-update-symbolic",
        "web-browser-symbolic" => "internet-web-browser-symbolic",
        "image-x-generic-symbolic" => "folder-pictures-symbolic",
        "focus-windows-symbolic" => "window-symbolic",
        _ => return gtk::Image::from_icon_name(name),
    };
    gtk::Image::from_gicon(&gio::ThemedIcon::from_names(&[name, breeze]))
}
