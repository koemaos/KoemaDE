//! The Teclado page: `koemawm.toml`, a registry of XKB and what koemaWM answers go in, its cards
//! come out; and the registry as it is read from a rules file of XKB.

use koema_config::koemawm::Layout;
use koema_painel::{
    Control, Page, Setting, keyboard,
    query::Running,
    xkb::{self, Registry, XkbList, XkbValue},
};

use super::config_dir;

/// A rules file as `evdev.xml` writes them: a model (not a layout), a layout without variants,
/// one with two, and options with an escaped character.
const RULES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE xkbConfigRegistry SYSTEM "xkb.dtd">
<xkbConfigRegistry version="1.1">
  <modelList>
    <model>
      <configItem>
        <name>pc105</name>
        <description>Generic 105-key PC</description>
      </configItem>
    </model>
  </modelList>
  <layoutList>
    <layout>
      <configItem>
        <name>us</name>
        <!-- Keyboard indicator for English layouts -->
        <shortDescription>en</shortDescription>
        <description>English (US)</description>
        <languageList>
          <iso639Id>eng</iso639Id>
        </languageList>
      </configItem>
    </layout>
    <layout>
      <configItem>
        <name>br</name>
        <shortDescription>pt</shortDescription>
        <description>Portuguese (Brazil)</description>
      </configItem>
      <variantList>
        <variant>
          <configItem>
            <name>nodeadkeys</name>
            <description>Portuguese (Brazil, no dead keys)</description>
          </configItem>
        </variant>
        <variant>
          <configItem popularity="exotic">
            <name>dvorak</name>
            <description>Portuguese (Brazil, Dvorak)</description>
          </configItem>
        </variant>
      </variantList>
    </layout>
  </layoutList>
  <optionList>
    <group allowMultipleSelection="true">
      <configItem>
        <name>lv3</name>
        <description>Key to choose the 3rd level</description>
      </configItem>
      <option>
        <configItem>
          <name>lv3:lsgt_switch</name>
          <description>The "&lt; &gt;" key</description>
        </configItem>
      </option>
    </group>
    <group allowMultipleSelection="true">
      <configItem>
        <name>caps</name>
        <description>Caps Lock behavior</description>
      </configItem>
      <option>
        <configItem>
          <name>caps:escape</name>
          <description>Make Caps Lock an additional Esc</description>
        </configItem>
      </option>
    </group>
  </optionList>
</xkbConfigRegistry>
"#;

fn layout(layout: &str, variant: &str) -> XkbValue {
    XkbValue::Layout(Layout {
        layout: layout.into(),
        variant: variant.into(),
    })
}

fn registry() -> &'static Result<Registry, String> {
    Box::leak(Box::new(xkb::parse(RULES, &|text| format!("«{text}»"))))
}

fn option<'a>(page: &'a Page, path: &[&str]) -> &'a Setting {
    page.settings.iter().find(|s| s.path == path).unwrap()
}

fn list<'a>(page: &'a Page, path: &[&str]) -> &'a XkbList {
    match &option(page, path).control {
        Control::Xkb(list) => list,
        other => panic!("{other:?}"),
    }
}

/// Each entry's XKB names and readable name.
fn names(choices: &[impl std::borrow::Borrow<xkb::XkbChoice>]) -> Vec<(String, String)> {
    choices
        .iter()
        .map(|c| (c.borrow().value.to_string(), c.borrow().name.clone()))
        .collect()
}

#[test]
fn the_registry_lists_each_layout_then_its_variants_and_the_options_by_group() {
    let registry = registry().as_ref().unwrap();
    assert_eq!(
        names(&registry.layouts),
        [
            ("us".into(), "«English (US)»".into()),
            ("br".into(), "«Portuguese (Brazil)»".into()),
            (
                "br(nodeadkeys)".into(),
                "«Portuguese (Brazil, no dead keys)»".into()
            ),
            ("br(dvorak)".into(), "«Portuguese (Brazil, Dvorak)»".into()),
        ],
        "readable names translated, the model left out"
    );
    assert_eq!(
        names(&registry.options),
        [
            (
                "lv3:lsgt_switch".into(),
                "«Key to choose the 3rd level»: «The \"< >\" key»".into()
            ),
            (
                "caps:escape".into(),
                "«Caps Lock behavior»: «Make Caps Lock an additional Esc»".into()
            ),
        ]
    );
    assert!(xkb::parse("<a></b>", &|t| t.into()).is_err(), "not XML");
}

#[test]
fn the_systems_registry_has_its_layouts_and_options() {
    // the host's evdev.xml, as xkeyboard-config ships it
    let registry = xkb::registry().as_ref().unwrap();
    assert!(registry.layouts.iter().any(|c| c.value == layout("br", "")));
    assert!(registry.layouts.iter().any(|c| c.value == layout("us", "intl")));
    assert!(registry.layouts.len() > 100, "{}", registry.layouts.len());
    assert!(
        registry
            .options
            .iter()
            .any(|c| c.value == XkbValue::Option("caps:escape".into()))
    );
}

#[test]
fn without_the_file_no_layout_is_chosen_and_the_systems_holds() {
    let dir = config_dir("keyboard-defaults");
    let running = Running {
        layouts: vec!["English (US)".into()],
        ..Running::default()
    };
    let page = keyboard::page(&dir, Some(&running), registry());
    assert_eq!(
        (page.id, page.group.as_str()),
        ("keyboard", "Dispositivos do compositor")
    );
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| (s.name.as_str(), s.value.to_string()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Layouts do teclado", "[]".into()),
            ("Opções do teclado", "[]".into()),
            ("Atraso da repetição", "200".into()),
            ("Velocidade da repetição", "25".into()),
        ]
    );
    let layouts = list(&page, &["keyboard", "layouts"]);
    assert!(layouts.chosen.is_empty() && layouts.test_field && layouts.max == 4);
    assert_eq!(
        layouts.none,
        "Nenhum escolhido: vale o do sistema, agora English (US)."
    );
    assert!(!list(&page, &["keyboard", "options"]).test_field);
    assert_eq!(
        option(&page, &["keyboard", "repeat_delay"]).control,
        Control::Slider {
            min: 100.0,
            max: 2000.0,
            step: 50.0
        }
    );
    assert!(
        page.settings.iter().all(|s| s.dimmed.is_none()),
        "window mode too"
    );

    let outside = keyboard::page(&dir, None, registry());
    assert_eq!(
        list(&outside, &["keyboard", "layouts"]).none,
        "Nenhum escolhido: vale o do sistema."
    );
}

#[test]
fn the_chosen_layouts_and_options_show_by_name_and_one_xkb_lacks_is_marked() {
    let dir = config_dir("keyboard-file");
    std::fs::write(
        dir.join("koemawm.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"dvorak\" }, { layout = \"us\" }, \
         { layout = \"br\", variant = \"abnt3\" }]\noptions = [\"caps:escape\", \"caps:nope\"]\n",
    )
    .unwrap();
    let page = keyboard::page(&dir, None, registry());
    let layouts = list(&page, &["keyboard", "layouts"]);
    let marked = |list: &XkbList| -> Vec<(String, String, bool)> {
        list.chosen
            .iter()
            .map(|c| (c.value.to_string(), c.name.clone(), c.known))
            .collect()
    };
    assert_eq!(
        marked(layouts),
        [
            ("br(dvorak)".into(), "«Portuguese (Brazil, Dvorak)»".into(), true),
            ("us".into(), "«English (US)»".into(), true),
            ("br(abnt3)".into(), "br(abnt3)".into(), false),
        ],
        "in the file's order: the first is the one at the start"
    );
    assert!(layouts.unknown.contains("recusa"), "{}", layouts.unknown);
    let options = list(&page, &["keyboard", "options"]);
    assert_eq!(
        marked(options),
        [
            (
                "caps:escape".into(),
                "«Caps Lock behavior»: «Make Caps Lock an additional Esc»".into(),
                true
            ),
            ("caps:nope".into(), "caps:nope".into(), false),
        ]
    );
    assert!(options.unknown.contains("ignora"), "{}", options.unknown);
}

#[test]
fn the_search_finds_by_name_or_xkb_name_whatever_the_case_and_accents_leaving_out_the_chosen() {
    let dir = config_dir("keyboard-search");
    std::fs::write(
        dir.join("koemawm.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\" }]\n",
    )
    .unwrap();
    let page = keyboard::page(&dir, None, registry());
    let layouts = list(&page, &["keyboard", "layouts"]);
    let found =
        |text: &str| -> Vec<String> { layouts.search(text).iter().map(|c| c.value.to_string()).collect() };
    assert_eq!(
        found("portuguese"),
        ["br(nodeadkeys)", "br(dvorak)"],
        "br is chosen"
    );
    assert_eq!(found("PORTUGUÊSE dvorak"), ["br(dvorak)"]);
    assert_eq!(found("nodeadkeys"), ["br(nodeadkeys)"]);
    assert_eq!(found("us"), ["us"]);
    assert_eq!(found(""), Vec::<String>::new());
    assert_eq!(found("klingon"), Vec::<String>::new());
    let options = list(&page, &["keyboard", "options"]);
    assert_eq!(options.search("caps esc").len(), 1);
}

#[test]
fn four_layouts_fill_the_list() {
    let dir = config_dir("keyboard-full");
    let four = "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"br\" }, \
                { layout = \"br\", variant = \"dvorak\" }, { layout = \"de\" }]\n";
    std::fs::write(dir.join("koemawm.toml"), four).unwrap();
    let page = keyboard::page(&dir, None, registry());
    assert!(list(&page, &["keyboard", "layouts"]).is_full());
    std::fs::write(dir.join("koemawm.toml"), "").unwrap();
    let page = keyboard::page(&dir, None, registry());
    assert!(!list(&page, &["keyboard", "layouts"]).is_full());
}

#[test]
fn without_the_registry_the_lists_are_dimmed_with_why() {
    let missing: &'static Result<Registry, String> = Box::leak(Box::new(Err(
        "/usr/share/X11/xkb/rules/evdev.xml: não existe".into(),
    )));
    let page = keyboard::page(&config_dir("keyboard-no-registry"), None, missing);
    for path in [&["keyboard", "layouts"][..], &["keyboard", "options"]] {
        let dimmed = option(&page, path).dimmed.as_ref().unwrap();
        assert!(dimmed.why.contains("evdev.xml"), "{}", dimmed.why);
        // review, item 16: to the file that could not be read
        assert_eq!(dimmed.leads_to, Some(koema_painel::Lead::File(xkb::RULES.into())));
    }
    assert!(option(&page, &["keyboard", "repeat_rate"]).dimmed.is_none());
}

/// Review, items 15 and 16: a list dimmed for the system's registry, not for the user's file,
/// still goes back to its default when written.
#[test]
fn without_the_registry_a_written_list_can_still_go_back_to_its_default() {
    let missing: &'static Result<Registry, String> = Box::leak(Box::new(Err(
        "/usr/share/X11/xkb/rules/evdev.xml: não existe".into(),
    )));
    let dir = config_dir("keyboard-no-registry-written");
    std::fs::write(
        dir.join("koemawm.toml"),
        "[keyboard]\noptions = [\"caps:escape\"]\n",
    )
    .unwrap();
    let page = keyboard::page(&dir, None, missing);
    let options = option(&page, &["keyboard", "options"]);
    assert!(options.dimmed.is_some());
    assert!(options.resettable());
}

/// Review, item 9: a value written by hand that is not valid shows why beside its option, which
/// stays changeable; a list in error is dimmed with why and leads to the file.
#[test]
fn an_invalid_value_shows_why_on_its_card_and_a_list_in_error_is_dimmed() {
    let dir = config_dir("keyboard-invalid");
    std::fs::write(
        dir.join("koemawm.toml"),
        "[keyboard]\nrepeat_delay = 5\noptions = [\"caps:escape\", 3]\n",
    )
    .unwrap();
    let page = keyboard::page(&dir, None, registry());
    let delay = option(&page, &["keyboard", "repeat_delay"]);
    assert_eq!(
        delay.error.as_deref(),
        Some("precisa ser um número inteiro de 100 a 2000")
    );
    assert!(delay.dimmed.is_none());
    assert_eq!(delay.value.as_integer(), Some(200), "the value in force");
    let options = option(&page, &["keyboard", "options"]);
    let dimmed = options.dimmed.as_ref().unwrap();
    assert!(
        dimmed.why.contains("uma lista de opções do XKB"),
        "{}",
        dimmed.why
    );
    assert_eq!(
        dimmed.leads_to,
        Some(koema_painel::Lead::File(dir.join("koemawm.toml")))
    );
    assert!(option(&page, &["keyboard", "repeat_rate"]).error.is_none());
}
