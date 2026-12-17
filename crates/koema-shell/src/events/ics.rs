//! The text of iCalendar (RFC 5545), below what an event means: lines that fold at 75 octets,
//! properties with parameters, components inside components, and the escapes of text. It reads
//! what other programs write (CRLF, LF or CR ends of line, a byte order mark, a fold that cut a
//! letter in two) and writes what they all read (CRLF, folded at 75 octets on a letter's edge).
//!
//! Nothing is dropped: a line that is not a property is kept as it was ([`Item::Raw`]), and a
//! property or component is kept whole whether or not [`super::event`] understands it.

use gettextrs::gettext;

/// A parameter of a property, `TZID=America/Sao_Paulo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    /// In capitals.
    pub name: String,
    /// As written: with its quotes when it had them, a list with its commas.
    pub value: String,
}

impl Param {
    /// A parameter whose value is quoted when it has to be.
    pub fn new(name: &str, value: &str) -> Param {
        let value = value.replace('"', "");
        Param {
            name: name.to_ascii_uppercase(),
            value: if value.contains([';', ':', ',']) {
                format!("\"{value}\"")
            } else {
                value
            },
        }
    }

    /// The value without its quotes.
    pub fn unquoted(&self) -> &str {
        let value = self.value.as_str();
        value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or(value)
    }
}

/// A property: `NAME;PARAM=value:value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// In capitals.
    pub name: String,
    pub params: Vec<Param>,
    /// As written: a text is still escaped.
    pub value: String,
}

impl Line {
    pub fn new(name: &str, value: impl Into<String>) -> Line {
        Line {
            name: name.to_ascii_uppercase(),
            params: Vec::new(),
            value: value.into(),
        }
    }

    pub fn with_param(mut self, name: &str, value: &str) -> Line {
        self.params.push(Param::new(name, value));
        self
    }

    /// The value of the parameter `name`, without quotes.
    pub fn param(&self, name: &str) -> Option<&str> {
        (self.params.iter())
            .find(|param| param.name.eq_ignore_ascii_case(name))
            .map(Param::unquoted)
    }

    /// The value as the text it holds, the escapes undone.
    pub fn text(&self) -> String {
        unescape(&self.value)
    }
}

/// What a component holds, in the order the file had it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Line(Line),
    Component(Component),
    /// A line that is not a property (no colon, a parameter without `=`), kept as it came.
    Raw(String),
}

/// `BEGIN:NAME` ... `END:NAME`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    /// In capitals.
    pub name: String,
    pub items: Vec<Item>,
}

impl Component {
    pub fn new(name: &str) -> Component {
        Component {
            name: name.to_ascii_uppercase(),
            items: Vec::new(),
        }
    }

    pub fn push(&mut self, line: Line) {
        self.items.push(Item::Line(line));
    }

    /// The first property called `name`.
    pub fn line(&self, name: &str) -> Option<&Line> {
        self.lines().find(|line| line.name == name)
    }

    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.items.iter().filter_map(|item| match item {
            Item::Line(line) => Some(line),
            _ => None,
        })
    }
}

/// Why a file is not iCalendar. The line is the file's, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub kind: ParseErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseErrorKind {
    /// A line that is not UTF-8.
    NotUtf8,
    /// No `BEGIN:VCALENDAR`: a text, or another kind of file.
    NotCalendar,
    /// `END:` of another component than the one open.
    Mismatched { open: String, closed: String },
    /// `END:` with nothing open.
    UnexpectedEnd(String),
    /// The file ended inside a component: cut short.
    Unclosed(String),
}

impl ParseError {
    /// The words for the person, in the session language.
    pub fn text(&self) -> String {
        let line = self.line.to_string();
        match &self.kind {
            ParseErrorKind::NotUtf8 => {
                gettext("Linha {line}: o texto não está em UTF-8.").replace("{line}", &line)
            }
            ParseErrorKind::NotCalendar => gettext("O arquivo não é um calendário iCalendar (.ics)."),
            ParseErrorKind::Mismatched { open, closed } => gettext(
                "Linha {line}: END:{closed} fecha um componente que não está aberto (o aberto é {open}).",
            )
            .replace("{line}", &line)
            .replace("{closed}", closed)
            .replace("{open}", open),
            ParseErrorKind::UnexpectedEnd(name) => gettext("Linha {line}: END:{name} sem BEGIN.")
                .replace("{line}", &line)
                .replace("{name}", name),
            ParseErrorKind::Unclosed(name) => gettext(
                "O componente {name}, aberto na linha {line}, não foi fechado: o arquivo parece cortado.",
            )
            .replace("{name}", name)
            .replace("{line}", &line),
        }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

impl std::error::Error for ParseError {}

/// The physical lines of `bytes`, whatever ends them.
fn physical_lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = Some(bytes);
    std::iter::from_fn(move || {
        let text = rest?;
        match text.iter().position(|byte| matches!(byte, b'\r' | b'\n')) {
            Some(end) => {
                let after = if text[end] == b'\r' && text.get(end + 1) == Some(&b'\n') {
                    end + 2
                } else {
                    end + 1
                };
                rest = Some(&text[after..]);
                Some(&text[..end])
            }
            None => {
                rest = None;
                (!text.is_empty()).then_some(text)
            }
        }
    })
}

/// The logical lines (the folds undone, on the bytes, so a fold in the middle of a letter does no
/// harm) with the number of the physical line each began at.
fn logical_lines(bytes: &[u8]) -> Vec<(usize, Vec<u8>)> {
    let mut lines: Vec<(usize, Vec<u8>)> = Vec::new();
    for (index, physical) in physical_lines(bytes).enumerate() {
        match (physical.first(), lines.last_mut()) {
            (Some(b' ' | b'\t'), Some((_, last))) => last.extend_from_slice(&physical[1..]),
            _ if physical.trim_ascii().is_empty() => {}
            _ => lines.push((index + 1, physical.to_vec())),
        }
    }
    lines
}

/// One content line as a property; `None` when it is not one.
fn parse_line(text: &str) -> Option<Line> {
    let name_end = text.find([';', ':'])?;
    let name = &text[..name_end];
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return None;
    }
    let mut rest = &text[name_end..];
    let mut params = Vec::new();
    while let Some(after) = rest.strip_prefix(';') {
        let equals = after.find(['=', ';', ':'])?;
        if after.as_bytes()[equals] != b'=' || equals == 0 {
            return None;
        }
        let value_start = equals + 1;
        let mut quoted = false;
        let value_end = after[value_start..]
            .find(|ch: char| {
                if ch == '"' {
                    quoted = !quoted;
                }
                !quoted && (ch == ';' || ch == ':')
            })
            .map(|end| end + value_start)?;
        params.push(Param {
            name: after[..equals].to_ascii_uppercase(),
            value: after[value_start..value_end].to_owned(),
        });
        rest = &after[value_end..];
    }
    Some(Line {
        name: name.to_ascii_uppercase(),
        params,
        value: rest.strip_prefix(':')?.to_owned(),
    })
}

/// The components of an iCalendar stream: one or more `VCALENDAR`, each as it is.
pub fn parse(bytes: &[u8]) -> Result<Vec<Component>, ParseError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut done = Vec::new();
    // what is open: its first line, and the component being filled
    let mut open: Vec<(usize, Component)> = Vec::new();
    for (line_number, bytes) in logical_lines(bytes) {
        let text = std::str::from_utf8(&bytes).map_err(|_| ParseError {
            line: line_number,
            kind: ParseErrorKind::NotUtf8,
        })?;
        let item = match parse_line(text) {
            Some(line) if line.name == "BEGIN" => {
                open.push((line_number, Component::new(line.value.trim())));
                continue;
            }
            Some(line) if line.name == "END" => {
                let name = line.value.trim().to_ascii_uppercase();
                let Some((_, component)) = open.pop() else {
                    return Err(ParseError {
                        line: line_number,
                        kind: ParseErrorKind::UnexpectedEnd(name),
                    });
                };
                if component.name != name {
                    return Err(ParseError {
                        line: line_number,
                        kind: ParseErrorKind::Mismatched {
                            open: component.name,
                            closed: name,
                        },
                    });
                }
                match open.last_mut() {
                    Some((_, parent)) => parent.items.push(Item::Component(component)),
                    None => done.push(component),
                }
                continue;
            }
            Some(line) => Item::Line(line),
            None => Item::Raw(text.to_owned()),
        };
        match open.last_mut() {
            Some((_, component)) => component.items.push(item),
            // anything but a BEGIN outside the calendar: not a calendar
            None => {
                return Err(ParseError {
                    line: line_number,
                    kind: ParseErrorKind::NotCalendar,
                });
            }
        }
    }
    if let Some((line, component)) = open.pop() {
        return Err(ParseError {
            line,
            kind: ParseErrorKind::Unclosed(component.name),
        });
    }
    if done.iter().all(|component| component.name != "VCALENDAR") {
        return Err(ParseError {
            line: 1,
            kind: ParseErrorKind::NotCalendar,
        });
    }
    Ok(done)
}

/// A line written at most 75 octets wide, the rest on lines that begin with a space, never
/// cutting a letter.
fn push_folded(out: &mut String, line: &str) {
    let mut width = 0;
    for ch in line.chars() {
        let len = ch.len_utf8();
        if width + len > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(ch);
        width += len;
    }
    out.push_str("\r\n");
}

fn write_component(out: &mut String, component: &Component) {
    push_folded(out, &format!("BEGIN:{}", component.name));
    for item in &component.items {
        match item {
            Item::Line(line) => {
                let mut text = line.name.clone();
                for param in &line.params {
                    text.push(';');
                    text.push_str(&param.name);
                    text.push('=');
                    text.push_str(&param.value);
                }
                text.push(':');
                text.push_str(&line.value);
                push_folded(out, &text);
            }
            Item::Component(inner) => write_component(out, inner),
            Item::Raw(text) => push_folded(out, text),
        }
    }
    push_folded(out, &format!("END:{}", component.name));
}

/// The text of a file with these components, CRLF line ends.
pub fn write(components: &[Component]) -> String {
    let mut out = String::new();
    for component in components {
        write_component(&mut out, component);
    }
    out
}

/// The escapes of a TEXT value: `\\`, `\;`, `\,` and `\n` for a new line.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("\\n");
            }
            '\n' => out.push_str("\\n"),
            ch => out.push(ch),
        }
    }
    out
}

/// Undoes [`escape`]. A backslash before any other letter gives the letter, and one at the very
/// end stays, as programs that write a path in a note do.
pub fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
