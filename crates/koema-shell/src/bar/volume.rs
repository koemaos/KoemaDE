//! The Ilha's volume on screen: the default output as [`koema_shell::volume::pulse`] follows it,
//! shown on every view of it as [`koema_shell::volume`] says; the wheel and a click ask the
//! source for what the model says.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_shell::{
    osd, volume,
    volume::{Mixer, pulse::Source},
    zones,
};

mod panel;

/// A row of the Ajustes rápidos, and what shows the output on it.
type Rows = Rc<RefCell<Vec<(glib::WeakRef<gtk::Box>, Box<dyn Fn(Option<&volume::Output>)>)>>>;

/// The Painéis do volume on screen, and what shows the mixer on each.
type Contents = Rc<RefCell<Vec<(glib::WeakRef<gtk::Box>, Rc<dyn Fn(&Mixer)>)>>>;

#[derive(Clone)]
pub struct Volumes {
    source: Source,
    views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>>,
    rows: Rows,
    contents: Contents,
}

impl Volumes {
    /// Follows the default output of libpulse's own server (`PULSE_SERVER`, or the user's).
    pub fn start() -> Self {
        let views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>> = Rc::default();
        let shown = views.clone();
        let rows = Rows::default();
        let on_rows = rows.clone();
        let contents = Contents::default();
        let on_contents = contents.clone();
        let source = Source::start(None, move |source| {
            let now = source.output();
            let output = volume::shown(now.as_ref());
            shown.borrow_mut().retain(|view| {
                (view.upgrade())
                    .inspect(|view| zones::show_volume(view, &output))
                    .is_some()
            });
            on_rows
                .borrow_mut()
                .retain(|(row, show)| (row.upgrade()).inspect(|_| show(now.as_ref())).is_some());
        });
        // the default input is read too, for the microphone key, and the Painel do volume's
        // devices and programs: its one watcher tells each of those on screen
        source.watch(move |source| {
            let mixer = source.mixer();
            // a copy: what each shows may ask the source for something, which tells again
            let shown: Vec<_> = (on_contents.borrow().iter())
                .filter(|(root, _)| root.upgrade().is_some())
                .map(|(_, show)| show.clone())
                .collect();
            on_contents
                .borrow_mut()
                .retain(|(root, _)| root.upgrade().is_some());
            for show in shown {
                show(&mixer);
            }
        });
        Self {
            source,
            views,
            rows,
            contents,
        }
    }

    /// Calls `show` with what the sound server lists now and at each change, until `root` goes:
    /// for what is not the Painel do volume and wants the same watch (the privacy Widget).
    pub fn follow_mixer(&self, root: &gtk::Box, show: impl Fn(&Mixer) + 'static) {
        show(&self.source.mixer());
        let mut contents = self.contents.borrow_mut();
        contents.retain(|(root, _)| root.upgrade().is_some());
        contents.push((root.downgrade(), Rc::new(show)));
    }

    /// The volume key: 5% more or less, as a notch of the wheel; what the output is after it.
    pub fn key(&self, up: bool) -> osd::Indicator {
        let output = self.source.output();
        if let Some(percent) = volume::scrolled(output.as_ref(), if up { -1 } else { 1 }) {
            self.source.set_percent(percent);
        }
        osd::volume(self.source.output().as_ref())
    }

    /// The mute key: as a click on the Widget does.
    pub fn key_mute(&self) -> osd::Indicator {
        if let Some(muted) = volume::clicked(self.source.output().as_ref()) {
            self.source.set_mute(muted);
        }
        osd::volume(self.source.output().as_ref())
    }

    /// The microphone key: mutes the default input, or unmutes it.
    pub fn key_microphone(&self) -> osd::Indicator {
        let mixer = self.source.mixer();
        let input = mixer.inputs.iter().find(|input| input.default);
        if let Some(input) = input {
            self.source.set_input_mute(&input.name, !input.muted);
        }
        osd::microphone(input.map(|input| !input.muted))
    }

    /// The volume's row of the Ajustes rápidos: the button that mutes, the slider and the
    /// volume in percent, following the output until the row goes. Without an output the row is
    /// dimmed and says so.
    pub fn row(&self) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("quick-settings-volume");
        let icon = gtk::Image::new();
        let mute = gtk::Button::builder().child(&icon).build();
        mute.add_css_class("flat");
        let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 5.0);
        // a notch of the wheel and Page Up move it as an arrow does, and as the Ilha's wheel
        slider.adjustment().set_page_increment(5.0);
        slider.set_hexpand(true);
        slider.update_property(&[gtk::accessible::Property::Label(&gettext("Volume"))]);
        let text = gtk::Label::new(None);
        text.add_css_class("quick-settings-value");
        row.append(&mute);
        row.append(&slider);
        row.append(&text);

        let source = self.source.clone();
        mute.connect_clicked(move |_| {
            if let Some(muted) = volume::clicked(source.output().as_ref()) {
                source.set_mute(muted);
            }
        });
        // set while the slider is moved to where the output is, which asks for nothing
        let showing = Rc::new(std::cell::Cell::new(false));
        let (source, shown) = (self.source.clone(), showing.clone());
        slider.connect_value_changed(move |slider| {
            if shown.get() {
                return;
            }
            if let Some(percent) = volume::slid(source.output().as_ref(), slider.value()) {
                source.set_percent(percent);
            }
        });
        let show = {
            let (row, mute, slider) = (row.downgrade(), mute.downgrade(), slider.downgrade());
            move |output: Option<&volume::Output>| {
                let (Some(row), Some(mute), Some(slider)) = (row.upgrade(), mute.upgrade(), slider.upgrade())
                else {
                    return;
                };
                let shown = volume::shown(output);
                icon.set_icon_name(Some(shown.icon));
                let name = volume::mute_label(shown.muted);
                mute.set_tooltip_text(Some(&name));
                mute.update_property(&[gtk::accessible::Property::Label(&name)]);
                showing.set(true);
                slider.set_value(volume::slider(output));
                showing.set(false);
                slider.update_property(&[gtk::accessible::Property::ValueText(&shown.text)]);
                slider.set_visible(shown.output);
                // without an output, the sentence that says so
                text.set_label(if shown.output { &shown.text } else { &shown.tooltip });
                row.set_sensitive(shown.output);
                // its own state too, which is what a screen reader is told
                mute.set_sensitive(shown.output);
            }
        };
        show(self.source.output().as_ref());
        let mut rows = self.rows.borrow_mut();
        // those of the Painéis closed since: without a sound server nothing else drops them
        rows.retain(|(row, _)| row.upgrade().is_some());
        rows.push((row.downgrade(), Box::new(show)));
        drop(rows);
        row
    }

    /// A new view, showing the output now and at each change until it goes. The wheel changes the
    /// volume and the middle button mutes it; the main click is the caller's, which opens the
    /// Painel do volume.
    pub fn view(&self) -> gtk::Button {
        let button = zones::island_volume(&volume::shown(self.source.output().as_ref()));
        let middle = gtk::GestureClick::builder()
            .button(gtk::gdk::BUTTON_MIDDLE)
            .build();
        let source = self.source.clone();
        middle.connect_released(move |_, _, _, _| {
            if let Some(muted) = volume::clicked(source.output().as_ref()) {
                source.set_mute(muted);
            }
        });
        button.add_controller(middle);
        let scroll = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        let source = self.source.clone();
        scroll.connect_scroll(move |_, _, steps| {
            if let Some(percent) = volume::scrolled(source.output().as_ref(), steps.round() as i32) {
                source.set_percent(percent);
            }
            glib::Propagation::Stop
        });
        button.add_controller(scroll);
        self.views.borrow_mut().push(button.downgrade());
        button
    }
}
