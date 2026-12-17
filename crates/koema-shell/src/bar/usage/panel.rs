//! The Painéis the Ilha's processor and memory and network speed Widgets open: the figures large,
//! a short graph of the last two minutes, and for the memory a bar and the swap; for the network
//! the interface in use and a way to its settings. They follow the numbers until they close.

use std::cell::Cell;

use gettextrs::gettext;
use gtk4::{self as gtk, gio, pango, prelude::*};
use koema_shell::{
    accessibility::length_follows_text,
    usage::{
        self, HISTORY, INTERVAL,
        graph::Graph,
        shown,
        view::{self, Icon},
    },
};

use super::Usages;
use crate::bar::panel::{self, Panels};

/// How wide the Painel is, with its padding.
const WIDTH: i32 = 320;
/// How high the graph is.
const GRAPH: i32 = 72;

fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    label.add_css_class(class);
    label
}

/// The title of a part, small and quiet.
fn title(text: &str) -> gtk::Label {
    label(text, "usage-title")
}

/// The thin line between the parts.
fn rule() -> gtk::Separator {
    let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
    rule.add_css_class("usage-rule");
    rule
}

/// A figure large at the left and what goes with it, quiet, at the right, on one baseline.
fn figure(number: &gtk::Label, beside: &gtk::Label) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    number.set_hexpand(true);
    number.set_valign(gtk::Align::Baseline);
    beside.set_xalign(1.0);
    beside.set_valign(gtk::Align::Baseline);
    row.append(number);
    row.append(beside);
    row.set_baseline_position(gtk::BaselinePosition::Bottom);
    row
}

/// The graph, with the number of its top at its top left.
fn graph(lines: &[&'static str]) -> (Graph, gtk::Label) {
    let graph = Graph::new(lines, GRAPH);
    graph.widget().add_css_class("usage-graph-frame");
    let top = label("", "usage-scale");
    top.set_halign(gtk::Align::Start);
    top.set_valign(gtk::Align::Start);
    // under the top line of the grid, not on it
    top.set_margin_top(4);
    graph.widget().add_overlay(&top);
    (graph, top)
}

/// What the width of the graph is: from two minutes ago to now.
fn axis() -> gtk::Box {
    let axis = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let minutes = (HISTORY as u64 * INTERVAL.as_secs()).div_ceil(60);
    let ago = label(
        &gettext("há {n} min").replace("{n}", &minutes.to_string()),
        "usage-quiet",
    );
    ago.set_hexpand(true);
    let now = label(&gettext("agora"), "usage-quiet");
    now.set_xalign(1.0);
    axis.append(&ago);
    axis.append(&now);
    axis
}

/// A bar that fills as far as `fraction` says, of `height` px (the Tema's `.usage-bar` and
/// `.usage-bar-thin`).
fn bar(name: &str, thin: bool) -> gtk::ProgressBar {
    let bar = gtk::ProgressBar::new();
    bar.add_css_class("usage-bar");
    if thin {
        bar.add_css_class("usage-bar-thin");
    }
    bar.update_property(&[gtk::accessible::Property::Label(name)]);
    bar
}

fn set_bar(bar: &gtk::ProgressBar, fraction: f64, words: &str) {
    bar.set_fraction(fraction);
    bar.update_property(&[gtk::accessible::Property::ValueText(words)]);
}

impl Usages {
    /// The Painel of the processor and the memory, made anew each time it opens.
    pub fn cpu_panel(&self, _panels: &Panels) -> gtk::Widget {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("usage-panel");
        root.set_size_request(WIDTH, -1);

        let (number, cores) = (label("", "usage-number"), label("", "usage-detail"));
        let (graph, top) = graph(&["usage-line-cpu"]);
        top.set_label(&usage::percent_text(100.0));
        root.append(&title(&gettext("Processador")));
        root.append(&figure(&number, &cores));
        // the model is read when the Painel opens, not at every sample: it does not change
        let model = std::fs::read_to_string(self.root.join("proc/cpuinfo"))
            .ok()
            .and_then(|text| usage::cpu_model(&text));
        if let Some(model) = model {
            let model = label(&model, "usage-quiet");
            // wraps where the Painel's width ends: a long model must not widen it
            model.set_wrap(true);
            model.set_wrap_mode(pango::WrapMode::WordChar);
            model.set_max_width_chars(1);
            model.set_margin_top(4);
            root.append(&model);
        }
        graph.widget().set_margin_top(8);
        root.append(graph.widget());
        let axis = axis();
        axis.set_margin_top(4);
        root.append(&axis);
        root.append(&rule());

        let (percent, used) = (label("", "usage-number"), label("", "usage-detail"));
        let memory = bar(&gettext("Memória"), false);
        memory.set_margin_top(8);
        let (swap_name, swap_used) = (label(&gettext("Troca"), "usage-quiet"), label("", "usage-quiet"));
        swap_name.set_hexpand(true);
        swap_used.set_xalign(1.0);
        let swap_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        swap_line.append(&swap_name);
        swap_line.append(&swap_used);
        let swap_bar = bar(&gettext("Troca"), true);
        let swap_part = gtk::Box::new(gtk::Orientation::Vertical, 4);
        swap_part.set_margin_top(12);
        swap_part.append(&swap_line);
        swap_part.append(&swap_bar);
        root.append(&title(&gettext("Memória")));
        root.append(&figure(&percent, &used));
        root.append(&memory);
        root.append(&swap_part);

        let (weak, had_swap) = (root.downgrade(), Cell::new(None));
        self.follows(&root, move |sampler, _| {
            let Some(root) = weak.upgrade() else { return };
            let cpu = shown::cpu_panel(sampler);
            number.set_label(&cpu.percent);
            cores.set_label(&cpu.cores);
            graph.set(vec![cpu.history], 100.0);
            let mut changed = false;
            match shown::memory_panel(sampler) {
                Some(panel) => {
                    percent.set_label(&panel.percent);
                    used.set_label(&panel.used);
                    let words = gettext("{percent}, {used}")
                        .replace("{percent}", &panel.percent)
                        .replace("{used}", &panel.used);
                    set_bar(&memory, panel.fraction, &words);
                    if panel.fraction * 100.0 >= shown::ALARM {
                        memory.add_css_class("alarm");
                    } else {
                        memory.remove_css_class("alarm");
                    }
                    changed |= had_swap.replace(Some(panel.swap.is_some())) != Some(panel.swap.is_some());
                    if let Some(swap) = &panel.swap {
                        swap_used.set_label(&swap.used);
                        set_bar(&swap_bar, swap.fraction, &swap.used);
                    }
                    swap_part.set_visible(panel.swap.is_some());
                }
                None => {
                    percent.set_label(shown::NO_FIGURE);
                    used.set_label("");
                    set_bar(&memory, 0.0, "");
                    changed |= had_swap.replace(Some(false)) != Some(false);
                    swap_part.set_visible(false);
                }
            }
            // the Painel's size is its content's: asked again when the swap came or went
            if changed {
                panel::fit(&root);
            }
        });
        root.upcast()
    }

    /// The Painel of the network speed, made anew each time it opens.
    pub fn network_panel(&self, panels: &Panels) -> gtk::Widget {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("usage-panel");
        // the two rates sit in columns of the same width, so what is between them is the gap and
        // what the narrower leaves of its column: both follow the text, or at a larger text the
        // figures, which grow, would touch
        length_follows_text(&root, "width-request", WIDTH);

        // the title, and at its right the interface in use
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = title(&gettext("Rede"));
        name.set_hexpand(true);
        let (wired, radio) = (view::glyph(Icon::Wired), view::glyph(Icon::Wifi));
        let interface = label("", "usage-quiet");
        let kind = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        kind.set_valign(gtk::Align::Center);
        kind.append(&wired);
        kind.append(&radio);
        kind.append(&interface);
        head.append(&name);
        head.append(&kind);
        root.append(&head);

        // what each series is, with its arrow in its colour, and the figure under it
        let columns = gtk::Grid::builder()
            .column_homogeneous(true)
            .column_spacing(16)
            .build();
        length_follows_text(&columns, "column-spacing", 16);
        columns.set_margin_top(8);
        let mut numbers = Vec::new();
        for (column, (words, icon, line)) in [
            (gettext("Descida"), Icon::Down, "usage-line-down"),
            (gettext("Subida"), Icon::Up, "usage-line-up"),
        ]
        .into_iter()
        .enumerate()
        {
            let key = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let arrow = view::glyph(icon);
            arrow.add_css_class(line);
            key.append(&arrow);
            key.append(&label(&words, "usage-quiet"));
            let number = label("", "usage-number");
            columns.attach(&key, column as i32, 0, 1, 1);
            columns.attach(&number, column as i32, 1, 1, 1);
            numbers.push(number);
        }
        root.append(&columns);

        let (graph, top) = graph(&["usage-line-down", "usage-line-up"]);
        graph.widget().set_margin_top(8);
        root.append(graph.widget());
        let axis = axis();
        axis.set_margin_top(4);
        root.append(&axis);
        root.append(&rule());
        root.append(&footer(panels));

        self.follows(&root, move |sampler, primary| {
            let network = shown::network_panel(sampler, primary);
            numbers[0].set_label(&network.down);
            numbers[1].set_label(&network.up);
            graph.set(vec![network.down_history, network.up_history], network.ceiling);
            top.set_label(&network.ceiling_text);
            match (&network.interface, network.calm) {
                (Some(interface_in_use), false) => {
                    wired.set_visible(!interface_in_use.wireless);
                    radio.set_visible(interface_in_use.wireless);
                    interface.set_label(
                        &gettext("{name} · {kind}")
                            .replace("{name}", &interface_in_use.name)
                            .replace("{kind}", &interface_in_use.kind),
                    );
                }
                _ => {
                    wired.set_visible(false);
                    radio.set_visible(false);
                    interface.set_label(&if network.calm {
                        gettext("Sem rede em uso")
                    } else {
                        String::new()
                    });
                }
            }
        });
        root.upcast()
    }
}

/// The button that opens the network's page of the Painel de Configurações, with the icon in a
/// column of 32 px and the words where the rest of the Painel's text starts.
fn footer(panels: &Panels) -> gtk::Button {
    let icon = gtk::Image::from_icon_name("preferences-system-symbolic");
    icon.set_size_request(32, -1);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&icon);
    let text = gettext("Configurações de rede");
    line.append(&label(&text, "usage-footer-text"));
    let button = gtk::Button::builder().child(&line).build();
    button.update_property(&[gtk::accessible::Property::Label(&text)]);
    button.add_css_class("flat");
    button.add_css_class("usage-footer");
    let panels = panels.clone();
    button.connect_clicked(move |_| {
        let command = format!("koema-painel --pagina {}", usage::network::PAGE);
        let launched = koema_shell::accounts::parental::launch_command(&command);
        if let Err(error) = launched {
            eprintln!("{} {error}", gettext("Koema Shell: velocidade da rede:"));
        }
        panels.close();
    });
    button
}
