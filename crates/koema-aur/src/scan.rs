// SPDX-License-Identifier: GPL-3.0-or-later
//! The scanner of AUR recipes. Ported from `pkgscan` of the CachyOS package installer
//! (https://github.com/CachyOS/packageinstaller, GPL-3.0-or-later; its files carry only the SPDX
//! line and no copyright holder, so none is named here): the line rules, the reading of the
//! PKGBUILD's arrays and assignments without running it, the checks of the sources and the masking
//! of the paths a build is meant to write to. What this file adds: text tricks (direction, invisible
//! characters, `\r`, NUL, ESC) in every file, `SKIP` sums and VCS sources as findings of their own,
//! install scriptlets named, every file read (not eight), and the `.SRCINFO` compared with what the
//! PKGBUILD plainly assigns. Not ported: the names that look alike, the git tracking of sources and
//! the translation machinery.
//!
//! It works on text only: nothing is sourced or executed. A list of findings, however short or
//! empty, says nothing about whether a recipe is safe: indirect variables, `eval`, code written by
//! `prepare()` and what the sources hold at download time are out of its sight.

#![allow(clippy::too_many_arguments)]
use std::{cell::Cell, collections::HashMap, net::IpAddr};

use gettextrs::gettext;
use glib::{GString, Regex, RegexCompileFlags, RegexMatchFlags};

use crate::{
    marks::{Trick, trick, visible},
    recipe::{File, Recipe, Source},
};

const MAX_PER_RULE: usize = 5;
const MAX_EXCERPT: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Danger,
}

/// What was found, where, how serious, in words a person who does not program can follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub id: &'static str,
    pub severity: Severity,
    /// Empty for what concerns the package as a whole.
    pub file: String,
    /// 1-based; 0 when not tied to a line.
    pub line: u32,
    pub title: String,
    pub detail: String,
    /// The line, through `marks::visible`.
    pub excerpt: String,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub findings: Vec<Finding>,
    /// Hosts the sources are downloaded from.
    pub hosts: Vec<String>,
    /// Files that run on the machine: install scriptlets, scripts, hooks, units.
    pub runs: Vec<String>,
}

// ---------------------------------------------------------------------------------------- rules

/// Something at the position of a command, as opposed to an argument or a string.
const CMD: &str = r"(?:^|[;&|({`]|\b(?:then|do|else|elif|if|while|exec|sudo|xargs|env|time|nice)\s|\bExec\s*=)\s*";
const SCRIPT: u8 = 2;
const PKGBUILD: u8 = 1;
const BOTH: u8 = 3;

struct Rule {
    id: &'static str,
    severity: Severity,
    scope: u8,
    /// Only the first rule of a group that matches a line is reported (1 net, 2 decode).
    group: u8,
    pattern: String,
    title: &'static str,
    detail: &'static str,
}

/// Marks a text for translation without translating it yet (`xgettext --keyword=noop`).
fn noop(text: &'static str) -> &'static str {
    text
}

fn rule(id: &'static str, severity: Severity, scope: u8, group: u8, pattern: String, title: &'static str, detail: &'static str) -> Rule {
    Rule { id, severity, scope, group, pattern, title, detail }
}

fn rules() -> Vec<Rule> {
    vec![
        rule("pipe-to-shell", Severity::Danger, BOTH, 1,
            r#"\b(?:curl|wget|fetch|aria2c)\b[^|#]*\|\s*(?:sudo\s+)?(?:env\s+)?(?:(?:ba|z|da|k|fi)?sh|python[0-9.]*|perl|ruby|node)\b|\b(?:ba|z|da)?sh\s+<\(\s*(?:curl|wget)\b|\b(?:ba|z|da)?sh\s+-c\s+["']?\$\(\s*(?:curl|wget)\b|\b(?:source|\.)\s+<\(\s*(?:curl|wget)\b|\beval\b[^#]*\$\(\s*(?:curl|wget)\b"#.into(),
            noop("Baixa um programa e o executa na hora"),
            noop("O código baixado roda sem ser guardado nem conferido, e pode mudar a qualquer momento.")),
        rule("download", Severity::Warning, BOTH, 1,
            format!(r"{CMD}(?:curl|wget|aria2c)\s|{CMD}git\s+(?:-\S+\s+)*clone\b"),
            noop("Baixa algo que não está na lista de fontes"),
            noop("Só os arquivos de source=() têm a soma conferida. Este download não tem.")),
        rule("decode-exec", Severity::Danger, BOTH, 2,
            r"\bbase64\s+(?:-d|-D|--decode)\b[^#]*\|\s*(?:sudo\s+)?(?:ba|z|da)?sh\b|\beval\b[^#]*\bbase64\b|\bxxd\s+-r\b[^#]*\|\s*(?:ba|z|da)?sh\b".into(),
            noop("Decodifica um texto escondido e o executa"),
            noop("Codificar um comando antes de rodá-lo só serve para escondê-lo.")),
        rule("decode", Severity::Warning, BOTH, 2,
            r"\bbase64\s+(?:-d|-D|--decode)\b|\bopenssl\s+enc\s+-d\b|\bxxd\s+-r\b".into(),
            noop("Decodifica dados codificados"),
            noop("Veja o que são os dados decodificados e o que se faz com eles.")),
        rule("reverse-shell", Severity::Danger, BOTH, 0,
            r"/dev/(?:tcp|udp)/|\b(?:nc|ncat|netcat)\b[^#]*\s-[a-zA-Z]*e\b|\bsocat\b[^#]*\bexec:|\bbash\s+-i\s*>&".into(),
            noop("Abre uma conexão de rede pelo terminal"),
            noop("É assim que se começa o controle remoto de uma máquina. Montar ou instalar um pacote não precisa disso.")),
        rule("credentials", Severity::Danger, BOTH, 0,
            r"\.ssh/|\bid_(?:rsa|ed25519|ecdsa)\b|\.gnupg\b|/etc/shadow\b|\.aws/credentials|\.mozilla/|cookies\.sqlite|logins\.json|Login Data|\.config/(?:google-chrome|chromium|BraveSoftware|discord)|wallet\.dat|\.kube/config|\.netrc\b|\.git-credentials|\.local/share/keyrings".into(),
            noop("Acessa chaves, senhas ou dados do navegador"),
            noop("Estes arquivos guardam os seus acessos. Montar ou instalar um pacote nunca os usa.")),
        rule("root-access", Severity::Danger, BOTH, 0,
            r"/etc/sudoers|\bvisudo\b|/etc/polkit-1/rules\.d|/etc/ld\.so\.preload|/etc/pam\.d".into(),
            noop("Muda quem pode virar administrador"),
            noop("Mexer em sudo, polkit, PAM ou na lista de bibliotecas pré-carregadas pode dar acesso de administrador duradouro e silencioso.")),
        rule("destructive", Severity::Danger, BOTH, 0,
            format!(r#"{CMD}rm\s+(?:-\S+\s+)*["']?(?:/|~|\$HOME|\$\{{HOME\}})["']?/?\*?(?:\s|$)"#),
            noop("Apaga uma pasta inteira"),
            noop("Isto apaga a raiz do sistema ou a pasta pessoal.")),
        rule("obfuscated-escapes", Severity::Warning, BOTH, 0,
            r"(?:\\x[0-9a-fA-F]{2}){8,}|(?:\\[0-7]{3}){8,}".into(),
            noop("Tem texto escondido em códigos de escape"),
            noop("Um script legível não precisa escrever o texto byte a byte.")),
        rule("eval", Severity::Warning, BOTH, 0,
            format!(r"{CMD}eval\s"),
            noop("Roda um texto montado na hora"),
            noop("Com eval o comando que de fato roda não aparece no script. Veja de onde vem o texto.")),
        rule("privilege", Severity::Warning, PKGBUILD, 0,
            format!(r"{CMD}(?:sudo|doas|pkexec)\s|{CMD}su\s+(?:-\S*\s+)*\S"),
            noop("Pede direitos de administrador durante a montagem"),
            noop("A montagem roda como o seu usuário e não deve precisar de administrador.")),
        rule("home", Severity::Warning, BOTH, 0,
            r"(?<![A-Za-z0-9_])(?:\$HOME\b|\$\{HOME\}|~/)|(?<![A-Za-z0-9_.-])/home/|/root/".into(),
            noop("Mexe na pasta pessoal"),
            noop("Pacotes se instalam em pastas do sistema. Veja o que se lê ou escreve na pasta pessoal.")),
        rule("autostart", Severity::Warning, BOTH, 0,
            r"\bcrontab\b|/etc/cron|\.config/autostart|/etc/xdg/autostart|\.(?:bashrc|zshrc|bash_profile|zprofile|profile)\b|/etc/profile\.d|\bLD_PRELOAD=".into(),
            noop("Configura algo para rodar sozinho"),
            noop("Tarefas agendadas, itens de inicialização e arquivos de início do terminal continuam rodando depois da instalação.")),
        rule("service", Severity::Warning, BOTH, 0,
            format!(r"{CMD}systemctl\s+(?:-\S+\s+)*(?:enable|start|restart|mask|unmask)\b"),
            noop("Liga ou inicia um serviço"),
            noop("Quem liga os serviços de um pacote deve ser você.")),
        rule("setuid", Severity::Warning, BOTH, 0,
            format!(r"{CMD}chmod\s+(?:-\S+\s+)*(?:[4267][0-7]{{3}}\b|[ugoa]*\+[rwxX]*s)|{CMD}setcap\s"),
            noop("Dá direitos elevados a um programa"),
            noop("Um bit setuid ou uma capacidade faz o programa agir com mais direitos do que quem o abre.")),
        rule("tls-off", Severity::Warning, BOTH, 0,
            r"--no-check-certificate|\bcurl\b[^#|;]*\s(?:-[a-zA-Z]*k[a-zA-Z]*|--insecure)(?:\s|$)|GIT_SSL_NO_VERIFY|sslVerify\s*=?\s*false|NODE_TLS_REJECT_UNAUTHORIZED".into(),
            noop("Desliga a conferência da identidade do servidor"),
            noop("Sem a conferência, qualquer um na rede pode trocar o arquivo baixado.")),
        rule("system-state", Severity::Warning, PKGBUILD, 0,
            format!(r"{CMD}(?:modprobe|insmod|iptables|nft|chattr|mount|sysctl|useradd|usermod|passwd|groupadd|pacman|systemd-run)\s"),
            noop("Muda o sistema durante a montagem"),
            noop("Uma montagem só cria arquivos dentro da própria pasta.")),
        rule("inline-script", Severity::Info, BOTH, 0,
            format!(r"{CMD}(?:python[0-9.]*|perl|ruby|node)\s+(?:-\S+\s+)*-[ce]\s"),
            noop("Roda um script embutido em outra linguagem"),
            noop("Leia o código embutido com o mesmo cuidado que o resto.")),
    ]
}

// ------------------------------------------------------------------------------------- regexes

struct Re(Regex, Cell<bool>);

impl Re {
    fn new(pattern: &str, flags: RegexCompileFlags) -> Re {
        let re = Regex::new(pattern, flags | RegexCompileFlags::OPTIMIZE, RegexMatchFlags::DEFAULT)
            .ok()
            .flatten()
            .unwrap_or_else(|| panic!("a pattern that compiles: {pattern}"));
        Re(re, Cell::new(false))
    }

    /// Byte positions of the first match from `start`; a failed match (the backtrack limit) is
    /// remembered in `failed` and counts as no match.
    fn find(&self, s: &str, start: usize, anchored: bool) -> Option<(usize, usize)> {
        let g = GString::from(s.replace('\0', " "));
        let flags = if anchored { RegexMatchFlags::ANCHORED } else { RegexMatchFlags::DEFAULT };
        match self.0.match_full(g.as_gstr(), start as i32, flags) {
            Ok(info) if info.matches() => info.fetch_pos(0).map(|(a, b)| (a as usize, b as usize)),
            Ok(_) => None,
            Err(_) => {
                self.1.set(true);
                None
            }
        }
    }

    fn is(&self, s: &str) -> bool {
        self.find(s, 0, false).is_some()
    }

    /// Every match: the whole and the groups, as text.
    fn all(&self, s: &str) -> Vec<Vec<String>> {
        let g = GString::from(s.replace('\0', " "));
        let mut out = Vec::new();
        if let Ok(info) = self.0.match_(g.as_gstr(), RegexMatchFlags::DEFAULT) {
            while info.matches() {
                out.push((0..info.match_count()).map(|i| info.fetch(i).map(|x| x.to_string()).unwrap_or_default()).collect());
                if info.next().is_err() {
                    self.1.set(true);
                    break;
                }
            }
        }
        out
    }

    fn replace(&self, s: &str, with: &str) -> String {
        let g = s.replace('\0', " ");
        match self.0.replace_literal(g.as_str(), 0, with, RegexMatchFlags::DEFAULT) {
            Ok(r) => r.to_string(),
            Err(_) => {
                self.1.set(true);
                g
            }
        }
    }

    fn failed(&self) -> bool {
        self.1.get()
    }
}

// ---------------------------------------------------------------------------- reading the text

/// Cuts an unquoted trailing comment. Quotes are tracked per line only.
fn strip_comment(line: &str) -> &str {
    let (mut single, mut dbl, mut prev_space) = (false, false, true);
    let mut chars = line.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' if !single => {
                chars.next();
            }
            '\'' if !dbl => single = !single,
            '"' if !single => dbl = !dbl,
            '#' if !single && !dbl && prev_space => return &line[..i],
            _ => {}
        }
        prev_space = c.is_whitespace();
    }
    line
}

struct Logical {
    line: u32,
    raw: String,
    code: String,
}

/// The lines, with backslash continuations joined like the shell does and comments cut.
fn logical_lines(text: &str) -> Vec<Logical> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let mut l = Logical { line: i as u32 + 1, raw: lines[i].to_string(), code: strip_comment(lines[i]).to_string() };
        while l.code.ends_with('\\') && i + 1 < lines.len() {
            l.code.pop();
            i += 1;
            l.code += strip_comment(lines[i]);
        }
        if !l.code.trim().is_empty() {
            out.push(l);
        }
        i += 1;
    }
    out
}

struct Entry {
    value: String,
    raw: String,
    line: u32,
    /// Assigned at the top of the file (not inside a function, where `depends+=` is ordinary).
    top: bool,
}

#[derive(Default)]
struct Parsed {
    arrays: HashMap<String, Vec<Entry>>,
    scalars: HashMap<String, String>,
    /// Lines that only hold array data (names of dependencies, checksums...).
    data_line: Vec<bool>,
}

/// `$name`, `${name}` and `${name:-fallback}` with the top-level values known; others stay.
fn expand(value: &str, p: &Parsed) -> String {
    let mut s = value.to_string();
    for _ in 0..8 {
        let mut out = String::new();
        let (mut rest, mut changed) = (s.as_str(), false);
        while let Some(at) = rest.find('$') {
            out.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let (name, len, fallback) = if let Some(inner) = after.strip_prefix('{') {
                match inner.find('}') {
                    Some(end) => {
                        let body = &inner[..end];
                        let n: String = body.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                        let tail = &body[n.len()..];
                        let fb = tail.strip_prefix(":-").or(tail.strip_prefix(":=")).or(tail.strip_prefix('-')).or(tail.strip_prefix('='));
                        (n, end + 2, fb.map(String::from))
                    }
                    None => (String::new(), 0, None),
                }
            } else {
                let n: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let l = n.len();
                (n, l, None)
            };
            let valid = !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit());
            let known = valid.then(|| p.scalars.get(&name).cloned().or_else(|| p.arrays.get(&name).and_then(|a| a.first()).map(|e| e.raw.clone()))).flatten();
            if let (true, Some(v)) = (valid, known.as_ref().or(fallback.as_ref())) {
                out.push_str(v);
                changed = true;
                rest = &after[len..];
            } else {
                out.push('$');
                rest = after;
            }
        }
        out.push_str(rest);
        s = out;
        if !changed {
            break;
        }
    }
    s
}

/// The arrays and plain assignments of a PKGBUILD, read as text (nothing is run).
fn parse(text: &str, res: &Res) -> Parsed {
    let mut p = Parsed { data_line: vec![false; text.matches('\n').count() + 3], ..Default::default() };
    let (mut counted, mut start_line) = (0usize, 1u32);
    for (from, name_end, name, top) in array_starts(text) {
        start_line += text[counted..from].matches('\n').count() as u32;
        counted = from;
        let at = |i: usize| text[i..].starts_with('`') || text[i..].starts_with("$(");
        let (mut line, mut token_line, mut in_token, mut has_code) = (start_line, start_line, false, false);
        let (mut token, mut quote): (String, Option<char>) = (String::new(), None);
        let mut entries: Vec<Entry> = Vec::new();
        let mut close = None;
        let mut iter = text[name_end..].char_indices();
        while let Some((i, c)) = iter.next() {
            let abs = name_end + i;
            if c == '\n' {
                line += 1;
            }
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                } else {
                    has_code |= q == '"' && at(abs);
                    token.push(c);
                }
            } else if c == '\'' || c == '"' {
                quote = Some(c);
                if !in_token {
                    (in_token, token_line) = (true, line);
                }
            } else if c == ')' {
                close = Some(abs);
                break;
            } else if c.is_whitespace() {
                if in_token {
                    entries.push(Entry { value: String::new(), raw: std::mem::take(&mut token), line: token_line, top });
                    in_token = false;
                }
            } else if c == '#' && !in_token {
                for (_, d) in iter.by_ref() {
                    if d == '\n' {
                        line += 1;
                        break;
                    }
                }
            } else {
                has_code |= at(abs);
                if !in_token {
                    (in_token, token_line) = (true, line);
                }
                token.push(c);
            }
        }
        if in_token {
            entries.push(Entry { value: String::new(), raw: token, line: token_line, top });
        }
        // `name=(); command` goes on with code behind the parenthesis
        if let Some(c) = close {
            let end = text[c..].find('\n').map_or(text.len(), |e| c + e);
            has_code |= !strip_comment(&text[c + 1..end]).trim().is_empty();
        }
        for n in start_line..=line {
            if !has_code && (n as usize) < p.data_line.len() {
                p.data_line[n as usize] = true;
            }
        }
        p.arrays.entry(name).or_default().extend(entries);
    }
    for g in res.scalar.all(text) {
        let mut v = strip_comment(&g[2]).trim().to_string();
        if v.len() >= 2 && (v.starts_with('"') || v.starts_with('\'')) && v.ends_with(v.chars().next().unwrap()) {
            v = v[1..v.len() - 1].to_string();
        }
        p.scalars.insert(g[1].clone(), v);
    }
    let names: Vec<String> = p.arrays.keys().cloned().collect();
    for n in names {
        let values: Vec<String> = p.arrays[&n].iter().map(|e| expand(&e.raw, &p)).collect();
        for (e, v) in p.arrays.get_mut(&n).unwrap().iter_mut().zip(values) {
            e.value = v;
        }
    }
    p
}

/// `(start of line, end of "name=(", name)` of every array assignment.
fn array_starts(text: &str) -> Vec<(usize, usize, String, bool)> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start_matches([' ', '\t']);
        let name: String = t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let after = &t[name.len()..];
        if !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) {
            let after = after.strip_prefix('+').unwrap_or(after);
            if after.starts_with("=(") {
                let end = at + (line.len() - after.len()) + 2;
                out.push((at, end, name, !line.starts_with([' ', '\t'])));
            }
        }
        at += line.len();
    }
    out
}

struct Res {
    scalar: Re,
    function_start: Re,
    plain_array: Re,
    home_assigned: Re,
    home_variable: Re,
    build_path: Re,
    assign_name: Re,
    redirect: Re,
    write: Re,
    blob: Re,
    runs: HashMap<String, Re>,
}

impl Res {
    fn new() -> Res {
        let m = RegexCompileFlags::MULTILINE;
        let n = RegexCompileFlags::DEFAULT;
        Res {
            scalar: Re::new(r"^[ \t]*([A-Za-z_][A-Za-z0-9_]*)=(?!\()(.*)$", m),
            function_start: Re::new(r"^\s*(?:function\s+)?([A-Za-z_][A-Za-z0-9_.+-]*)\s*\(\s*\)", n),
            plain_array: Re::new(r"^\s*(?:local\s+)?[A-Za-z_][A-Za-z0-9_]*\+?=\([^$`()]*\)?\s*$", n),
            home_assigned: Re::new(r"\b(?:HOME|[A-Z_]+_HOME|GOPATH)=", n),
            home_variable: Re::new(r"\$HOME\b|\$\{HOME\}", n),
            build_path: Re::new(r#"["']?\$\{?(pkgdir|srcdir|startdir|_?builddir)\}?(?:[^\s;|&)$`]|\$(?!\())*"#, n),
            assign_name: Re::new(r"\s*(?:(?:export|local|declare(?:\s+-\S+)*|readonly)\s+)?[A-Za-z_][A-Za-z0-9_]*(?:\[[^\]]*\])?\+?=", n),
            redirect: Re::new(r#">{1,2}\s*["']?/(usr|etc|opt|var|boot|root|srv|bin|sbin|lib|lib64)/"#, n),
            write: Re::new(&format!(r#"{CMD}(install|cp|mv|mkdir|ln|rm|tee|touch|chown|chmod|rmdir)\s[^#;|&]*?\s["']?/(usr|etc|opt|var|boot|root|srv|bin|sbin|lib|lib64)\b"#), n),
            blob: Re::new(r"[A-Za-z0-9+/]{160,}={0,2}", n),
            runs: HashMap::new(),
        }
    }
}

/// Whether the line consists of variable assignments only, with no command behind them.
fn only_assigns(code: &str, res: &Res) -> bool {
    let (mut i, mut any) = (0, false);
    loop {
        let Some((_, end)) = res.assign_name.find(code, i, true) else {
            return any && code[i..].trim().is_empty();
        };
        any = true;
        i = end;
        let (mut depth, mut quote) = (0i32, None::<char>);
        let mut chars = code[i..].char_indices();
        let mut stop = code.len();
        while let Some((k, c)) = chars.next() {
            if let Some(q) = quote {
                if c == '\\' && q == '"' {
                    chars.next();
                } else if c == q {
                    quote = None;
                }
            } else if c == '\'' || c == '"' {
                quote = Some(c);
            } else if c == '\\' {
                chars.next();
            } else if c == '(' {
                depth += 1;
            } else if c == ')' && depth > 0 {
                depth -= 1;
            } else if depth == 0 && (c.is_whitespace() || ";|&<>)".contains(c)) {
                stop = i + k;
                break;
            }
        }
        i = stop;
        // a value still open goes on in the next line
        if quote.is_some() || depth > 0 {
            return true;
        }
    }
}

fn writes_outside_package(masked: &str, res: &Res) -> bool {
    if res.redirect.is(masked) {
        return true;
    }
    let Some((start, _)) = res.write.find(masked, 0, false) else { return false };
    // copying or linking from the system into the package is ordinary packaging
    let word = masked[start..].trim_start_matches(|c: char| !c.is_ascii_alphabetic());
    let cmd: String = word.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if ["install", "cp", "ln", "mv"].contains(&cmd.as_str()) {
        let end = masked[start..].find([';', '|', '&']).map_or(masked.len(), |e| start + e);
        return !masked[start..end].trim_end().ends_with("PKGPATH");
    }
    true
}

fn has_encoded_blob(code: &str, res: &Res) -> bool {
    res.blob.all(code).iter().any(|g| {
        let t = &g[0];
        !t.chars().all(|c| c.is_ascii_hexdigit()) && t.matches('/').count() < t.len() / 12
    })
}

// ------------------------------------------------------------------------------ the findings

struct Report {
    out: Vec<Finding>,
    counts: HashMap<(String, &'static str), usize>,
}

impl Report {
    fn add(&mut self, id: &'static str, severity: Severity, file: &str, line: u32, title: String, detail: String, excerpt: &str) {
        let n = self.counts.entry((file.to_string(), id)).or_insert(0);
        *n += 1;
        if *n <= MAX_PER_RULE {
            let excerpt = visible(excerpt.trim());
            let excerpt = if excerpt.chars().count() > MAX_EXCERPT {
                excerpt.chars().take(MAX_EXCERPT - 1).collect::<String>() + "…"
            } else {
                excerpt
            };
            self.out.push(Finding { id, severity, file: file.to_string(), line, title, detail, excerpt });
        }
    }
}

struct Scanner {
    rules: Vec<(Rule, Re)>,
    res: Res,
}

impl Scanner {
    fn line_rules(&self, code: &str, raw: &str, line: u32, file: &str, scope: u8, only_danger: bool, r: &mut Report) {
        let mut taken = 0u8;
        for (rule, re) in &self.rules {
            if rule.scope & scope == 0 || rule.group & taken != 0 && rule.group != 0 || only_danger && rule.severity != Severity::Danger {
                continue;
            }
            if re.is(code) {
                taken |= rule.group;
                r.add(rule.id, rule.severity, file, line, gettext(rule.title), gettext(rule.detail), raw);
            }
        }
        if !only_danger && has_encoded_blob(code, &self.res) {
            r.add("encoded-blob", Severity::Warning, file, line,
                gettext("Tem um bloco longo de dados codificados"),
                gettext("Blocos codificados podem esconder um programa. Veja no que são decodificados."), raw);
        }
    }

    fn pkgbuild_lines(&self, text: &str, p: &Parsed, r: &mut Report) {
        let res = &self.res;
        let (mut in_function, mut depth) = (false, 0i32);
        for l in logical_lines(text) {
            let starts = !in_function && res.function_start.is(&l.code);
            if starts {
                (in_function, depth) = (true, 0);
            }
            let in_body = in_function && !starts;
            if in_function {
                depth += l.code.matches('{').count() as i32 - l.code.matches('}').count() as i32;
                in_function = depth > 0 || !l.code.contains('}');
            }
            if p.data_line.get(l.line as usize).copied().unwrap_or(false) || res.plain_array.is(&l.code) {
                continue;
            }
            let substitution = l.code.contains("$(") || l.code.contains('`');
            if !in_body && !starts {
                // outside functions only lines that execute something: descriptions and options would match
                if !substitution && only_assigns(&l.code, res) {
                    continue;
                }
                if substitution {
                    r.add("top-level-command", Severity::Info, "PKGBUILD", l.line,
                        gettext("Roda um comando assim que o PKGBUILD é lido"),
                        gettext("Código fora das funções de montagem roda ao gerar as informações do pacote, antes de qualquer montagem."), &l.raw);
                }
            }
            let mut masked = res.build_path.replace(&l.code, " PKGPATH ");
            if res.home_assigned.is(&masked) {
                // sending HOME or a tool's home into the build folder is the careful thing to do
                masked = res.home_variable.replace(&masked, "PKGPATH");
            }
            self.line_rules(&masked, &l.raw, l.line, "PKGBUILD", PKGBUILD, false, r);
            if writes_outside_package(&masked, res) {
                r.add("system-write", Severity::Warning, "PKGBUILD", l.line,
                    gettext("Escreve fora da pasta do pacote"),
                    gettext("Uma montagem só cria arquivos em $pkgdir e $srcdir. Esta linha mexe direto no sistema em uso."), &l.raw);
            }
        }
    }
}

// ----------------------------------------------------------------------------------- sources

const STRONG: [&str; 5] = ["sha224", "sha256", "sha384", "sha512", "b2"];
const WEAK: [&str; 3] = ["md5", "sha1", "ck"];
const SCRIPT_EXT: [&str; 11] = [".install", ".sh", ".bash", ".hook", ".service", ".timer", ".path", ".socket", ".py", ".desktop", ".rules"];
const THROWAWAY: [&str; 36] = [
    "bit.ly", "tinyurl.com", "t.co", "is.gd", "goo.gl", "cutt.ly", "rb.gy", "shorturl.at", "pastebin.com", "paste.rs", "paste.ee",
    "dpaste.com", "dpaste.org", "hastebin.com", "termbin.com", "ix.io", "rentry.co", "0x0.st", "transfer.sh", "temp.sh", "file.io",
    "catbox.moe", "anonfiles.com", "gofile.io", "cdn.discordapp.com", "media.discordapp.net", "ngrok.io", "ngrok-free.app",
    "trycloudflare.com", "serveo.net", "gist.githubusercontent.com", "mega.nz", "mediafire.com", "dropbox.com",
    "dropboxusercontent.com", "drive.google.com",
];

fn throwaway(host: &str) -> bool {
    host.ends_with(".onion") || THROWAWAY.iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|p| p.ends_with('.')))
}

/// Splits `name::address`; the name is empty for a source that is not renamed.
fn split_rename(spec: &str) -> (&str, &str) {
    match (spec.find("::"), spec.find("://")) {
        (Some(r), s) if r > 0 && s.is_none_or(|s| r < s) => (&spec[..r], &spec[r + 2..]),
        _ => ("", spec),
    }
}

/// The name under which makepkg stores a source.
fn local_name(spec: &str) -> String {
    let (name, address) = split_rename(spec);
    if !name.is_empty() {
        return name.to_string();
    }
    let vcs = ["git+", "svn+", "hg+", "bzr+", "fossil+", "git://"].iter().any(|p| address.starts_with(p));
    let mut a = address;
    if vcs {
        a = a.split(['?', '#']).next().unwrap_or(a).trim_end_matches('/');
    }
    a.rsplit('/').next().unwrap_or(a).to_string()
}

fn unpacked(local: &str) -> Option<&str> {
    [".gz", ".bz2", ".xz", ".lrz", ".lzo", ".Z", ".zst", ".lz4", ".lz"].iter().find_map(|e| local.strip_suffix(e))
}

fn signature_base(local: &str) -> Option<&str> {
    [".sig", ".sign", ".asc"].iter().find_map(|e| local.strip_suffix(e))
}

fn runs_file(script: &str, name: &str, res: &mut Res) -> bool {
    let text = script.replace("\\\n", "");
    let esc = Regex::escape_string(name).to_string();
    let re = res.runs.entry(name.to_string()).or_insert_with(|| {
        Re::new(
            &format!(
                r#"(?:^|[\s;|&(!])(?:(?:ba|z|da|k|fi)?sh|python[0-9.]*|perl|ruby|node|lua|php|source|\.|exec|eval|chmod\s+\S*x\S*)\s[^\n;|&]*?(?<![A-Za-z0-9@._+-]){esc}(?![A-Za-z0-9@._+-])|(?:^|[\s;|&("'])\./{esc}(?![A-Za-z0-9@._+-])"#
            ),
            RegexCompileFlags::MULTILINE,
        )
    });
    re.is(&text)
}

fn scan_sources(recipe: &Recipe, text: &str, res: &mut Res, r: &mut Report, scan: &mut Scan) -> Vec<String> {
    let info = &recipe.srcinfo;
    let has_keys = !info.validpgpkeys.is_empty();
    let vcs_name = ["-git", "-svn", "-hg", "-bzr", "-cvs", "-fossil", "-darcs", "-nightly"]
        .iter()
        .any(|s| info.packages.first().is_some_and(|p| p.name.ends_with(s)));
    let mut arches: Vec<Option<&str>> = vec![None];
    arches.extend(info.sources.iter().filter_map(|s| s.arch.as_deref()).map(Some));
    arches.dedup();
    let mut local_scripts = Vec::new();
    for arch in arches {
        let mine: Vec<&Source> = info.sources.iter().filter(|s| s.arch.as_deref() == arch).collect();
        // what one architecture really gets: the common sources plus its own
        let stored: Vec<String> = info.sources.iter().filter(|s| s.arch.is_none() || s.arch.as_deref() == arch).map(|s| local_name(&s.spec)).collect();
        let is_stored = |n: &str| stored.iter().any(|s| s == n);
        for s in mine {
            let local = local_name(&s.spec);
            let (_, spec) = split_rename(&s.spec);
            let vcs_prefix = ["git+", "svn+", "hg+", "bzr+", "fossil+"].iter().find(|p| spec.starts_with(*p));
            let vcs = vcs_prefix.is_some() || spec.starts_with("git://");
            let address = &spec[vcs_prefix.map_or(0, |p| p.len())..];
            if !address.contains("://") {
                if !local.is_empty() && !local_scripts.contains(&address.to_string()) {
                    local_scripts.push(address.to_string());
                }
                continue;
            }
            let host = glib::Uri::parse(address, glib::UriFlags::NONE).ok().and_then(|u| u.host()).map(|h| h.to_lowercase());
            match &host {
                Some(h) if !h.is_empty() => {
                    if !scan.hosts.contains(h) {
                        scan.hosts.push(h.clone());
                    }
                    let literal = h.trim_matches(['[', ']']).parse::<IpAddr>().is_ok();
                    if literal {
                        r.add("ip-host", Severity::Warning, "PKGBUILD", 0, gettext("Baixa de um endereço IP puro"),
                            gettext("Projetos de verdade publicam os arquivos sob um nome. {} não leva a ninguém.").replacen("{}", h, 1), &s.spec);
                    } else if throwaway(h) {
                        r.add("throwaway-host", Severity::Warning, "PKGBUILD", 0,
                            gettext("Baixa de um serviço de compartilhar arquivos, colar texto ou encurtar links"),
                            gettext("Qualquer pessoa pode enviar arquivos a {} sem se identificar e trocá-los depois.").replacen("{}", h, 1), &s.spec);
                    }
                }
                _ => r.add("dynamic-source", Severity::Info, "PKGBUILD", 0, gettext("O endereço de download não se lê"),
                    gettext("Descubra de onde esta fonte vem de verdade."), &s.spec),
            }
            if vcs {
                let pinned = ["#commit=", "#tag=", "#revision="].iter().any(|p| address.contains(p));
                if !pinned && !vcs_name {
                    r.add("vcs-source", Severity::Warning, "PKGBUILD", 0, gettext("Monta o que estiver no repositório naquele momento"),
                        gettext("A fonte não está fixada num commit ou tag, então o código pode ser outro que o mantenedor testou."), &s.spec);
                } else {
                    r.add("vcs-source", Severity::Info, "PKGBUILD", 0, gettext("O código vem de um repositório e não faz parte desta revisão"),
                        gettext("O que se revê é a receita; o código do projeto é baixado na hora da montagem."), &s.spec);
                }
                continue;
            }
            // a detached signature needs no sum of its own, and what it signs is checked against the keys
            if signature_base(&local).is_some_and(|b| is_stored(b) || stored.iter().any(|o| unpacked(o) == Some(b))) {
                continue;
            }
            let signed = [Some(local.as_str()), unpacked(&local)].into_iter().flatten().any(|b| [".sig", ".sign", ".asc"].iter().any(|e| is_stored(&format!("{b}{e}"))));
            let good = |algos: &[&str]| s.sums.iter().any(|(a, v)| algos.contains(&a.as_str()) && v != "SKIP");
            let (verified, weak) = (good(&STRONG) || (signed && has_keys), good(&WEAK));
            let plain = address.starts_with("http://") || address.starts_with("ftp://");
            if !verified && !weak {
                r.add("no-checksum", Severity::Warning, "PKGBUILD", 0, gettext("Download sem conferência"),
                    if plain { gettext("Este arquivo não tem soma e vem sem criptografia: qualquer um na rede pode trocá-lo.") }
                    else { gettext("Este arquivo não tem soma (SKIP): o que o servidor mandar é aceito.") }, &s.spec);
            } else if !verified {
                r.add("weak-checksum", Severity::Info, "PKGBUILD", 0, gettext("Download conferido só com uma soma antiga"),
                    gettext("MD5 e SHA-1 podem ser forjados. As receitas atuais usam SHA-256 ou BLAKE2."), &s.spec);
            }
        }
    }
    // install scriptlets first, then the local sources that run
    let mut runs: Vec<String> = Vec::new();
    for i in info.installs() {
        if recipe.file(i).is_some() && !runs.contains(&i.to_string()) {
            runs.push(i.to_string());
        }
    }
    for n in local_scripts {
        let shebang = recipe.file(&n).is_some_and(|f| f.data.starts_with(b"#!"));
        if !runs.contains(&n) && recipe.file(&n).is_some() && (SCRIPT_EXT.iter().any(|e| n.ends_with(e)) || shebang || runs_file(text, &n, res)) {
            runs.push(n);
        }
    }
    runs
}

// ------------------------------------------------------------------------------ the whole scan

fn is_text(f: &File) -> bool {
    !f.data.contains(&0) && std::str::from_utf8(&f.data).is_ok()
}

/// Scans the recipe: every file, the sources the `.SRCINFO` lists, and what the PKGBUILD says.
pub fn scan(recipe: &Recipe) -> Scan {
    let mut res = Res::new();
    let pkgbuild_text = recipe.file("PKGBUILD").map(|f| f.text().into_owned()).unwrap_or_default();
    let mut scan = Scan::default();
    let parsed = parse(&pkgbuild_text, &res);
    let mut report = Report { out: Vec::new(), counts: HashMap::new() };
    scan.runs = scan_sources(recipe, &pkgbuild_text, &mut res, &mut report, &mut scan);
    mismatches(recipe, &parsed, &mut report);
    let scanner = Scanner { rules: rules().into_iter().map(|r| { let re = Re::new(&r.pattern, RegexCompileFlags::DEFAULT); (r, re) }).collect(), res };
    scanner.pkgbuild_lines(&pkgbuild_text, &parsed, &mut report);
    for name in &scan.runs.clone() {
        if recipe.file(name).is_some() && recipe.srcinfo.installs().contains(&name.as_str()) {
            report.add("install-script", Severity::Warning, name, 0, gettext("Roda como administrador na instalação"),
                gettext("O script de instalação roda com direitos de administrador quando o pacote é instalado, atualizado ou removido. Leia-o inteiro."), "");
        }
    }
    for f in &recipe.files {
        let is_script = scan.runs.contains(&f.name);
        let always_text = f.name == "PKGBUILD" || f.name == ".SRCINFO" || is_script || SCRIPT_EXT.iter().any(|e| f.name.ends_with(e)) || f.name.ends_with(".patch");
        if !is_text(f) && !always_text {
            let elf = f.data.starts_with(b"\x7fELF");
            report.add("binary-file", if elf { Severity::Warning } else { Severity::Info }, &f.name, 0,
                if elf { gettext("É um programa já compilado") } else { gettext("O arquivo não é texto") },
                if elf { gettext("Um programa pronto não pode ser lido nesta revisão: confie só se confiar em quem o fez.") } else { gettext("Não há o que ler neste arquivo (imagens e dados costumam ser assim).") }, "");
            continue;
        }
        let text = f.text();
        if std::str::from_utf8(&f.data).is_err() {
            report.add("not-utf8", Severity::Danger, &f.name, 0, gettext("O texto tem bytes que não são UTF-8 válido"),
                gettext("O que aparece na tela pode não ser o que o programa lê."), "");
        }
        tricks(&f.name, &text, &mut report);
        if f.name == "PKGBUILD" || f.name == ".SRCINFO" {
            continue;
        }
        for l in logical_lines(&text) {
            scanner.line_rules(&l.code, &l.raw, l.line, &f.name, SCRIPT, !is_script, &mut report);
        }
    }
    let failed = scanner.rules.iter().any(|(_, re)| re.failed()) || scanner.res.blob.failed() || scanner.res.write.failed();
    if failed {
        report.add("scan-failed", Severity::Warning, "", 0, gettext("A leitura automática não conseguiu ler tudo"),
            gettext("Alguma linha é complicada demais para a leitura automática. Leia a receita inteira com cuidado."), "");
    }
    scan.findings = report.out;
    sort(&mut scan.findings);
    scan
}

/// A `.desktop` line `Name[xx]=`, `GenericName[xx]=`, `Comment[xx]=` or `Keywords[xx]=`: human text.
fn translated_desktop_key(file: &str, line: &str) -> bool {
    let Some((key, _)) = line.split_once('=') else { return false };
    let Some((name, locale)) = key.split_once('[') else { return false };
    file.ends_with(".desktop") && ["Name", "GenericName", "Comment", "Keywords"].contains(&name) && locale.ends_with(']')
}

/// U+200C and U+200D that follow a letter or sign of a script (Malayalam, Telugu, Persian, emoji...):
/// those scripts need them. Used only inside translated `.desktop` keys; after ASCII, a space or at the
/// start of the text they stay a trick.
fn joiner_after_script(chars: &[char], i: usize, c: char) -> bool {
    let joiner = |c: char| matches!(c, '\u{200C}' | '\u{200D}');
    // a joiner may follow another (Malayalam writes ZWJ then ZWNJ); that one is judged by what it follows
    let mut j = i;
    while j > 0 && joiner(chars[j - 1]) {
        j -= 1;
    }
    joiner(c) && j > 0 && !chars[j - 1].is_ascii() && !chars[j - 1].is_whitespace() && trick(chars[j - 1]).is_none()
}

/// The text tricks of `marks`, each one a finding of the gravest kind, in every file.
fn tricks(file: &str, text: &str, r: &mut Report) {
    for (n, line) in text.split('\n').enumerate() {
        let mut seen: Vec<Trick> = Vec::new();
        let chars: Vec<char> = line.chars().collect();
        let translated = translated_desktop_key(file, line);
        for t in chars.iter().enumerate().filter(|(i, c)| !(translated && joiner_after_script(&chars, *i, **c))).filter_map(|(_, c)| trick(*c)) {
            if !seen.contains(&t) {
                seen.push(t);
            }
        }
        for t in seen {
            let (id, title, detail) = match t {
                Trick::Direction => ("trick-direction", gettext("Tem um caractere que muda a direção do texto"),
                    gettext("O texto pode parecer uma coisa na tela e ser outra para o computador. É assim que se esconde código à vista.")),
                Trick::Invisible => ("trick-invisible", gettext("Tem um caractere invisível"),
                    gettext("Há algo escrito aqui que não aparece. Receitas honestas não precisam disso.")),
                Trick::CarriageReturn => ("trick-cr", gettext("Tem um retorno de carro (\\r)"),
                    gettext("Ele pode fazer a linha parecer outra, apagando o que foi escrito antes dele na mesma linha.")),
                Trick::Nul => ("trick-nul", gettext("Tem um byte nulo"),
                    gettext("Um byte nulo corta o texto para alguns programas e não para outros: o que se lê não é o que roda.")),
                Trick::Escape => ("trick-esc", gettext("Tem um caractere de escape (ESC)"),
                    gettext("Sequências de escape pintam ou apagam o que está na tela: podem esconder o que o texto diz.")),
                Trick::Control => ("trick-control", gettext("Tem um caractere de controle"),
                    gettext("Caracteres de controle não têm lugar numa receita e podem alterar o que aparece na tela.")),
            };
            r.add(id, Severity::Danger, file, n as u32 + 1, title, detail, line);
        }
    }
}

/// What the `.SRCINFO` (which the AUR's page shows) says differently from the PKGBUILD's plain
/// assignments (which makepkg follows).
fn mismatches(recipe: &Recipe, p: &Parsed, r: &mut Report) {
    let info = &recipe.srcinfo;
    let plain = |v: &str| !v.contains(['$', '{', '`']);
    for (name, entries) in &p.arrays {
        let key = name.split_once('_').map_or(name.as_str(), |(k, _)| k);
        let arch = name.split_once('_').map(|(_, a)| a);
        if key != "source" {
            continue;
        }
        for e in entries.iter().filter(|e| e.top) {
            let listed = info.sources.iter().any(|s| s.spec == e.value && s.arch.as_deref() == arch);
            if plain(&e.value) && !listed {
                r.add("srcinfo-mismatch", Severity::Warning, "PKGBUILD", e.line, gettext("O PKGBUILD baixa algo que o .SRCINFO não lista"),
                    gettext("O AUR mostra as fontes do .SRCINFO, mas o makepkg baixa as do PKGBUILD."), &e.raw);
            }
        }
    }
    for s in &info.sources {
        let key = s.arch.as_ref().map_or("source".to_string(), |a| format!("source_{a}"));
        let known = p.arrays.get(&key).is_some_and(|es| es.iter().any(|e| e.value == s.spec || !plain(&e.value)));
        if !known && p.arrays.contains_key(&key) {
            r.add("srcinfo-mismatch", Severity::Warning, "PKGBUILD", 0, gettext("O .SRCINFO lista uma fonte que o PKGBUILD não tem"),
                gettext("O AUR mostra as fontes do .SRCINFO, mas o makepkg baixa as do PKGBUILD."), &s.spec);
        }
    }
    let (pkgver, pkgrel) = (p.scalars.get("pkgver").map(|v| expand(v, p)), p.scalars.get("pkgrel").map(|v| expand(v, p)));
    let version = info.version.rsplit_once(':').map_or(info.version.as_str(), |(_, v)| v);
    if let (Some(v), Some(rel)) = (pkgver, pkgrel)
        && plain(&v)
        && plain(&rel)
        && format!("{v}-{rel}") != version
        && !p.arrays.contains_key("pkgver()")
    {
        r.add("srcinfo-mismatch", Severity::Warning, "PKGBUILD", 0, gettext("A versão do PKGBUILD não é a do .SRCINFO"),
            gettext("O AUR mostra a versão do .SRCINFO, mas o makepkg segue o PKGBUILD."), &format!("{v}-{rel}"));
    }
    for (key, listed) in [("depends", info.packages.iter().flat_map(|q| q.depends.iter()).collect::<Vec<_>>()), ("makedepends", info.makedepends.iter().collect())] {
        for e in p.arrays.get(key).into_iter().flatten().filter(|e| e.top) {
            if plain(&e.value) && !listed.iter().any(|d| **d == e.value) {
                r.add("srcinfo-mismatch", Severity::Warning, "PKGBUILD", e.line, gettext("O PKGBUILD pede uma dependência que o .SRCINFO não lista"),
                    gettext("O AUR mostra as dependências do .SRCINFO, mas o makepkg segue o PKGBUILD."), &e.raw);
            }
        }
    }
}

fn sort(findings: &mut [Finding]) {
    findings.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.file.cmp(&b.file)).then(a.line.cmp(&b.line)));
}
