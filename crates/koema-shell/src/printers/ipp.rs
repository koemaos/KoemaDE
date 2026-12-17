//! A minimal IPP/1.1 codec and the HTTP/1.1 POST that carries it over CUPS' local socket. Written
//! by hand: the wire format is a few dozen lines and no IPP crate is in the tree.
//! Only what the Impressoras page asks is covered: the attribute values are integers, booleans
//! and strings; anything else is kept as raw bytes.

use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};

/// The most bytes read of an answer: it comes from outside.
const MAX_ANSWER: u64 = 4 << 20;
/// The whole call, connect to last byte.
const TIMEOUT: Duration = Duration::from_secs(10);

pub const GROUP_OPERATION: u8 = 0x01;
pub const GROUP_JOB: u8 = 0x02;
pub const GROUP_END: u8 = 0x03;
pub const GROUP_PRINTER: u8 = 0x04;

pub const TAG_INTEGER: u8 = 0x21;
pub const TAG_BOOLEAN: u8 = 0x22;
pub const TAG_ENUM: u8 = 0x23;
pub const TAG_TEXT_LANGUAGE: u8 = 0x35;
pub const TAG_NAME_LANGUAGE: u8 = 0x36;
pub const TAG_TEXT: u8 = 0x41;
pub const TAG_NAME: u8 = 0x42;
pub const TAG_KEYWORD: u8 = 0x44;
pub const TAG_URI: u8 = 0x45;
pub const TAG_CHARSET: u8 = 0x47;
pub const TAG_LANGUAGE: u8 = 0x48;
pub const TAG_MIME: u8 = 0x49;

pub const OP_PRINT_JOB: u16 = 0x0002;
pub const OP_CANCEL_JOB: u16 = 0x0008;
pub const OP_GET_JOB_ATTRIBUTES: u16 = 0x0009;
pub const OP_GET_JOBS: u16 = 0x000a;
pub const OP_GET_PRINTERS: u16 = 0x4002;
pub const OP_GET_DEFAULT: u16 = 0x4001;
pub const OP_ADD_MODIFY_PRINTER: u16 = 0x4003;
pub const OP_DELETE_PRINTER: u16 = 0x4004;

/// One value of an attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i32),
    Bool(bool),
    Str(String),
    /// A kind this client does not read (collections, dates, ranges).
    Raw(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub values: Vec<Value>,
}

/// The attributes between two group tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub tag: u8,
    pub attributes: Vec<Attribute>,
}

/// A request or an answer: `code` is the operation of a request and the status of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub code: u16,
    pub request_id: u32,
    pub groups: Vec<Group>,
}

impl Message {
    pub fn find(&self, group: u8, name: &str) -> Option<&Attribute> {
        (self.groups.iter().filter(|g| g.tag == group))
            .flat_map(|g| &g.attributes)
            .find(|a| a.name == name)
    }
}

impl Attribute {
    pub fn str(&self) -> Option<&str> {
        match self.values.first() {
            Some(Value::Str(text)) => Some(text),
            _ => None,
        }
    }
    pub fn int(&self) -> Option<i32> {
        match self.values.first() {
            Some(Value::Int(n)) => Some(*n),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match self.values.first() {
            Some(Value::Bool(b)) => Some(*b),
            _ => None,
        }
    }
    pub fn strs(&self) -> Vec<&str> {
        (self.values.iter())
            .filter_map(|v| match v {
                Value::Str(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}

/// Builds a request: the two attributes every one starts with, then what the caller adds.
pub struct Request {
    bytes: Vec<u8>,
    /// A name or value that does not fit the 16 bits IPP gives it: [`Request::finish`] refuses.
    too_long: bool,
}

impl Request {
    pub fn new(operation: u16, request_id: u32) -> Self {
        let mut bytes = vec![1, 1];
        bytes.extend(operation.to_be_bytes());
        bytes.extend(request_id.to_be_bytes());
        let mut request = Request {
            bytes,
            too_long: false,
        };
        request.group(GROUP_OPERATION);
        request.string(TAG_CHARSET, "attributes-charset", "utf-8");
        request.string(TAG_LANGUAGE, "attributes-natural-language", "en");
        request
    }
    pub fn group(&mut self, tag: u8) -> &mut Self {
        self.bytes.push(tag);
        self
    }
    fn attribute(&mut self, tag: u8, name: &str, value: &[u8]) -> &mut Self {
        let (Ok(name_len), Ok(value_len)) = (u16::try_from(name.len()), u16::try_from(value.len())) else {
            self.too_long = true;
            return self;
        };
        self.bytes.push(tag);
        self.bytes.extend(name_len.to_be_bytes());
        self.bytes.extend(name.as_bytes());
        self.bytes.extend(value_len.to_be_bytes());
        self.bytes.extend(value);
        self
    }
    pub fn string(&mut self, tag: u8, name: &str, value: &str) -> &mut Self {
        self.attribute(tag, name, value.as_bytes())
    }
    /// A list of keywords: the name only on the first.
    pub fn keywords(&mut self, name: &str, values: &[&str]) -> &mut Self {
        for (i, value) in values.iter().enumerate() {
            self.attribute(TAG_KEYWORD, if i == 0 { name } else { "" }, value.as_bytes());
        }
        self
    }
    pub fn int(&mut self, tag: u8, name: &str, value: i32) -> &mut Self {
        self.attribute(tag, name, &value.to_be_bytes())
    }
    pub fn bool(&mut self, name: &str, value: bool) -> &mut Self {
        self.attribute(TAG_BOOLEAN, name, &[value as u8])
    }
    /// The finished message; `document` follows the end tag (Print-Job).
    pub fn finish(mut self, document: &[u8]) -> Result<Vec<u8>, String> {
        if self.too_long {
            return Err("a value is longer than IPP allows".to_owned());
        }
        self.bytes.push(GROUP_END);
        self.bytes.extend(document);
        Ok(self.bytes)
    }
}

fn take<'a>(bytes: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8], String> {
    let end = at.checked_add(n).filter(|end| *end <= bytes.len());
    let end = end.ok_or("answer cut short")?;
    let slice = &bytes[*at..end];
    *at = end;
    Ok(slice)
}

/// The text of a `textWithLanguage` or `nameWithLanguage` value: two bytes for the language's
/// length, the language, two bytes for the text's length, the text.
fn language_text(value: &[u8]) -> Option<std::borrow::Cow<'_, str>> {
    let mut at = 0;
    let language = take(value, &mut at, 2).ok()?;
    take(
        value,
        &mut at,
        u16::from_be_bytes([language[0], language[1]]).into(),
    )
    .ok()?;
    let text = take(value, &mut at, 2).ok()?;
    let text = take(value, &mut at, u16::from_be_bytes([text[0], text[1]]).into()).ok()?;
    Some(String::from_utf8_lossy(text))
}

/// Reads a message; what follows its end tag (a document) is returned with it.
pub fn decode(bytes: &[u8]) -> Result<(Message, &[u8]), String> {
    let mut at = 0;
    let head = take(bytes, &mut at, 8)?;
    let mut message = Message {
        code: u16::from_be_bytes([head[2], head[3]]),
        request_id: u32::from_be_bytes([head[4], head[5], head[6], head[7]]),
        groups: Vec::new(),
    };
    loop {
        let tag = take(bytes, &mut at, 1)?[0];
        match tag {
            GROUP_END => return Ok((message, &bytes[at..])),
            0x00..=0x05 => message.groups.push(Group {
                tag,
                attributes: Vec::new(),
            }),
            _ => {
                let n = take(bytes, &mut at, 2)?;
                let name = take(bytes, &mut at, u16::from_be_bytes([n[0], n[1]]) as usize)?;
                let n = take(bytes, &mut at, 2)?;
                let value = take(bytes, &mut at, u16::from_be_bytes([n[0], n[1]]) as usize)?;
                let value = match (tag, value.len()) {
                    (TAG_INTEGER | TAG_ENUM, 4) => Value::Int(i32::from_be_bytes(value.try_into().unwrap())),
                    (TAG_BOOLEAN, 1) => Value::Bool(value[0] != 0),
                    (0x40..=0x4f, _) => Value::Str(String::from_utf8_lossy(value).into_owned()),
                    // a text or a name with its language: the language, then the text
                    (TAG_TEXT_LANGUAGE | TAG_NAME_LANGUAGE, _) => language_text(value).map_or_else(
                        || Value::Raw(value.to_vec()),
                        |text| Value::Str(text.into_owned()),
                    ),
                    _ => Value::Raw(value.to_vec()),
                };
                let group = message.groups.last_mut().ok_or("attribute before any group")?;
                if name.is_empty() {
                    // one more value of the attribute before it
                    if let Some(last) = group.attributes.last_mut() {
                        last.values.push(value);
                    }
                } else {
                    group.attributes.push(Attribute {
                        name: String::from_utf8_lossy(name).into_owned(),
                        values: vec![value],
                    });
                }
            }
        }
    }
}

/// Why a call did not return an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing listens on the socket: CUPS is not running.
    Absent,
    /// HTTP 401 or 403: the call needs an administrator.
    Unauthorized,
    /// HTTP or transport trouble, or an answer that is not IPP.
    Broken(String),
}

/// POSTs `body` to `path` on the unix socket and returns the IPP bytes of the answer. `user` is who
/// speaks: CUPS (`PeerCred on`, Arch's default) takes the caller's name from the socket's peer when
/// the request says it with `Authorization: PeerCred <name>` (as `libcups` does), and so lets a user
/// of its `SystemGroup` administer with no password; without the header every administration is a 401.
pub fn post(socket: &Path, path: &str, body: &[u8], user: &str) -> Result<Vec<u8>, Failure> {
    let broken = |e: std::io::Error| Failure::Broken(e.to_string());
    let mut stream = UnixStream::connect(socket).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound
        | std::io::ErrorKind::ConnectionRefused
        | std::io::ErrorKind::PermissionDenied => Failure::Absent,
        _ => broken(e),
    })?;
    // one deadline for the whole call, not a timeout of each read. shortcut: `connect` on a unix
    // socket has none to give; it blocks only if the server's backlog is full, and callers run
    // this off the main loop.
    let deadline = Instant::now() + TIMEOUT;
    let left = || {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
    };
    let timed_out = || Failure::Broken("CUPS did not answer in time".to_owned());
    // a name with a blank or a control character is never put in a header
    let peer = if !user.is_empty() && user.chars().all(|c| c.is_ascii_graphic()) {
        format!("Authorization: PeerCred {user}\r\n")
    } else {
        String::new()
    };
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\n{peer}Content-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.set_write_timeout(left()).map_err(broken)?;
    stream.write_all(head.as_bytes()).map_err(broken)?;
    stream.write_all(body).map_err(broken)?;
    let mut answer = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        stream
            .set_read_timeout(Some(left().ok_or_else(timed_out)?))
            .map_err(broken)?;
        let n = stream.read(&mut buf).map_err(|e| match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => timed_out(),
            _ => broken(e),
        })?;
        if n == 0 {
            break;
        }
        answer.extend(&buf[..n]);
        if answer.len() as u64 > MAX_ANSWER {
            return Err(Failure::Broken("answer too long".to_owned()));
        }
    }
    split_http(&answer)
}

/// The body of an HTTP answer read to its end, whether it has a length or is chunked.
pub fn split_http(answer: &[u8]) -> Result<Vec<u8>, Failure> {
    let bad = |what: &str| Failure::Broken(what.to_owned());
    let end = (answer.windows(4).position(|w| w == b"\r\n\r\n")).ok_or_else(|| bad("no HTTP answer"))?;
    let head = String::from_utf8_lossy(&answer[..end]).to_lowercase();
    let body = &answer[end + 4..];
    let status: u16 = (head.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| bad("no HTTP status"))?;
    match status {
        200 => {}
        401 | 403 => return Err(Failure::Unauthorized),
        other => return Err(Failure::Broken(format!("HTTP {other}"))),
    }
    if !head.contains("transfer-encoding: chunked") {
        return Ok(body.to_vec());
    }
    let (mut out, mut rest) = (Vec::new(), body);
    loop {
        let line_end = rest
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| bad("bad chunk"))?;
        let size = String::from_utf8_lossy(&rest[..line_end]);
        let size = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| bad("bad chunk"))?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        let end = size
            .checked_add(2)
            .filter(|end| *end <= rest.len())
            .ok_or_else(|| bad("answer cut short"))?;
        out.extend(&rest[..size]);
        rest = &rest[end..];
    }
}
