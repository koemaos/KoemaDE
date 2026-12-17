//! The icons of the apps: the file of the catalogue (JPEG XL in Arch's data, which GTK reads
//! through glycin) shown as a texture, read one at a time between two frames so that a page with
//! many apps never stops the window.

use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_loja::catalog::App;

#[derive(Default)]
pub struct Textures(RefCell<HashMap<PathBuf, Option<gdk::Texture>>>);

impl Textures {
    fn get(&self, file: &PathBuf) -> Option<Option<gdk::Texture>> {
        self.0.borrow().get(file).cloned()
    }

    fn read(&self, file: PathBuf) -> Option<gdk::Texture> {
        let texture = gdk::Texture::from_filename(&file).ok();
        self.0.borrow_mut().insert(file, texture.clone());
        texture
    }
}

/// The image of `app`'s icon, `size` px: the theme's own name until the file is read.
pub fn app_icon(textures: &Rc<Textures>, app: &App, size: i32) -> gtk::Image {
    icon_of(textures, app.icon.clone(), app.icon_name.as_deref(), size)
}

/// The image of an icon given as a file of the catalogue and the name of a themed one.
pub fn icon_of(textures: &Rc<Textures>, file: Option<PathBuf>, name: Option<&str>, size: i32) -> gtk::Image {
    let image = gtk::Image::builder().pixel_size(size).build();
    image.add_css_class("app-icon");
    // an icon says nothing a name beside it does not
    image.set_accessible_role(gtk::AccessibleRole::Presentation);
    image.set_icon_name(Some(name.unwrap_or("application-x-executable")));
    let Some(file) = file else {
        return image;
    };
    match textures.get(&file) {
        Some(Some(texture)) => image.set_paintable(Some(&texture)),
        Some(None) => {}
        None => {
            let (weak, textures) = (image.downgrade(), textures.clone());
            glib::idle_add_local_once(move || {
                if let Some(image) = weak.upgrade()
                    && let Some(texture) = textures.read(file)
                {
                    image.set_paintable(Some(&texture));
                }
            });
        }
    }
    image
}
