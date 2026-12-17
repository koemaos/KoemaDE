//! The system's XKB registry, the layouts, variants and options XKB has, read from its rules
//! file as libxkbregistry reads it (without `evdev.extras.xml`); and the lists of
//! [`Control::Xkb`](crate::Control::Xkb) made of it.

use std::sync::OnceLock;

use gettextrs::dgettext;
use koema_config::{
    fold,
    koema_comp::{Layout, layouts_item},
    toml_edit::{Array, Item, value},
};
use quick_xml::{Reader, escape::unescape, events::Event};

/// Where the system's XKB keeps its registry.
// shortcut: XKB_CONFIG_ROOT and other prefixes are not followed; follow them if a system needs it
pub const RULES: &str = "/usr/share/X11/xkb/rules/evdev.xml";

/// What can be chosen of XKB, in the registry's order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Registry {
    /// Each layout, then its variants.
    pub layouts: Vec<XkbChoice>,
    pub options: Vec<XkbChoice>,
}

/// A layout with a variant, or an option, and its readable name.
#[derive(Debug, Clone, PartialEq)]
pub struct XkbChoice {
    pub value: XkbValue,
    pub name: String,
    /// The registry has it; one the file has that it lacks is marked with [`XkbList::unknown`].
    pub known: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum XkbValue {
    Layout(Layout),
    Option(String),
}

/// The XKB names of a value, `layout(variant)` as XKB writes them.
impl std::fmt::Display for XkbValue {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Layout(Layout { layout, variant }) if variant.is_empty() => f.write_str(layout),
            Self::Layout(Layout { layout, variant }) => write!(f, "{layout}({variant})"),
            Self::Option(option) => f.write_str(option),
        }
    }
}

/// The registry, read once: the system's does not change while the Painel is open.
pub fn registry() -> &'static Result<Registry, String> {
    static REGISTRY: OnceLock<Result<Registry, String>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let text = std::fs::read_to_string(RULES).map_err(|error| format!("{RULES}: {error}"))?;
        // newer xkeyboard-config ships its translations as `xkeyboard-config-2`
        parse(&text, &|text| match dgettext("xkeyboard-config-2", text) {
            same if same == text => dgettext("xkeyboard-config", text),
            translated => translated,
        })
    })
}

/// The registry in `xml`, a rules file of XKB, with each readable name as `translate` gives it.
pub fn parse(xml: &str, translate: &dyn Fn(&str) -> String) -> Result<Registry, String> {
    let mut reader = Reader::from_str(xml);
    let mut registry = Registry::default();
    // the open elements, and the name and description of the configItem open
    let mut open: Vec<String> = Vec::new();
    let (mut name, mut description) = (String::new(), String::new());
    let (mut layout, mut group) = (String::new(), String::new());
    loop {
        match reader.read_event().map_err(|error| error.to_string())? {
            Event::Start(element) => {
                let tag = String::from_utf8_lossy(element.name().as_ref()).into_owned();
                if matches!(tag.as_str(), "name" | "description")
                    && open.last().is_some_and(|parent| parent == "configItem")
                {
                    let raw = reader
                        .read_text(element.name())
                        .map_err(|error| error.to_string())?;
                    let raw = raw.decode().map_err(|error| error.to_string())?;
                    let text = unescape(&raw)
                        .map_err(|error| error.to_string())?
                        .trim()
                        .to_owned();
                    *if tag == "name" {
                        &mut name
                    } else {
                        &mut description
                    } = text;
                } else {
                    open.push(tag);
                }
            }
            Event::End(_) => {
                if open.pop().as_deref() != Some("configItem") {
                    continue;
                }
                let (name, description) = (std::mem::take(&mut name), std::mem::take(&mut description));
                // gettext gives its header for ""
                let readable = match description.is_empty() {
                    true => name.clone(),
                    false => translate(&description),
                };
                let layout_of = |layout: &str, variant: &str| {
                    XkbValue::Layout(Layout {
                        layout: layout.into(),
                        variant: variant.into(),
                    })
                };
                match open.last().map(String::as_str) {
                    Some("layout") => {
                        registry.layouts.push(XkbChoice {
                            value: layout_of(&name, ""),
                            name: readable,
                            known: true,
                        });
                        layout = name;
                    }
                    Some("variant") => registry.layouts.push(XkbChoice {
                        value: layout_of(&layout, &name),
                        name: readable,
                        known: true,
                    }),
                    Some("group") => group = readable,
                    Some("option") => registry.options.push(XkbChoice {
                        value: XkbValue::Option(name),
                        name: format!("{group}: {readable}"),
                        known: true,
                    }),
                    _ => {}
                }
            }
            Event::Eof => return Ok(registry),
            _ => {}
        }
    }
}

/// An ordered list of XKB values, one key: what is chosen, and the registry's to add.
#[derive(Debug, Clone, PartialEq)]
pub struct XkbList {
    pub chosen: Vec<XkbChoice>,
    pub offered: &'static [XkbChoice],
    /// At most this many may be chosen.
    pub max: usize,
    /// What holds with none chosen.
    pub none: String,
    /// What a chosen one the registry lacks does.
    pub unknown: String,
    /// A field to type in, to feel the layout and the key repetition.
    pub test_field: bool,
}

impl XkbList {
    /// The list of `values` in force, each named by `offered` or marked unknown.
    pub fn new(values: Vec<XkbValue>, offered: &'static [XkbChoice]) -> Self {
        let chosen = values
            .into_iter()
            .map(
                |value| match offered.iter().find(|choice| choice.value == value) {
                    Some(choice) => choice.clone(),
                    None => XkbChoice {
                        name: value.to_string(),
                        value,
                        known: false,
                    },
                },
            )
            .collect();
        Self {
            chosen,
            offered,
            max: usize::MAX,
            none: String::new(),
            unknown: String::new(),
            test_field: false,
        }
    }

    pub fn is_full(&self) -> bool {
        self.chosen.len() >= self.max
    }

    /// The offered ones not chosen whose name or XKB names have every word of `text`, whatever
    /// the case and the accents, in the registry's order; nothing for nothing typed.
    pub fn search(&self, text: &str) -> Vec<&'static XkbChoice> {
        let words: Vec<String> = text.split_whitespace().map(fold).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let offered: &'static [XkbChoice] = self.offered;
        offered
            .iter()
            .filter(|choice| !self.chosen.iter().any(|chosen| chosen.value == choice.value))
            .filter(|choice| {
                let text = fold(&format!("{} {}", choice.name, choice.value));
                words.iter().all(|word| text.contains(word.as_str()))
            })
            .collect()
    }

    fn values(&self) -> Vec<XkbValue> {
        self.chosen.iter().map(|choice| choice.value.clone()).collect()
    }

    /// The key with `value` added at the end; as it is when full.
    pub fn added(&self, value: &XkbValue) -> Item {
        let mut values = self.values();
        if !self.is_full() {
            values.push(value.clone());
        }
        item(&values)
    }

    /// The key with the `i`th one moved a place up, or down; as it is at the end.
    pub fn moved(&self, i: usize, up: bool) -> Item {
        let mut values = self.values();
        let other = if up { i.checked_sub(1) } else { Some(i + 1) };
        if let Some(other) = other.filter(|other| *other < values.len()) {
            values.swap(i, other);
        }
        item(&values)
    }

    /// The key without the `i`th one.
    pub fn removed(&self, i: usize) -> Item {
        let mut values = self.values();
        values.remove(i);
        item(&values)
    }
}

/// `values` as the file writes them: layouts as `{ layout, variant }`, options as strings.
pub fn item(values: &[XkbValue]) -> Item {
    let layouts: Vec<Layout> = values
        .iter()
        .filter_map(|v| match v {
            XkbValue::Layout(layout) => Some(layout.clone()),
            XkbValue::Option(_) => None,
        })
        .collect();
    if !layouts.is_empty() {
        return layouts_item(&layouts);
    }
    value(
        values
            .iter()
            .filter_map(|v| match v {
                XkbValue::Option(option) => Some(option.as_str()),
                XkbValue::Layout(_) => None,
            })
            .collect::<Array>(),
    )
}
