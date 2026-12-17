//! `koema-comp.toml`: what Koema Comp reads, one section (one table of the file, one field here) per
//! subject.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use gettextrs::gettext;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike, value};

use crate::{
    FileError, Key, Model, Rejected, integer, noop,
    shortcuts::{self, Action, Shortcuts, with_actions},
};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct KoemaComp {
    pub keyboard: Keyboard,
    pub mouse: Mouse,
    pub touchpad: Touchpad,
    /// `[[arrangement]]`: how each set of monitors is laid out, one entry per set.
    pub arrangement: Vec<Arrangement>,
    pub shortcuts: Shortcuts,
    pub frame: Frame,
    pub workspaces: Workspaces,
    pub effects: Effects,
    pub animations: Animations,
    pub tiling: Tiling,
    pub idle: Idle,
    pub night_light: NightLight,
}

/// `[idle]`: what Koema Comp has done when nobody touches the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Idle {
    /// Seconds with nobody at it until the session locks and the screen goes off; 0: never.
    pub lock_after: u32,
    /// Seconds until the computer suspends, on battery only; 0: never.
    pub suspend_on_battery_after: u32,
}

impl Default for Idle {
    fn default() -> Self {
        Self {
            lock_after: 300,
            suspend_on_battery_after: 900,
        }
    }
}

/// `[night_light]`: the warmer colour of the screen at night.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NightLight {
    pub mode: NightLightMode,
    /// Local time, in minutes since midnight, the light comes on in `schedule` mode.
    pub from: u16,
    /// Local time, in minutes since midnight, it goes off; earlier than `from` when it is after
    /// midnight.
    pub to: u16,
    /// In kelvin, from 2500 (the warmest) to 6500 (no change).
    pub temperature: u32,
}

impl Default for NightLight {
    fn default() -> Self {
        Self {
            mode: NightLightMode::Off,
            from: 20 * 60,
            to: 6 * 60,
            temperature: 4000,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum NightLightMode {
    #[default]
    Off,
    On,
    /// On between `from` and `to`.
    Schedule,
}

impl NightLightMode {
    /// Each one as the file writes it.
    pub const VALUES: [(NightLightMode, &'static str); 3] = [
        (NightLightMode::Off, "off"),
        (NightLightMode::On, "on"),
        (NightLightMode::Schedule, "schedule"),
    ];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(m, _)| *m == self)
            .expect("every mode")
            .1
    }
}

/// "HH:MM" as minutes since midnight.
fn clock_time(item: &Item) -> Result<u16, String> {
    let invalid = || gettext("precisa ser uma hora como \"20:00\"");
    let (hours, minutes) = item
        .as_str()
        .and_then(|t| t.split_once(':'))
        .ok_or_else(invalid)?;
    let digits = |part: &str| part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit());
    match (hours.parse::<u16>(), minutes.parse::<u16>()) {
        (Ok(h), Ok(m)) if digits(hours) && digits(minutes) && h < 24 && m < 60 => Ok(h * 60 + m),
        _ => Err(invalid()),
    }
}

fn clock_item(minutes: u16) -> Item {
    value(format!("{:02}:{:02}", minutes / 60, minutes % 60))
}

/// `[tiling]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tiling {
    /// The layout of an Área de Trabalho the first time Tiling is turned on in it.
    pub default_layout: TilingLayout,
    /// In logical pixels, between two windows of a layout, border to border.
    pub gap: u32,
    /// In logical pixels, between the windows of a layout and the edge of the usable area.
    pub margin: u32,
    /// In logical pixels, around each window of an Área de Trabalho in Tiling.
    pub border_width: u32,
    /// `#rrggbb`: the focused window of a layout, any other window, the one in monóculo and the
    /// focused floating one.
    pub border_active: [u8; 3],
    pub border_unfocused: [u8; 3],
    pub border_monocle: [u8; 3],
    pub border_floating: [u8; 3],
    /// `#rrggbb`: the tab of the window shown in a Pilha's tab bar, and its title.
    pub tab_active: [u8; 3],
    pub tab_active_text: [u8; 3],
    /// In an Área de Trabalho in Tiling, the pointer moved into a window gives it the keyboard
    /// focus, without a click.
    pub focus_follows_mouse: bool,
    /// The pointer goes to the middle of the window a shortcut or a command of the socket gave
    /// the keyboard focus to, or moved.
    pub mouse_follows_focus: bool,
    /// The windows of a layout without the focus are drawn at `unfocused_opacity`.
    pub transparent_unfocused: bool,
    /// In percent, from 50 to 100.
    pub unfocused_opacity: u32,
    /// `[[tiling.rules]]`, in the file's order: the first that matches a window decides.
    pub rules: Vec<Rule>,
    /// The layouts of the files of `layouts/`, in the order of their names; Koema Comp reads them
    /// with [`read_tiling_layouts`], [`crate::load`] does not.
    pub layouts: Vec<Arc<CustomLayout>>,
    /// The line of `default_layout` when it names a layout of `layouts/`, for the error only
    /// Koema Comp finds, which reads the folder.
    pub default_layout_line: Option<usize>,
}

impl Default for Tiling {
    /// The colours are Komorebi's; the room is narrower, as the owner chose.
    fn default() -> Self {
        Self {
            default_layout: TilingLayout::default(),
            gap: 8,
            margin: 8,
            border_width: 2,
            border_active: [0x42, 0xa5, 0xf5],
            border_unfocused: [0x80, 0x80, 0x80],
            border_monocle: [0xff, 0x33, 0x99],
            border_floating: [0xf5, 0xf5, 0xa5],
            // the active border's colour, with black text that reads on it
            tab_active: [0x42, 0xa5, 0xf5],
            tab_active_text: [0x00, 0x00, 0x00],
            focus_follows_mouse: false,
            mouse_follows_focus: false,
            transparent_unfocused: false,
            unfocused_opacity: 90,
            rules: vec![],
            layouts: vec![],
            default_layout_line: None,
        }
    }
}

impl Tiling {
    /// The layout named `name`: one of the seven or of `layouts/`.
    /// Why a `default_layout` that is none of the seven is not taken: Koema Comp says it in the
    /// Faixa de erros, the Painel on the option's card.
    pub fn no_such_layout() -> String {
        gettext("não há layout com este nome na pasta layouts/")
    }

    pub fn layout_named(&self, name: &str) -> Option<TilingLayout> {
        let custom = self.layouts.iter().cloned().map(TilingLayout::Custom);
        let builtin = TilingLayout::VALUES.into_iter().map(|(layout, _)| layout);
        builtin.chain(custom).find(|layout| layout.name() == name)
    }

    /// The first rule matching a window with `app_id` (an X11 one's class) and `title`, which
    /// decides what is done with it; `None` when none matches.
    pub fn rule_for(&self, app_id: &str, title: &str) -> Option<&Rule> {
        let matches = |pattern: &Option<Pattern>, text| pattern.as_ref().is_none_or(|p| p.matches(text));
        self.rules
            .iter()
            .find(|rule| matches(&rule.app_id, app_id) && matches(&rule.title, title))
    }
}

/// One `[[tiling.rules]]`: at least one of `app_id` and `title`, both matching when both are
/// given, and at least one of `action` and `workspace`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub app_id: Option<Pattern>,
    pub title: Option<Pattern>,
    pub action: Option<RuleAction>,
    /// The Área de Trabalho, from 1, of the monitor it opens on that the window opens in,
    /// without showing it.
    pub workspace: Option<u32>,
}

/// How a rule compares a window's text, case counting.
#[derive(Debug, Clone)]
pub enum Pattern {
    Equals(String),
    StartsWith(String),
    EndsWith(String),
    Contains(String),
    /// Anywhere in the text, unless the regex anchors itself with `^` or `$`.
    Regex(regex::Regex),
}

impl Pattern {
    pub fn matches(&self, text: &str) -> bool {
        match self {
            Self::Equals(p) => text == p,
            Self::StartsWith(p) => text.starts_with(p.as_str()),
            Self::EndsWith(p) => text.ends_with(p.as_str()),
            Self::Contains(p) => text.contains(p.as_str()),
            Self::Regex(r) => r.is_match(text),
        }
    }

    /// The comparison's name in the file and its text.
    fn parts(&self) -> (&'static str, &str) {
        match self {
            Self::Equals(p) => ("equals", p),
            Self::StartsWith(p) => ("starts_with", p),
            Self::EndsWith(p) => ("ends_with", p),
            Self::Contains(p) => ("contains", p),
            Self::Regex(r) => ("regex", r.as_str()),
        }
    }
}

// a compiled regex has no equality: two patterns are the same when written the same
impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for Pattern {}

/// What a rule does with the windows it matches, in an Área de Trabalho in Tiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleAction {
    /// It opens floating, as one that floats alone; the floating shortcut puts it in the layout.
    Float,
    /// It always floats, without the Tiling border, and the floating shortcut does nothing.
    Ignore,
}

impl RuleAction {
    /// Each one as the file writes it.
    pub const VALUES: [(RuleAction, &'static str); 2] =
        [(RuleAction::Float, "float"), (RuleAction::Ignore, "ignore")];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(a, _)| *a == self)
            .expect("every action")
            .1
    }
}

/// One `[[tiling.rules]]`.
fn read_rule(table: &Table) -> Result<Rule, String> {
    if let Some((name, _)) = table
        .iter()
        .find(|(name, _)| !["app_id", "title", "action", "workspace"].contains(name))
    {
        return Err(format!("{} {name}", gettext("chave desconhecida:")));
    }
    let pattern = |name: &str| {
        table
            .get(name)
            .map(|item| read_pattern(item).map_err(|reason| format!("{name}: {reason}")))
            .transpose()
    };
    let (app_id, title) = (pattern("app_id")?, pattern("title")?);
    if app_id.is_none() && title.is_none() {
        return Err(gettext("uma regra precisa de app_id, de title ou dos dois"));
    }
    let action = table
        .get("action")
        .map(|item| {
            RuleAction::VALUES
                .iter()
                .find(|(_, name)| item.as_str() == Some(name))
                .map(|(action, _)| *action)
                .ok_or_else(|| format!("action: {}", gettext("precisa ser \"float\" ou \"ignore\"")))
        })
        .transpose()?;
    // as many as `[workspaces]` lets a monitor start with; one not there is told as a window opens
    let workspace = table
        .get("workspace")
        .map(|item| integer(item, 1..=10).map_err(|reason| format!("workspace: {reason}")))
        .transpose()?
        .map(|n| n as u32);
    if action.is_none() && workspace.is_none() {
        return Err(gettext("uma regra precisa de action, de workspace ou dos dois"));
    }
    Ok(Rule {
        app_id,
        title,
        action,
        workspace,
    })
}

/// A text, compared for equality, or a table with one comparison: `{ contains = "…" }`.
fn read_pattern(item: &Item) -> Result<Pattern, String> {
    let wrong = || {
        gettext(
            "precisa ser um texto, ou uma comparação como { starts_with = \"…\" }: equals, starts_with, \
             ends_with, contains ou regex",
        )
    };
    let (name, text) = match (item.as_str(), item.as_table_like()) {
        (Some(text), _) => ("equals", text),
        (None, Some(table)) if table.len() == 1 => {
            let (name, value) = table.iter().next().expect("one key");
            (name, value.as_str().ok_or_else(wrong)?)
        }
        _ => return Err(wrong()),
    };
    let text = text.to_owned();
    Ok(match name {
        "equals" => Pattern::Equals(text),
        "starts_with" => Pattern::StartsWith(text),
        "ends_with" => Pattern::EndsWith(text),
        "contains" => Pattern::Contains(text),
        "regex" => Pattern::Regex(regex::Regex::new(&text).map_err(|_| gettext("a regex não é válida"))?),
        _ => return Err(wrong()),
    })
}

fn rules_item(rules: &[Rule]) -> Item {
    let mut tables = ArrayOfTables::new();
    for rule in rules {
        let mut table = Table::new();
        RuleDraft::of(rule).put_in(&mut table);
        tables.push(table);
    }
    Item::ArrayOfTables(tables)
}

/// The comparisons of a rule's `app_id` and `title`, each as the file writes it.
pub const COMPARISONS: [&str; 5] = ["equals", "starts_with", "ends_with", "contains", "regex"];

/// A `[[tiling.rules]]` as the Painel de Configurações edits it: texts, a regex not compiled, so
/// one the file has wrong can be shown and put right.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleDraft {
    /// The comparison, one of [`COMPARISONS`], and the text compared.
    pub app_id: Option<(String, String)>,
    pub title: Option<(String, String)>,
    pub action: Option<RuleAction>,
    pub workspace: Option<u32>,
}

/// A rule of the file, in the file's order, valid or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenRule {
    /// What of it could be read.
    pub draft: RuleDraft,
    /// Why Koema Comp leaves it out, as the Faixa de erros says after the rule's number.
    pub error: Option<String>,
}

/// A change to the rules of the file, each by its place in the file's list, from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleChange {
    /// A new one, the last.
    Add(RuleDraft),
    Replace(usize, RuleDraft),
    Remove(usize),
    /// The two change places.
    Swap(usize, usize),
}

impl RuleDraft {
    fn of(rule: &Rule) -> Self {
        let pattern = |pattern: &Option<Pattern>| {
            (pattern.as_ref().map(Pattern::parts))
                .map(|(comparison, text)| (comparison.to_owned(), text.to_owned()))
        };
        Self {
            app_id: pattern(&rule.app_id),
            title: pattern(&rule.title),
            action: rule.action,
            workspace: rule.workspace,
        }
    }

    /// What of `table` reads, each key alone.
    fn read(table: &Table) -> Self {
        let pattern = |name: &str| {
            let item = table.get(name)?;
            if let Some(text) = item.as_str() {
                return Some(("equals".to_owned(), text.to_owned()));
            }
            let (comparison, text) = item.as_table_like()?.iter().next()?;
            COMPARISONS
                .contains(&comparison)
                .then(|| Some((comparison.to_owned(), text.as_str()?.to_owned())))?
        };
        let name = table.get("action").and_then(Item::as_str);
        Self {
            app_id: pattern("app_id"),
            title: pattern("title"),
            action: (RuleAction::VALUES.iter())
                .find(|(_, action)| name == Some(action))
                .map(|(action, _)| *action),
            workspace: (table.get("workspace").and_then(Item::as_integer))
                .and_then(|n| u32::try_from(n).ok()),
        }
    }

    /// Its keys as the keys of `table`, in place of any it had.
    fn put_in(&self, table: &mut Table) {
        table.clear();
        for (name, pattern) in [("app_id", &self.app_id), ("title", &self.title)] {
            match pattern {
                None => {}
                Some((comparison, text)) if comparison == "equals" => table[name] = value(text),
                Some((comparison, text)) => {
                    let mut inline = toml_edit::InlineTable::new();
                    inline.insert(comparison, text.into());
                    table[name] = value(inline);
                }
            }
        }
        if let Some(action) = self.action {
            table["action"] = value(action.name());
        }
        if let Some(workspace) = self.workspace {
            table["workspace"] = value(i64::from(workspace));
        }
    }

    /// Why Koema Comp would not take it, as it says of a rule of the file.
    pub fn check(&self) -> Result<(), String> {
        let mut table = Table::new();
        self.put_in(&mut table);
        read_rule(&table).map(drop)
    }
}

/// The rules `document`, a `koema-comp.toml`, has, in its order; `None` when `rules` is there and
/// is not a list of `[[tiling.rules]]`, which is the key's error.
pub fn written_rules(document: &DocumentMut) -> Option<Vec<WrittenRule>> {
    let tiling = document.get("tiling").and_then(Item::as_table_like);
    let Some(item) = tiling.and_then(|tiling| tiling.get("rules")) else {
        return Some(vec![]);
    };
    let rules = tables(item)?.into_iter().map(|table| WrittenRule {
        draft: RuleDraft::read(table),
        error: read_rule(table).err(),
    });
    Some(rules.collect())
}

/// Makes `change` in the rules of the file `file`, a `koema-comp.toml`, as it is now on disk: the
/// other rules keep their place, their keys and their comments, and a rule keeps the comment
/// above it wherever it goes. A rule Koema Comp would not take is not written, nor is anything to a
/// file that is not TOML or whose `rules` is not a list of `[[tiling.rules]]`: the reason is
/// given instead.
pub fn change_rules(file: &Path, change: RuleChange) -> Result<(), FileError> {
    let error = |reason: String| FileError {
        file: file.to_owned(),
        line: None,
        reason,
    };
    if let RuleChange::Add(draft) | RuleChange::Replace(_, draft) = &change {
        draft.check().map_err(error)?;
    }
    crate::edit(file, |document| {
        // comments a rule taken out leaves behind, with no rule after it to stay above
        let mut orphan = None;
        let not_a_list = || error(gettext("precisa ser uma lista de [[tiling.rules]]"));
        // one made here has no header of its own: the rules' headers name it
        let mut made = Table::new();
        made.set_implicit(true);
        let tiling = document
            .entry("tiling")
            .or_insert(Item::Table(made))
            .as_table_like_mut()
            .ok_or_else(|| error(format!("{} tiling", gettext("não é uma tabela:"))))?;
        // `rules = []` is a list with none
        if tiling
            .get("rules")
            .is_some_and(|item| tables(item).is_some_and(|t| t.is_empty()))
        {
            tiling.remove("rules");
        }
        let rules = tiling
            .entry("rules")
            .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .ok_or_else(not_a_list)?;
        let no_such = || error(gettext("a regra não está mais no arquivo"));
        match change {
            RuleChange::Add(draft) => {
                let mut table = Table::new();
                draft.put_in(&mut table);
                rules.push(table);
            }
            RuleChange::Replace(index, draft) => draft.put_in(rules.get_mut(index).ok_or_else(no_such)?),
            RuleChange::Remove(index) => {
                let gone = rules.get(index).ok_or_else(no_such)?;
                // the comment right above it goes out with it; one before that, a blank line
                // apart (the file's first lines, when it is the first table), is not its own
                let prefix = gone.decor().prefix().and_then(|prefix| prefix.as_str());
                let prefix = prefix.unwrap_or_default();
                let apart = prefix.rfind("\n\n").map_or("", |at| &prefix[..at + 2]).to_owned();
                rules.remove(index);
                if !apart.trim().is_empty() {
                    match rules.get_mut(index) {
                        Some(next) => {
                            let own = next.decor().prefix().and_then(|prefix| prefix.as_str());
                            let own = own.unwrap_or_default().trim_start_matches('\n').to_owned();
                            next.decor_mut().set_prefix(format!("{apart}{own}"));
                        }
                        // no rule after it to keep them
                        None => orphan = Some(apart),
                    }
                }
            }
            RuleChange::Swap(a, b) => {
                let (first, second) = (rules.get(a).cloned(), rules.get(b).cloned());
                let (Some(mut first), Some(mut second)) = (first, second) else {
                    return Err(no_such());
                };
                // each goes where the other was in the file, with its own keys and the comment
                // above it; the blank lines before that comment stay where they are
                let above = |table: &Table| {
                    let prefix = table.decor().prefix().and_then(|prefix| prefix.as_str());
                    let prefix = prefix.unwrap_or_default();
                    let comment = prefix.find(|c: char| !c.is_whitespace()).unwrap_or(prefix.len());
                    let comment = prefix[..comment].rfind('\n').map_or(0, |at| at + 1);
                    (prefix[..comment].to_owned(), prefix[comment..].to_owned())
                };
                let ((blank_first, comment_first), (blank_second, comment_second)) =
                    (above(&first), above(&second));
                let (at_first, at_second) = (first.position(), second.position());
                first.set_position(at_second);
                first
                    .decor_mut()
                    .set_prefix(format!("{blank_second}{comment_first}"));
                second.set_position(at_first);
                second
                    .decor_mut()
                    .set_prefix(format!("{blank_first}{comment_second}"));
                *rules.get_mut(a).expect("checked") = second;
                *rules.get_mut(b).expect("checked") = first;
            }
        }
        let none = rules.is_empty();
        if none {
            tiling.remove("rules");
        }
        if let Some(apart) = orphan {
            // shortcut: at the end of the file, not where they were, when tables follow the
            // rules; put them above the next table if that ever matters
            let trailing = document.trailing().as_str().unwrap_or_default().to_owned();
            document.set_trailing(format!("{}{trailing}", apart.trim_start_matches('\n')));
        }
        Ok(())
    })
}

/// Where a Tiling layout puts the windows of an Área de Trabalho, the first being the main one.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum TilingLayout {
    /// Each window takes half of what is left, by turns the left and the top half.
    #[default]
    Bsp,
    Columns,
    Rows,
    /// The main window on the left, the others in rows on the right.
    VerticalStack,
    /// The main window on top, the others in columns below.
    HorizontalStack,
    /// The main window in the middle, the second on the left, the others in rows on the right.
    UltrawideVerticalStack,
    /// Filled column by column, the first columns with fewer windows.
    Grid,
    /// One of a file of `layouts/`, after the seven in the next layout's shortcut.
    Custom(Arc<CustomLayout>),
}

impl TilingLayout {
    /// The seven built in, each as the file writes it, in the order the next layout's shortcut
    /// goes through them.
    pub const VALUES: [(TilingLayout, &'static str); 7] = [
        (TilingLayout::Bsp, "bsp"),
        (TilingLayout::Columns, "columns"),
        (TilingLayout::Rows, "rows"),
        (TilingLayout::VerticalStack, "vertical_stack"),
        (TilingLayout::HorizontalStack, "horizontal_stack"),
        (TilingLayout::UltrawideVerticalStack, "ultrawide_vertical_stack"),
        (TilingLayout::Grid, "grid"),
    ];

    /// What the user reads for the layout named `name`: its name in Portuguese for one of the
    /// seven, and the file's name for one of `layouts/`.
    pub fn label(name: &str) -> String {
        match name {
            "bsp" => gettext("BSP"),
            "columns" => gettext("Colunas"),
            "rows" => gettext("Linhas"),
            "vertical_stack" => gettext("Pilha vertical"),
            "horizontal_stack" => gettext("Pilha horizontal"),
            "ultrawide_vertical_stack" => gettext("Pilha para ultrawide"),
            "grid" => gettext("Grade"),
            custom => custom.to_owned(),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Custom(custom) => &custom.name,
            _ => {
                Self::VALUES
                    .iter()
                    .find(|(l, _)| l == self)
                    .expect("every layout")
                    .1
            }
        }
    }
}

/// A layout of a file of `layouts/`: columns from left to right, the windows filling them in
/// the order of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomLayout {
    /// The file's name without `.toml`.
    pub name: String,
    /// Exactly one [`Column::Primary`] and one [`Column::Rest`], the last; none in the one
    /// `default_layout` names before Koema Comp finds it in the folder, never put in force.
    pub columns: Vec<Column>,
}

/// One `[[column]]` of a file of `layouts/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// The main column, one window, `width` percent of the area wide; `None` as wide as each
    /// of the others.
    Primary { width: Option<u32> },
    /// `windows` windows one above the other.
    Secondary { windows: usize },
    /// All the windows left, one above the other.
    Rest,
}

/// The name `koema-comp.toml` had while Koema Comp was called koemaWM.
pub const OLD_FILE: &str = "koemawm.toml";

/// Gives the settings saved under [`OLD_FILE`] the name of now; with a file of each name nothing
/// changes, and the new one counts. Only the compositor does it, as the session starts: one of
/// before the update, still open, would lose its settings.
pub fn rename_old_file(dir: &Path) -> std::io::Result<()> {
    let old = dir.join(OLD_FILE);
    if crate::file_in(dir, <KoemaComp as crate::Model>::FILE) != old {
        return Ok(());
    }
    std::fs::rename(old, dir.join(<KoemaComp as crate::Model>::FILE))
}

/// The folder beside `koema-comp.toml` with a file for each custom layout.
pub const LAYOUTS: &str = "layouts";

/// The layouts of the `.toml` files of `layouts/` in `dir`, in the order of their names, each
/// named after its file; a file that is not one is an error, and left out.
pub fn read_tiling_layouts(dir: &Path) -> (Vec<Arc<CustomLayout>>, Vec<FileError>) {
    // no folder, or one that cannot be listed, has no layouts
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join(LAYOUTS))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "toml") && path.is_file())
        .collect();
    files.sort();
    let mut layouts = Vec::new();
    let mut errors = Vec::new();
    for file in files {
        match read_layout(&file) {
            Ok(layout) => layouts.push(Arc::new(layout)),
            Err(error) => errors.push(error),
        }
    }
    (layouts, errors)
}

/// One file of `layouts/`.
fn read_layout(file: &Path) -> Result<CustomLayout, FileError> {
    let name = file
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let error = |line, reason| FileError {
        file: file.to_owned(),
        line,
        reason,
    };
    if TilingLayout::VALUES.iter().any(|(_, builtin)| *builtin == name) {
        return Err(error(
            None,
            gettext("o nome do arquivo é o de um layout embutido; dê outro nome a ele"),
        ));
    }
    let text = crate::read_text(file)?.unwrap_or_default();
    let document =
        toml_edit::Document::parse(text.as_str()).map_err(|e| crate::syntax_error(file, &text, &e))?;
    let line =
        |span: Option<std::ops::Range<usize>>| span.map(|span| text[..span.start].matches('\n').count() + 1);
    if let Some((key, _)) = document.iter().find(|(key, _)| *key != "column") {
        let at = line(document.key(key).and_then(|key| key.span()));
        return Err(error(at, format!("{} {key}", gettext("chave desconhecida:"))));
    }
    let tables = match document.get("column") {
        Some(item) => {
            tables(item).ok_or_else(|| error(None, gettext("column precisa ser uma lista de [[column]]")))?
        }
        None => vec![],
    };
    let columns = tables
        .into_iter()
        .map(|table| read_column(table).map_err(|reason| error(line(table.span()), reason)))
        .collect::<Result<Vec<_>, _>>()?;
    let count = |kind: fn(&Column) -> bool| columns.iter().filter(|c| kind(c)).count();
    let reason = if columns.is_empty() {
        gettext("um layout precisa de pelo menos uma [[column]]")
    } else if count(|c| matches!(c, Column::Primary { .. })) != 1 {
        gettext("um layout precisa de exatamente uma coluna com kind = \"primary\"")
    } else if count(|c| *c == Column::Rest) != 1 || columns.last() != Some(&Column::Rest) {
        gettext("um layout precisa de exatamente uma coluna com kind = \"rest\", a última")
    } else {
        return Ok(CustomLayout { name, columns });
    };
    Err(error(None, reason))
}

/// One `[[column]]` of a file of `layouts/`.
fn read_column(table: &Table) -> Result<Column, String> {
    let kind = table.get("kind").and_then(Item::as_str);
    let (column, keys): (_, &[&str]) = match kind {
        Some("primary") => {
            let width = table
                .get("width")
                .map(|item| integer(item, 10..=90).map_err(|r| format!("width: {r}")));
            let width = width.transpose()?.map(|n| n as u32);
            (Column::Primary { width }, &["kind", "width"])
        }
        Some("secondary") => {
            let windows = table
                .get("windows")
                .map(|item| integer(item, 1..=100).map_err(|r| format!("windows: {r}")));
            let windows = windows.transpose()?.map_or(1, |n| n as usize);
            (Column::Secondary { windows }, &["kind", "windows"])
        }
        Some("rest") => (Column::Rest, &["kind"]),
        _ => {
            return Err(format!(
                "kind: {}",
                gettext("precisa ser \"primary\", \"secondary\" ou \"rest\"")
            ));
        }
    };
    match table.iter().find(|(name, _)| !keys.contains(name)) {
        Some((name, _)) => Err(format!("{} {name}", gettext("chave desconhecida:"))),
        None => Ok(column),
    }
}

/// `[animations]`: Koema Comp's own, which apps are not told.
#[derive(Debug, Clone, PartialEq)]
pub struct Animations {
    pub enabled: bool,
    /// Every animation's duration is multiplied by it; 0 is the same as `enabled = false`.
    pub duration_factor: f64,
    pub minimize: Minimize,
}

impl Default for Animations {
    fn default() -> Self {
        Self {
            enabled: true,
            duration_factor: 1.0,
            minimize: Minimize::Shrink,
        }
    }
}

/// How a window goes to its icon when it is minimised, and comes back from it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Minimize {
    /// Its picture shrinks into the icon, its shape kept.
    #[default]
    Shrink,
    /// The Gênio: its picture funnels into the icon. At the low quality level, the shrink.
    Genie,
}

impl Minimize {
    /// Each one as the file writes it.
    pub const VALUES: [(Minimize, &'static str); 2] =
        [(Minimize::Shrink, "shrink"), (Minimize::Genie, "genie")];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(m, _)| *m == self)
            .expect("every way")
            .1
    }
}

/// `[effects]`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Effects {
    pub quality: Quality,
    pub light: Light,
}

/// Where the light of the whole screen comes from, one of the eight compass directions: the
/// side the rim of a Vidro Líquido lights, and the shadow's opposite.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    #[default]
    TopLeft,
}

impl Light {
    /// Each direction as the file writes it, clockwise from the top.
    pub const VALUES: [(Light, &'static str); 8] = [
        (Light::Top, "top"),
        (Light::TopRight, "top_right"),
        (Light::Right, "right"),
        (Light::BottomRight, "bottom_right"),
        (Light::Bottom, "bottom"),
        (Light::BottomLeft, "bottom_left"),
        (Light::Left, "left"),
        (Light::TopLeft, "top_left"),
    ];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(l, _)| *l == self)
            .expect("every direction")
            .1
    }

    /// The unit vector from the screen towards the light, x to the right and y down, as the
    /// monitor is seen.
    pub fn towards(self) -> (f32, f32) {
        let step = Self::VALUES
            .iter()
            .position(|(l, _)| *l == self)
            .expect("every direction");
        let angle = step as f32 * std::f32::consts::FRAC_PI_4;
        (angle.sin(), -angle.cos())
    }
}

/// The quality the effects are drawn at, as the file asks it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// Koema Comp picks the level by the renderer.
    #[default]
    Auto,
    Fixed(Level),
}

/// A quality level of the effects, the one in force once `auto` is decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    High,
    Medium,
    Low,
}

impl Quality {
    /// Each quality as the file writes it.
    pub const VALUES: [(Quality, &'static str); 4] = [
        (Quality::Auto, "auto"),
        (Quality::Fixed(Level::High), "high"),
        (Quality::Fixed(Level::Medium), "medium"),
        (Quality::Fixed(Level::Low), "low"),
    ];

    pub fn name(self) -> &'static str {
        Self::VALUES
            .iter()
            .find(|(q, _)| *q == self)
            .expect("every quality")
            .1
    }
}

impl Level {
    pub fn name(self) -> &'static str {
        Quality::Fixed(self).name()
    }
}

/// `[frame]`: the Moldura, over the palette of claro ou escuro
/// (`crate::appearance::ColorScheme::frame`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// In logical pixels.
    pub corner_radius: u32,
    pub shadow: bool,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            corner_radius: 8,
            shadow: true,
        }
    }
}

/// `[workspaces]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspaces {
    /// How many Áreas de Trabalho a monitor starts with.
    pub initial: u32,
}

impl Default for Workspaces {
    fn default() -> Self {
        Self { initial: 1 }
    }
}

/// The keys listed, then one key `[shortcuts]` per action.
macro_rules! keys_and_actions {
    ($($key:expr,)* ; $($action:ident $name:literal $description:expr,)*) => {
        &[
            $($key,)*
            $(Key {
                path: &["shortcuts", $name],
                description: $description,
                get: |c| c.shortcuts.item(Action::$action),
                set: |c, item| c.shortcuts.set(Action::$action, item),
            },)*
        ]
    };
}

impl KoemaComp {
    /// The arrangement of the monitors `ids`, in any order: the set plugged in now.
    pub fn arrangement_of(&self, ids: &[MonitorId]) -> Option<&Arrangement> {
        self.arrangement.iter().find(|arrangement| arrangement.is_of(ids))
    }
}

/// A monitor as the user tells it apart.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MonitorId {
    /// What its EDID says it is.
    Edid {
        make: String,
        model: String,
        serial: String,
    },
    /// The connector it is plugged in, for a monitor that does not give all three.
    Connector(String),
}

impl MonitorId {
    /// The monitor on `connector` that says it is `make`, `model` and `serial`: by those when
    /// it gives all three, else by the connector. An empty field and "Unknown", which the
    /// real session writes for a field the EDID lacks, are missing.
    pub fn new(connector: &str, make: &str, model: &str, serial: &str) -> Self {
        let given = |field: &str| !field.is_empty() && field != "Unknown";
        if given(make) && given(model) && given(serial) {
            Self::Edid {
                make: make.into(),
                model: model.into(),
                serial: serial.into(),
            }
        } else {
            Self::Connector(connector.into())
        }
    }
}

/// How one set of monitors is laid out: every monitor of the set, on or off.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrangement {
    /// The line of its `[[arrangement]]`, for the errors only Koema Comp finds, which knows the
    /// modes each monitor offers and its automatic scale. `None` when not read from a file.
    pub line: Option<usize>,
    pub monitors: Vec<Monitor>,
}

impl Arrangement {
    /// Whether it is the arrangement of the monitors `ids`, in any order.
    pub fn is_of(&self, ids: &[MonitorId]) -> bool {
        self.monitors.len() == ids.len() && ids.iter().all(|id| self.monitor(id).is_some())
    }

    pub fn monitor(&self, id: &MonitorId) -> Option<&Monitor> {
        self.monitors.iter().find(|monitor| monitor.id == *id)
    }
}

/// `[[arrangement.monitor]]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub id: MonitorId,
    pub enabled: bool,
    /// Its top left corner, in logical pixels; the arrangement is moved as a whole so that the
    /// leftmost and topmost monitors are at 0.
    pub x: i32,
    pub y: i32,
    /// `None`: the one the monitor prefers.
    pub mode: Option<Mode>,
    /// `None`: the automatic one.
    pub scale: Option<f64>,
    /// How far the picture is turned, in degrees clockwise as the user sees it: 0, 90, 180 or 270.
    pub rotation: u16,
    /// The monitor whose picture it shows, with no Áreas de Trabalho, bar or place of its own;
    /// `None`: it is a monitor of its own.
    pub mirror: Option<MonitorId>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    pub width: i32,
    pub height: i32,
    /// In mHz, the nearest the monitor offers; `None`: the first the monitor offers at that size.
    pub refresh: Option<i32>,
}

/// Whether a monitor's `scale` may be chosen: a step of 0.25 from 1 to 3.
pub fn is_valid_scale(scale: f64) -> bool {
    (1.0..=3.0).contains(&scale) && (scale * 4.0).fract() == 0.0
}

/// Whether a monitor's `rotation` may be chosen: a quarter turn.
pub fn is_valid_rotation(rotation: i64) -> bool {
    matches!(rotation, 0 | 90 | 180 | 270)
}

/// `size` of a monitor's mode as the user sees it turned by `rotation`: width and height swap on
/// a quarter turn.
pub fn turned((width, height): (i32, i32), rotation: u16) -> (i32, i32) {
    if rotation.is_multiple_of(180) {
        (width, height)
    } else {
        (height, width)
    }
}

/// The size, in logical pixels, of a monitor showing `width` x `height` pixels at `scale`,
/// rounded up as Koema Comp lays monitors out: monitors whose sizes from here only touch never
/// overlap on screen.
pub fn logical_size(width: i32, height: i32, scale: f64) -> (i32, i32) {
    let side = |pixels: i32| (f64::from(pixels) / scale).ceil() as i32;
    (side(width), side(height))
}

/// The tables of a list of tables such as `[[arrangement]]`; `arrangement = []` has none.
/// `None` for any other value.
pub(crate) fn tables(item: &Item) -> Option<Vec<&Table>> {
    match item {
        Item::ArrayOfTables(tables) => Some(tables.iter().collect()),
        Item::Value(toml_edit::Value::Array(array)) if array.is_empty() => Some(vec![]),
        _ => None,
    }
}

/// One `[[arrangement]]`; the error's line is `None` when it is the entry's own.
fn read_arrangement(
    table: &Table,
    line: &dyn Fn(usize) -> usize,
) -> Result<Arrangement, (Option<usize>, String)> {
    let at = |table: &Table| table.span().map(|span| line(span.start));
    if let Some((name, _)) = table.iter().find(|(name, _)| *name != "monitor") {
        return Err((None, format!("{} {name}", gettext("chave desconhecida:"))));
    }
    let tables = table
        .get("monitor")
        .and_then(Item::as_array_of_tables)
        .filter(|tables| !tables.is_empty())
        .ok_or_else(|| {
            (
                None,
                gettext("um conjunto precisa de pelo menos um [[arrangement.monitor]]"),
            )
        })?;
    let mut monitors: Vec<Monitor> = Vec::new();
    for table in tables {
        let monitor = read_monitor(table).map_err(|reason| (at(table), reason))?;
        if monitors.iter().any(|other| other.id == monitor.id) {
            return Err((
                at(table),
                gettext("o mesmo monitor aparece duas vezes no conjunto"),
            ));
        }
        monitors.push(monitor);
    }
    // a monitor turned off keeps its `mirror` unused, so it is not checked
    for (monitor, table) in monitors
        .iter()
        .zip(tables.iter())
        .filter(|(monitor, _)| monitor.enabled)
    {
        let Some(source) = &monitor.mirror else {
            continue;
        };
        let reason = match monitors.iter().find(|other| other.id == *source) {
            _ if *source == monitor.id => gettext("um monitor não pode espelhar a si mesmo"),
            None => gettext("o monitor espelhado não está neste conjunto"),
            Some(other) if !other.enabled => gettext("um monitor desligado não pode ser espelhado"),
            Some(other) if other.mirror.is_some() => {
                gettext("um monitor que é espelho não pode ser espelhado")
            }
            Some(_) => continue,
        };
        return Err((at(table), format!("mirror: {reason}")));
    }
    if !monitors.iter().any(|monitor| monitor.enabled) {
        return Err((None, gettext("todos os monitores do conjunto estão desligados")));
    }
    Ok(Arrangement { line: None, monitors })
}

/// The monitor `table` names by its `make`, `model` and `serial`, or by its `connector`.
pub(crate) fn monitor_id(table: &dyn TableLike) -> Result<MonitorId, String> {
    let text = |name: &str| -> Result<Option<String>, String> {
        table.get(name).map_or(Ok(None), |item| {
            item.as_str()
                .filter(|text| !text.is_empty())
                .map(|text| Some(text.to_owned()))
                .ok_or_else(|| format!("{name}: {}", gettext("precisa ser um texto")))
        })
    };
    match (text("make")?, text("model")?, text("serial")?, text("connector")?) {
        (Some(make), Some(model), Some(serial), None) => Ok(MonitorId::Edid { make, model, serial }),
        (None, None, None, Some(connector)) => Ok(MonitorId::Connector(connector)),
        _ => Err(gettext(
            "um monitor tem make, model e serial, ou então só connector",
        )),
    }
}

fn read_monitor(table: &Table) -> Result<Monitor, String> {
    const KEYS: [&str; 13] = [
        "make",
        "model",
        "serial",
        "connector",
        "enabled",
        "x",
        "y",
        "width",
        "height",
        "refresh",
        "scale",
        "rotation",
        "mirror",
    ];
    if let Some((name, _)) = table.iter().find(|(name, _)| !KEYS.contains(name)) {
        return Err(format!("{} {name}", gettext("chave desconhecida:")));
    }
    let id = monitor_id(table)?;
    let number = |name: &str, range| {
        table
            .get(name)
            .map(|item| {
                integer(item, range)
                    .map(|n| n as i32)
                    .map_err(|reason| format!("{name}: {reason}"))
            })
            .transpose()
    };
    let mode = match (
        number("width", 1..=16384)?,
        number("height", 1..=16384)?,
        table.get("refresh"),
    ) {
        (None, None, None) => None,
        (Some(width), Some(height), refresh) => Some(Mode {
            width,
            height,
            refresh: refresh
                .map(|item| {
                    item.as_float()
                        .or(item.as_integer().map(|n| n as f64))
                        .filter(|hz| (1.0..=1000.0).contains(hz))
                        .map(|hz| (hz * 1000.0).round() as i32)
                        .ok_or_else(|| format!("refresh: {}", gettext("precisa ser um número de 1 a 1000")))
                })
                .transpose()?,
        }),
        _ => return Err(gettext("width e height vêm juntos, e refresh precisa deles")),
    };
    let scale = match table.get("scale") {
        None => None,
        Some(item) if item.as_str() == Some("auto") => None,
        Some(item) => Some(
            item.as_float()
                .or(item.as_integer().map(|n| n as f64))
                .filter(|&scale| is_valid_scale(scale))
                .ok_or_else(|| {
                    format!(
                        "scale: {}",
                        gettext("precisa ser \"auto\" ou de 1 a 3 em passos de 0,25")
                    )
                })?,
        ),
    };
    let rotation = match table.get("rotation") {
        None => 0,
        Some(item) => item
            .as_integer()
            .filter(|&degrees| is_valid_rotation(degrees))
            .ok_or_else(|| format!("rotation: {}", gettext("precisa ser 0, 90, 180 ou 270")))?
            as u16,
    };
    let mirror = match table.get("mirror") {
        None => None,
        Some(item) => Some(match (item.as_str(), item.as_table_like()) {
            (Some(connector), _) if !connector.is_empty() => MonitorId::Connector(connector.into()),
            (_, Some(table)) => monitor_id(table).map_err(|reason| format!("mirror: {reason}"))?,
            _ => {
                return Err(format!(
                    "mirror: {}",
                    gettext("precisa ser o conector do monitor ou uma tabela com make, model e serial")
                ));
            }
        }),
    };
    let enabled = match table.get("enabled") {
        None => true,
        Some(item) => item
            .as_bool()
            .ok_or_else(|| format!("enabled: {}", gettext("precisa ser true ou false")))?,
    };
    Ok(Monitor {
        id,
        enabled,
        x: number("x", -100_000..=100_000)?.unwrap_or(0),
        y: number("y", -100_000..=100_000)?.unwrap_or(0),
        mode,
        scale,
        rotation,
        mirror,
    })
}

fn arrangement_item(arrangement: &[Arrangement]) -> Item {
    let mut entries = ArrayOfTables::new();
    for set in arrangement {
        let mut monitors = ArrayOfTables::new();
        for monitor in &set.monitors {
            let mut table = Table::new();
            match &monitor.id {
                MonitorId::Edid { make, model, serial } => {
                    table["make"] = value(make);
                    table["model"] = value(model);
                    table["serial"] = value(serial);
                }
                MonitorId::Connector(connector) => table["connector"] = value(connector),
            }
            table["enabled"] = value(monitor.enabled);
            table["x"] = value(i64::from(monitor.x));
            table["y"] = value(i64::from(monitor.y));
            if let Some(mode) = monitor.mode {
                table["width"] = value(i64::from(mode.width));
                table["height"] = value(i64::from(mode.height));
                if let Some(refresh) = mode.refresh {
                    table["refresh"] = value(f64::from(refresh) / 1000.0);
                }
            }
            table["scale"] = monitor.scale.map_or_else(|| value("auto"), value);
            table["rotation"] = value(i64::from(monitor.rotation));
            match &monitor.mirror {
                Some(MonitorId::Connector(connector)) => table["mirror"] = value(connector),
                Some(MonitorId::Edid { make, model, serial }) => {
                    let mut source = toml_edit::InlineTable::new();
                    source.insert("make", make.into());
                    source.insert("model", model.into());
                    source.insert("serial", serial.into());
                    table["mirror"] = value(source);
                }
                None => {}
            }
            monitors.push(table);
        }
        let mut entry = Table::new();
        entry.insert("monitor", Item::ArrayOfTables(monitors));
        entries.push(entry);
    }
    Item::ArrayOfTables(entries)
}

/// `[keyboard]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyboard {
    /// Milliseconds a key is held before it repeats.
    pub repeat_delay: u32,
    /// Repeats per second of a held key.
    pub repeat_rate: u32,
    /// The layouts, the first one in force at the start; empty: `XKB_DEFAULT_LAYOUT` and
    /// `XKB_DEFAULT_VARIANT`.
    pub layouts: Vec<Layout>,
    /// The XKB options; empty: `XKB_DEFAULT_OPTIONS`.
    pub options: Vec<String>,
    /// Whether the real session starts with Num Lock on.
    pub numlock: bool,
    /// The line of `layouts`, for the error only Koema Comp finds, which compiles them; `None` when
    /// there are none or they were not read from a file.
    pub layouts_line: Option<usize>,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            repeat_delay: 200,
            repeat_rate: 25,
            layouts: Vec::new(),
            options: Vec::new(),
            numlock: true,
            layouts_line: None,
        }
    }
}

/// One keyboard layout, by the names XKB gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub layout: String,
    /// Empty: the layout's own.
    pub variant: String,
}

/// The keymap holds 4 layouts at most; xkb drops any more without an error.
const MAX_LAYOUTS: usize = 4;

/// Whether `name` can go in the comma-separated lists xkb reads: a comma would split it, and a
/// NUL would bring Koema Comp down when it hands the list to xkb.
fn is_xkb_name(name: &str) -> bool {
    !name.is_empty() && !name.contains([',', '\0'])
}

fn read_layouts(item: &Item) -> Result<Vec<Layout>, String> {
    let wrong = || {
        gettext("precisa ser uma lista de até 4 { layout = \"…\", variant = \"…\" }, sem vírgulas nos nomes")
    };
    if item.as_array().is_some_and(toml_edit::Array::is_empty) {
        return Ok(vec![]);
    }
    let tables = item.clone().into_array_of_tables().map_err(|_| wrong())?;
    if tables.len() > MAX_LAYOUTS {
        return Err(wrong());
    }
    tables
        .iter()
        .map(|table| {
            let text = |name| {
                table
                    .get(name)
                    .map(|item: &Item| item.as_str().ok_or_else(wrong))
                    .transpose()
            };
            if table
                .iter()
                .any(|(name, _)| name != "layout" && name != "variant")
            {
                return Err(wrong());
            }
            let layout = text("layout")?
                .filter(|name| is_xkb_name(name))
                .ok_or_else(wrong)?;
            let variant = text("variant")?.unwrap_or_default();
            if !variant.is_empty() && !is_xkb_name(variant) {
                return Err(wrong());
            }
            Ok(Layout {
                layout: layout.into(),
                variant: variant.into(),
            })
        })
        .collect()
}

/// `layouts` as the file writes them.
pub fn layouts_item(layouts: &[Layout]) -> Item {
    let mut array = toml_edit::Array::new();
    for layout in layouts {
        let mut table = toml_edit::InlineTable::new();
        table.insert("layout", layout.layout.as_str().into());
        if !layout.variant.is_empty() {
            table.insert("variant", layout.variant.as_str().into());
        }
        array.push(table);
    }
    value(array)
}

fn read_options(item: &Item) -> Result<Vec<String>, String> {
    item.as_array()
        .and_then(|array| {
            array
                .iter()
                .map(|option| {
                    option
                        .as_str()
                        .filter(|name| is_xkb_name(name))
                        .map(str::to_owned)
                })
                .collect()
        })
        .ok_or_else(|| gettext("precisa ser uma lista de opções do XKB, como [\"caps:escape\"]"))
}

/// `[mouse]`: every pointer libinput does not take for a touchpad, trackpoints and trackballs
/// included. `None`: the key is not in the file, and each device keeps libinput's own default
/// for it, which differs from device to device.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mouse {
    /// From -1, the slowest, to 1.
    pub speed: Option<f64>,
    /// Whether moving faster moves the pointer farther (libinput's adaptive profile); off, the
    /// flat one.
    pub acceleration: Option<bool>,
    pub natural_scroll: bool,
    /// The left and right buttons swapped.
    pub left_handed: Option<bool>,
}

/// `[touchpad]`: what libinput takes for a touchpad, a device that can tap with fingers. `None`
/// as in [`Mouse`].
#[derive(Debug, Clone, PartialEq)]
pub struct Touchpad {
    pub speed: Option<f64>,
    pub acceleration: Option<bool>,
    pub natural_scroll: bool,
    pub tap_to_click: bool,
    /// Pressing the touchpad down with two fingers is the right button (libinput's clickfinger
    /// method); off, the bottom right corner is (button areas).
    pub two_finger_click: Option<bool>,
    pub disable_while_typing: Option<bool>,
}

impl Default for Touchpad {
    fn default() -> Self {
        Self {
            speed: None,
            acceleration: None,
            natural_scroll: false,
            tap_to_click: true,
            two_finger_click: None,
            disable_while_typing: None,
        }
    }
}

fn speed(item: &Item) -> Result<f64, String> {
    item.as_float()
        .or(item.as_integer().map(|n| n as f64))
        .filter(|speed| (-1.0..=1.0).contains(speed))
        .ok_or_else(|| gettext("precisa ser um número de -1 a 1"))
}

pub(crate) fn boolean(item: &Item) -> Result<bool, String> {
    item.as_bool().ok_or_else(|| gettext("precisa ser true ou false"))
}

/// `#rrggbb`.
fn color(item: &Item) -> Result<[u8; 3], String> {
    item.as_str()
        .and_then(crate::appearance::hex_color)
        .ok_or_else(|| gettext("precisa ser uma cor como \"#42a5f5\""))
}

fn color_item([r, g, b]: [u8; 3]) -> Item {
    value(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// An option a device has its own default for: absent (`Item::None`) is `None`.
fn unset_or<T>(item: &Item, read: fn(&Item) -> Result<T, String>) -> Result<Option<T>, String> {
    match item {
        Item::None => Ok(None),
        item => read(item).map(Some),
    }
}

/// The `Key` of a true-or-false option of `[mouse]` or `[touchpad]`; `device` for one whose
/// default is the device's own.
macro_rules! switch {
    ($section:ident . $name:ident, $description:literal) => {
        Key {
            path: &[stringify!($section), stringify!($name)],
            description: $description,
            get: |c| value(c.$section.$name),
            set: |c, item| {
                c.$section.$name = boolean(item)?;
                Ok(())
            },
        }
    };
    (device $section:ident . $name:ident, $description:literal) => {
        Key {
            path: &[stringify!($section), stringify!($name)],
            description: $description,
            get: |c| c.$section.$name.map_or(Item::None, value),
            set: |c, item| {
                c.$section.$name = unset_or(item, boolean)?;
                Ok(())
            },
        }
    };
}

/// The `Key` of the speed of `[mouse]` or `[touchpad]`, the device's own when absent.
macro_rules! speed {
    ($section:ident, $description:literal) => {
        Key {
            path: &[stringify!($section), "speed"],
            description: $description,
            get: |c| c.$section.speed.map_or(Item::None, value),
            set: |c, item| {
                c.$section.speed = unset_or(item, speed)?;
                Ok(())
            },
        }
    };
}

impl Model for KoemaComp {
    const FILE: &'static str = "koema-comp.toml";
    const KEYS: &'static [Key<Self>] = with_actions!(keys_and_actions!(
        Key {
            path: &["keyboard", "repeat_delay"],
            description: "Quanto tempo, em milissegundos, uma tecla fica apertada antes de começar a se repetir.",
            get: |c| value(i64::from(c.keyboard.repeat_delay)),
            set: |c, item| {
                c.keyboard.repeat_delay = integer(item, 100..=2000)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["keyboard", "repeat_rate"],
            description: "Quantas vezes por segundo uma tecla apertada se repete.",
            get: |c| value(i64::from(c.keyboard.repeat_rate)),
            set: |c, item| {
                c.keyboard.repeat_rate = integer(item, 1..=100)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["keyboard", "numlock"],
            description: "Se a sessão real começa com o Num Lock ligado, para os dígitos do teclado \
                          numérico valerem desde o início, na senha da tela de bloqueio inclusive. \
                          A tecla Num Lock continua ligando e desligando.",
            get: |c| value(c.keyboard.numlock),
            set: |c, item| {
                c.keyboard.numlock = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["keyboard", "layouts"],
            description: "Os layouts do teclado, até 4, o primeiro valendo ao entrar, como \
                          [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]. Vazio: valem \
                          as variáveis XKB_DEFAULT_LAYOUT e XKB_DEFAULT_VARIANT.",
            get: |c| layouts_item(&c.keyboard.layouts),
            set: |c, item| {
                c.keyboard.layouts = read_layouts(item)?;
                Ok(())
            },
        },
        Key {
            path: &["keyboard", "options"],
            description: "As opções do XKB, como [\"caps:escape\"]. Vazio: vale a variável XKB_DEFAULT_OPTIONS.",
            get: |c| value(c.keyboard.options.iter().collect::<toml_edit::Array>()),
            set: |c, item| {
                c.keyboard.options = read_options(item)?;
                Ok(())
            },
        },
        // the device's own when absent, so the example only describes them: each table ends
        // with a key it writes, which carries their comments
        speed!(
            mouse,
            "A velocidade do ponteiro do mouse, de -1 (a mais lenta) a 1 (a mais rápida), como \
             speed = 0.5. Sem a chave, a do próprio mouse."
        ),
        switch!(
            device mouse.acceleration,
            "Se o ponteiro do mouse vai mais longe quando o mouse se move mais rápido: \
             acceleration = false desliga. Sem a chave, o padrão do próprio mouse."
        ),
        switch!(
            device mouse.left_handed,
            "left_handed = true troca os botões esquerdo e direito do mouse, para canhotos. Sem a \
             chave, o padrão do próprio mouse."
        ),
        switch!(
            mouse.natural_scroll,
            "Rolagem natural no mouse: o conteúdo acompanha o movimento da roda, como numa tela de toque."
        ),
        speed!(
            touchpad,
            "A velocidade do ponteiro do touchpad, de -1 (a mais lenta) a 1 (a mais rápida), como \
             speed = 0.5. Sem a chave, a do próprio touchpad."
        ),
        switch!(
            device touchpad.acceleration,
            "Se o ponteiro vai mais longe quando o dedo se move mais rápido no touchpad: \
             acceleration = false desliga. Sem a chave, o padrão do próprio touchpad."
        ),
        switch!(
            device touchpad.two_finger_click,
            "two_finger_click = true: apertar o touchpad com dois dedos vale o botão direito; false: \
             o botão direito é apertar o canto de baixo à direita. Sem a chave, o padrão do próprio \
             touchpad."
        ),
        switch!(
            device touchpad.disable_while_typing,
            "disable_while_typing = true desativa o touchpad enquanto se digita, para a mão não \
             mover o ponteiro sem querer. Sem a chave, o padrão do próprio touchpad."
        ),
        switch!(
            touchpad.natural_scroll,
            "Rolagem natural no touchpad: o conteúdo acompanha o movimento dos dedos, como numa tela de toque."
        ),
        switch!(touchpad.tap_to_click, "Um toque leve no touchpad vale um clique."),
        Key {
            path: ARRANGEMENT,
            description: "O arranjo dos monitores, um [[arrangement]] por conjunto de monitores, com um \
                          [[arrangement.monitor]] para cada um: make, model e serial (ou só connector), \
                          enabled, x, y, width, height, refresh em Hz, scale (de 1 a 3, ou \"auto\") e rotation (0, 90, 180 ou 270 graus, no sentido em que o usuário vê a imagem girar: horário); mirror faz o monitor mostrar a imagem de outro, sem Áreas de Trabalho, barra nem lugar próprios: o conector dele, como \"DP-1\", ou { make = \"…\", model = \"…\", serial = \"…\" }.",
            get: |c| arrangement_item(&c.arrangement),
            // the entries are read by `check`, each with its own line
            set: |_, item| {
                tables(item)
                    .map(drop)
                    .ok_or_else(|| gettext("precisa ser uma lista de [[arrangement]]"))
            },
        },
        Key {
            path: &["frame", "corner_radius"],
            description: "O raio dos cantos das janelas, em pixels, de 0 (cantos retos) a 16.",
            get: |c| value(i64::from(c.frame.corner_radius)),
            set: |c, item| {
                c.frame.corner_radius = integer(item, 0..=16)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["frame", "shadow"],
            description: "Se as janelas têm sombra.",
            get: |c| value(c.frame.shadow),
            set: |c, item| {
                c.frame.shadow = item
                    .as_bool()
                    .ok_or_else(|| gettext("precisa ser true ou false"))?;
                Ok(())
            },
        },
        Key {
            path: &["workspaces", "initial"],
            description: "Com quantas Áreas de Trabalho cada monitor começa, de 1 a 10.",
            get: |c| value(i64::from(c.workspaces.initial)),
            set: |c, item| {
                c.workspaces.initial = integer(item, 1..=10)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["effects", "quality"],
            description: "A qualidade dos efeitos: \"auto\" (o Koema Comp escolhe: baixa no desenho por software, alta \
                          numa placa de vídeo), \"high\", \"medium\" (o Desfoque mais leve) ou \"low\" (o mais leve \
                          de todos, para máquinas sem aceleração: o Vidro Líquido sem a refração e sem a sombra, e o Gênio \
                          vira encolhimento).",
            get: |c| value(c.effects.quality.name()),
            set: |c, item| {
                c.effects.quality = Quality::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| gettext("precisa ser \"auto\", \"high\", \"medium\" ou \"low\""))?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["effects", "light"],
            description: "De onde vem a luz da tela, que decide o lado do brilho de borda e o da sombra do Vidro Líquido: \"top\", \
                          \"top_right\", \"right\", \"bottom_right\", \"bottom\", \"bottom_left\", \"left\" ou \
                          \"top_left\" (padrão: de cima e da esquerda).",
            get: |c| value(c.effects.light.name()),
            set: |c, item| {
                c.effects.light = Light::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| {
                        gettext(
                            "precisa ser \"top\", \"top_right\", \"right\", \"bottom_right\", \"bottom\", \
                             \"bottom_left\", \"left\" ou \"top_left\"",
                        )
                    })?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["animations", "enabled"],
            description: "Se o Koema Comp anima as janelas. false: cada mudança aparece de uma vez, já no lugar final. É a chave de antes do nível: vale só no Koema Comp, junto com o `level` de `[motion]` do appearance.toml (o mais restrito vence).",
            get: |c| value(c.animations.enabled),
            set: |c, item| {
                c.animations.enabled = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["animations", "duration_factor"],
            description: "Multiplica a duração das animações, de 0 (sem animação, como enabled = false) a 4 \
                          (quatro vezes mais devagar): 1 é a duração normal, 0.5 a metade. É a chave de antes da velocidade: \
                          vale só no Koema Comp, junto com o `speed` de `[motion]` do appearance.toml (a duração \
                          é a normal vezes esta, dividida pela velocidade).",
            get: |c| value(c.animations.duration_factor),
            set: |c, item| {
                c.animations.duration_factor = item
                    .as_float()
                    .or(item.as_integer().map(|n| n as f64))
                    .filter(|factor| (0.0..=4.0).contains(factor))
                    .ok_or_else(|| gettext("precisa ser um número de 0 a 4"))?;
                Ok(())
            },
        },
        Key {
            path: &["animations", "minimize"],
            description: "Como a janela vai até o ícone dela ao minimizar e volta dele ao restaurar: \"shrink\" (encolhe, \
                          o padrão) ou \"genie\" (o Gênio: a janela afunila até o ícone; no nível de qualidade \
                          baixo, encolhe).",
            get: |c| value(c.animations.minimize.name()),
            set: |c, item| {
                c.animations.minimize = Minimize::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| gettext("precisa ser \"shrink\" ou \"genie\""))?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "default_layout"],
            description: "O layout de uma Área de Trabalho na primeira vez que o Tiling é ligado nela: \"bsp\" (o \
                          padrão: cada janela fica com metade do que sobra), \"columns\" (colunas), \"rows\" \
                          (linhas), \"vertical_stack\" (a principal à esquerda, as outras empilhadas à direita), \
                          \"horizontal_stack\" (a principal em cima, as outras lado a lado embaixo), \
                          \"ultrawide_vertical_stack\" (a principal no meio, a segunda à esquerda, as outras \
                          empilhadas à direita), \"grid\" (grade) ou o nome de um layout da pasta layouts/. Uma \
                          Área que já tem layout fica com ele.",
            get: |c| value(c.tiling.default_layout.name()),
            set: |c, item| {
                let name = item.as_str().filter(|name| !name.is_empty()).ok_or_else(|| {
                    gettext(
                        "precisa ser \"bsp\", \"columns\", \"rows\", \"vertical_stack\", \"horizontal_stack\", \
                         \"ultrawide_vertical_stack\", \"grid\" ou o nome de um layout da pasta layouts/",
                    )
                })?;
                // one of `layouts/` only by its name: Koema Comp, which reads the folder, finds it
                c.tiling.default_layout = TilingLayout::VALUES
                    .into_iter()
                    .find(|(_, builtin)| *builtin == name)
                    .map_or_else(
                        || {
                            TilingLayout::Custom(Arc::new(CustomLayout {
                                name: name.to_owned(),
                                columns: vec![],
                            }))
                        },
                        |(layout, _)| layout,
                    );
                Ok(())
            },
        },
        Key {
            path: &["tiling", "gap"],
            description: "O espaço entre duas janelas do layout, de borda a borda, em pixels, de 0 a 100. Cada Área \
                          de Trabalho começa com este.",
            get: |c| value(i64::from(c.tiling.gap)),
            set: |c, item| {
                c.tiling.gap = integer(item, 0..=100)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "margin"],
            description: "O espaço entre as janelas do layout e a beira da tela (ou das barras), em pixels, de 0 a \
                          100. Cada Área de Trabalho começa com este.",
            get: |c| value(i64::from(c.tiling.margin)),
            set: |c, item| {
                c.tiling.margin = integer(item, 0..=100)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "border_width"],
            description: "A largura da borda das janelas numa Área de Trabalho em Tiling, em pixels, de 0 (sem borda) \
                          a 16.",
            get: |c| value(i64::from(c.tiling.border_width)),
            set: |c, item| {
                c.tiling.border_width = integer(item, 0..=16)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "border_active"],
            description: "A cor da borda da janela do layout em foco, como \"#42a5f5\".",
            get: |c| color_item(c.tiling.border_active),
            set: |c, item| {
                c.tiling.border_active = color(item)?;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "border_unfocused"],
            description: "A cor da borda das janelas sem foco numa Área de Trabalho em Tiling, como \"#808080\".",
            get: |c| color_item(c.tiling.border_unfocused),
            set: |c, item| {
                c.tiling.border_unfocused = color(item)?;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "border_monocle"],
            description: "A cor da borda da janela em monóculo, em foco, como \"#ff3399\".",
            get: |c| color_item(c.tiling.border_monocle),
            set: |c, item| {
                c.tiling.border_monocle = color(item)?;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "border_floating"],
            description: "A cor da borda da janela flutuante em foco numa Área de Trabalho em Tiling, como \"#f5f5a5\".",
            get: |c| color_item(c.tiling.border_floating),
            set: |c, item| {
                c.tiling.border_floating = color(item)?;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "tab_active"],
            description: "A cor da aba da janela mostrada na barra de abas de uma Pilha, como \"#42a5f5\".",
            get: |c| color_item(c.tiling.tab_active),
            set: |c, item| {
                c.tiling.tab_active = color(item)?;
                Ok(())
            },
        },
        Key {
            path: &["tiling", "tab_active_text"],
            description: "A cor do título na aba da janela mostrada de uma Pilha, como \"#000000\". As outras \
                          abas têm as cores da barra de título.",
            get: |c| color_item(c.tiling.tab_active_text),
            set: |c, item| {
                c.tiling.tab_active_text = color(item)?;
                Ok(())
            },
        },
        switch!(
            tiling.focus_follows_mouse,
            "Se, numa Área de Trabalho em Tiling, a janela em que o ponteiro entra ganha o foco do teclado sem \
             clique. Ela não vem para a frente, e uma janela que aparece sob o ponteiro parado não ganha o foco."
        ),
        switch!(
            tiling.mouse_follows_focus,
            "Se o ponteiro vai para o meio da janela em foco quando um atalho ou um comando do koemactl passa o \
             foco a outra janela ou muda a janela em foco de lugar. Um clique e uma janela que abre nunca o levam."
        ),
        switch!(
            tiling.transparent_unfocused,
            "Se as janelas sem foco do layout de uma Área de Trabalho em Tiling ficam levemente transparentes, \
             com a barra de título; a borda continua opaca. As flutuantes, a janela em monóculo, maximizada ou \
             em tela cheia ficam opacas."
        ),
        Key {
            path: &["tiling", "unfocused_opacity"],
            description: "A opacidade das janelas sem foco com transparent_unfocused ligado, em por cento, de 50 a \
                          100 (opaca).",
            get: |c| value(i64::from(c.tiling.unfocused_opacity)),
            set: |c, item| {
                c.tiling.unfocused_opacity = integer(item, 50..=100)? as u32;
                Ok(())
            },
        },
        Key {
            path: TILING_RULES,
            description: "As regras por aplicativo numa Área de Trabalho em Tiling, um [[tiling.rules]] para cada, a \
                          primeira que casa decidindo: app_id (o app_id no Wayland, a classe no X11) e/ou title, \
                          cada um um texto que precisa ser igual (ou { equals = \"…\" }) ou uma comparação: { starts_with = \"…\" }, { \
                          ends_with = \"…\" }, { contains = \"…\" } ou { regex = \"…\" } (em qualquer parte do \
                          texto, a menos que use ^ e $), com maiúsculas e minúsculas contando; e action: \"float\" (abre flutuando; Mod+F a põe no layout) ou \"ignore\" (sempre flutua, \
                          sem a borda do Tiling), e/ou workspace: o número da Área de Trabalho, de 1 a 10, em que \
                          a janela abre, no monitor em que ela abriria e em qualquer Modo \
                          de Janelas, sem mostrar a Área nem levar o foco. Como: [[tiling.rules]] app_id = \"org.gnome.Calculator\" \
                          action = \"float\". Vale para as janelas que abrirem depois de salvar.",
            get: |c| rules_item(&c.tiling.rules),
            // the entries are read by `check`, each with its own line
            set: |_, item| {
                tables(item)
                    .map(drop)
                    .ok_or_else(|| gettext("precisa ser uma lista de [[tiling.rules]]"))
            },
        },
        Key {
            path: &["idle", "lock_after"],
            description: "Depois de quantos segundos sem ninguém mexer a sessão bloqueia e a tela apaga. 0: nunca.",
            get: |c| value(i64::from(c.idle.lock_after)),
            set: |c, item| {
                c.idle.lock_after = integer(item, 0..=86_400)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["idle", "suspend_on_battery_after"],
            description: "Depois de quantos segundos sem ninguém mexer o computador suspende, só na bateria: na \
                          tomada ele nunca suspende sozinho. 0: nunca.",
            get: |c| value(i64::from(c.idle.suspend_on_battery_after)),
            set: |c, item| {
                c.idle.suspend_on_battery_after = integer(item, 0..=86_400)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["night_light", "mode"],
            description: "Se a tela fica mais quente, para descansar a vista à noite: \"off\" (desligada, o padrão), \
                          \"on\" (sempre) ou \"schedule\" (das horas de from até as de to, entrando e saindo aos \
                          poucos).",
            get: |c| value(c.night_light.mode.name()),
            set: |c, item| {
                c.night_light.mode = NightLightMode::VALUES
                    .iter()
                    .find(|(_, name)| item.as_str() == Some(name))
                    .ok_or_else(|| gettext("precisa ser \"off\", \"on\" ou \"schedule\""))?
                    .0;
                Ok(())
            },
        },
        Key {
            path: &["night_light", "from"],
            description: "A hora, no relógio do computador, em que a luz noturna liga no modo \"schedule\", como \
                          \"20:00\".",
            get: |c| clock_item(c.night_light.from),
            set: |c, item| {
                c.night_light.from = clock_time(item)?;
                Ok(())
            },
        },
        Key {
            path: &["night_light", "to"],
            description: "A hora em que a luz noturna desliga no modo \"schedule\", como \"06:00\". Pode ser a da \
                          manhã seguinte: de 20:00 a 06:00 atravessa a meia-noite.",
            get: |c| clock_item(c.night_light.to),
            set: |c, item| {
                c.night_light.to = clock_time(item)?;
                Ok(())
            },
        },
        Key {
            path: &["night_light", "temperature"],
            description: "A temperatura de cor da tela com a luz noturna ligada, em kelvin, de 2500 (a mais quente) \
                          a 6500 (sem mudança).",
            get: |c| value(i64::from(c.night_light.temperature)),
            set: |c, item| {
                c.night_light.temperature = integer(item, 2500..=6500)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["shortcuts", "super_tap"],
            description: "Se um toque de Super sozinho abre o Menu Iniciar, na sessão real.",
            get: |c| value(c.shortcuts.super_tap),
            set: |c, item| {
                c.shortcuts.super_tap = item
                    .as_bool()
                    .ok_or_else(|| gettext("precisa ser true ou false"))?;
                Ok(())
            },
        },
        Key {
            path: &["shortcuts", "terminal"],
            description: "O terminal que o atalho de abrir o terminal abre, pelo nome do arquivo de aplicativo dele, como \
                          \"org.kde.konsole.desktop\". Vazio: o da variável TERMINAL, ou o foot, ou o primeiro terminal instalado, pela ordem do nome.",
            get: |c| value(&c.shortcuts.terminal),
            set: |c, item| {
                c.shortcuts.terminal = shortcuts::desktop_id(item)?;
                Ok(())
            },
        },
        Key {
            path: &["shortcuts", "browser"],
            description: "O navegador que o atalho de abrir o navegador abre, pelo nome do arquivo de aplicativo dele, como \
                          \"firefox.desktop\". Vazio: o navegador padrão do sistema para páginas da web.",
            get: |c| value(&c.shortcuts.browser),
            set: |c, item| {
                c.shortcuts.browser = shortcuts::desktop_id(item)?;
                Ok(())
            },
        },
        Key {
            path: &["shortcuts", "custom"],
            description: "Os atalhos do usuário, um [[shortcuts.custom]] para cada: keys, como \"Mod+B\", e \
                          command, o programa e os argumentos dele, como [\"firefox\", \"--new-window\"].",
            get: |c| c.shortcuts.custom_item(),
            // the entries are read by `check`, each with its own line
            set: |_, item| {
                tables(item)
                    .map(drop)
                    .ok_or_else(|| gettext("precisa ser uma lista de [[shortcuts.custom]]"))
            },
        },
    ));

    /// The real session's, with Super as `Mod`: the window mode is for trying Koema Comp out.
    fn for_example() -> Self {
        let mut koema_comp = Self::default();
        koema_comp.shortcuts.modifier = crate::shortcuts::Modifier::Super;
        koema_comp
    }

    /// Reads `[[arrangement]]` and `[[shortcuts.custom]]`, and finds two shortcuts with the same
    /// keys: an entry that is not valid is an error on its line, and the arrangement, or the
    /// shortcuts, as a whole keep the ones in force. A Tiling default yields to the file's
    /// shortcut with its keys, an error of the Tiling action. Reads `[[tiling.rules]]`, each
    /// invalid rule an error left out alone. Keeps the line of a `default_layout` of `layouts/`.
    fn check(
        config: &mut Self,
        in_force: &Self,
        document: &Table,
        line: &dyn Fn(usize) -> usize,
        _warnings: &mut Vec<(Option<usize>, String)>,
    ) -> Vec<Rejected> {
        let keyboard = document.get("keyboard").and_then(Item::as_table_like);
        let layouts = keyboard.and_then(|table| table.key("layouts"));
        if !config.keyboard.layouts.is_empty() {
            config.keyboard.layouts_line = layouts.and_then(|key| key.span()).map(|span| line(span.start));
        }
        if let TilingLayout::Custom(_) = config.tiling.default_layout {
            let tiling = document.get("tiling").and_then(Item::as_table_like);
            let default_layout = tiling.and_then(|table| table.key("default_layout"));
            config.tiling.default_layout_line = default_layout
                .and_then(|key| key.span())
                .map(|span| line(span.start));
        }
        let mut errors = check_arrangement(config, in_force, document, line);
        errors.extend(check_rules(config, in_force, document, line));
        errors.extend(shortcuts::check(
            &mut config.shortcuts,
            &in_force.shortcuts,
            document,
            line,
        ));
        errors
    }
}

/// Reads `[[arrangement]]`: an entry that is not valid is an error on its line, and the
/// arrangement as a whole keeps the one in force.
fn check_arrangement(
    config: &mut KoemaComp,
    in_force: &KoemaComp,
    document: &Table,
    line: &dyn Fn(usize) -> usize,
) -> Vec<Rejected> {
    let Some(item) = document.get("arrangement") else {
        return vec![];
    };
    let Some(tables) = tables(item) else {
        // the key's error is given already
        config.arrangement = in_force.arrangement.clone();
        return vec![];
    };
    let mut errors = Vec::new();
    for table in tables {
        let at = table.span().map(|span| line(span.start));
        match read_arrangement(table, line) {
            Ok(arrangement) => {
                let ids: Vec<MonitorId> = arrangement.monitors.iter().map(|m| m.id.clone()).collect();
                if config.arrangement_of(&ids).is_some() {
                    errors.push((at, gettext("este conjunto de monitores já tem um arranjo")));
                } else {
                    config.arrangement.push(Arrangement {
                        line: at,
                        ..arrangement
                    });
                }
            }
            Err((inner, reason)) => errors.push((inner.or(at), reason)),
        }
    }
    if !errors.is_empty() {
        config.arrangement = in_force.arrangement.clone();
    }
    errors
        .into_iter()
        .map(|(at, reason)| (ARRANGEMENT, at, reason))
        .collect()
}

const ARRANGEMENT: &[&str] = &["arrangement"];

/// Reads `[[tiling.rules]]`: a rule that is not valid is an error on its line, with its number,
/// and is left out; the others are in force.
fn check_rules(
    config: &mut KoemaComp,
    in_force: &KoemaComp,
    document: &Table,
    line: &dyn Fn(usize) -> usize,
) -> Vec<Rejected> {
    let tiling = document.get("tiling").and_then(Item::as_table_like);
    let Some(item) = tiling.and_then(|tiling| tiling.get("rules")) else {
        return vec![];
    };
    let Some(tables) = tables(item) else {
        // the key's error is given already
        config.tiling.rules = in_force.tiling.rules.clone();
        return vec![];
    };
    let mut errors = Vec::new();
    for (number, table) in (1..).zip(tables) {
        match read_rule(table) {
            Ok(rule) => config.tiling.rules.push(rule),
            Err(reason) => {
                let at = table.span().map(|span| line(span.start));
                let reason = format!(
                    "{} {reason}",
                    gettext("regra {number}:").replace("{number}", &number.to_string())
                );
                errors.push((TILING_RULES, at, reason));
            }
        }
    }
    errors
}

const TILING_RULES: &[&str] = &["tiling", "rules"];

/// The path in [`KoemaComp::KEYS`] of `name` in `[shortcuts]`.
pub(crate) fn shortcut_key(name: &str) -> &'static [&'static str] {
    KoemaComp::KEYS
        .iter()
        .map(|key| key.path)
        .find(|path| *path == ["shortcuts", name])
        .expect("a key of [shortcuts]")
}
