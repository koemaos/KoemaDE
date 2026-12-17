//! A Widget of the Ilha page's preview: the Widget's own view inside a stop of the keyboard. A
//! `gtk::Box` is no stop of Tab even when it is focusable (its focus goes to its children), so this
//! is a widget of its own, which takes the focus itself, as an item of a list.

use gtk4::{self as gtk, glib, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Chip;

    #[glib::object_subclass]
    impl ObjectSubclass for Chip {
        const NAME: &'static str = "KoemaChip";
        type Type = super::Chip;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("chip");
            class.set_accessible_role(gtk::AccessibleRole::ListItem);
            class.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for Chip {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Chip {}
}

glib::wrapper! {
    /// One child, which the keyboard and the pointer pass by, in a focusable item of a list.
    pub struct Chip(ObjectSubclass<imp::Chip>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Chip {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let chip: Self = glib::Object::new();
        chip.set_focusable(true);
        child.set_parent(&chip);
        chip
    }
}
