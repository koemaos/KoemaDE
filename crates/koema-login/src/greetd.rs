//! greetd's protocol (`man 7 greetd-ipc`): a Unix socket named by `GREETD_SOCK`, each message a
//! 32-bit length in the machine's byte order and that many bytes of JSON. Written here instead of
//! taking `greetd_ipc`, whose licence is GPL-3.0-only (decided 2026-12-07).

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
};

use serde::{Deserialize, Serialize};

/// No message of greetd is near this: a bigger length is a broken peer, not an allocation.
const MAX_MESSAGE: usize = 1 << 20;

/// What the greeter asks of greetd. A password in it is erased by [`Client::call`] after it is sent.
#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    CreateSession {
        username: String,
    },
    PostAuthMessageResponse {
        /// The answer; none for an `info` or `error` message, which only wants to be read.
        #[serde(skip_serializing_if = "Option::is_none")]
        response: Option<String>,
    },
    StartSession {
        cmd: Vec<String>,
        env: Vec<String>,
    },
    CancelSession,
}

#[derive(Debug, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum ErrorType {
    /// The authentication failed, as with a wrong password.
    AuthError,
    Error,
}

#[derive(Debug, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum MessageType {
    Visible,
    Secret,
    Info,
    Error,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Success,
    Error {
        error_type: ErrorType,
        description: String,
    },
    AuthMessage {
        auth_message_type: MessageType,
        auth_message: String,
    },
}

/// Overwrites `bytes` with zeros in a way the compiler may not drop.
pub fn erase(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid, aligned reference
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Overwrites `text` with zeros and empties it.
pub fn erase_string(text: &mut String) {
    // SAFETY: all zero bytes are valid UTF-8, and the string is emptied right after
    erase(unsafe { text.as_bytes_mut() });
    text.clear();
}

impl Request {
    /// Erases what the request carries that is secret.
    fn erase(&mut self) {
        if let Request::PostAuthMessageResponse {
            response: Some(response),
        } = self
        {
            erase_string(response);
        }
    }
}

/// Writes `request` as one message. The bytes that went to the socket are erased here.
pub fn send(to: &mut impl Write, request: &Request) -> io::Result<()> {
    let mut json = serde_json::to_vec(request).map_err(io::Error::other)?;
    let length = u32::try_from(json.len()).map_err(io::Error::other)?;
    let mut message = Vec::with_capacity(4 + json.len());
    message.extend_from_slice(&length.to_ne_bytes());
    message.extend_from_slice(&json);
    erase(&mut json);
    let sent = to.write_all(&message).and_then(|()| to.flush());
    erase(&mut message);
    sent
}

/// Reads one message of greetd.
pub fn receive(from: &mut impl Read) -> io::Result<Response> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_ne_bytes(length) as usize;
    if length > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a message of {length} bytes"),
        ));
    }
    let mut json = vec![0; length];
    from.read_exact(&mut json)?;
    serde_json::from_slice(&json).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// The conversation with greetd, one request and its answer at a time.
pub struct Client(UnixStream);

impl Client {
    pub fn connect(socket: &Path) -> io::Result<Self> {
        UnixStream::connect(socket).map(Self)
    }

    /// Asks greetd and waits for its answer, which may take long: PAM runs behind it. The
    /// password of `request`, if any, is erased as soon as it is sent.
    pub fn call(&mut self, mut request: Request) -> io::Result<Response> {
        let sent = send(&mut self.0, &request);
        request.erase();
        sent?;
        receive(&mut self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn framed(json: &str) -> Vec<u8> {
        let mut bytes = (json.len() as u32).to_ne_bytes().to_vec();
        bytes.extend_from_slice(json.as_bytes());
        bytes
    }

    #[test]
    fn a_request_is_its_length_in_native_order_and_its_json() {
        let mut out = Vec::new();
        send(
            &mut out,
            &Request::CreateSession {
                username: "ana".into(),
            },
        )
        .unwrap();
        assert_eq!(out, framed(r#"{"type":"create_session","username":"ana"}"#));

        out.clear();
        send(&mut out, &Request::PostAuthMessageResponse { response: None }).unwrap();
        assert_eq!(out, framed(r#"{"type":"post_auth_message_response"}"#));

        out.clear();
        let response = Some("segredo".to_owned());
        send(&mut out, &Request::PostAuthMessageResponse { response }).unwrap();
        assert_eq!(
            out,
            framed(r#"{"type":"post_auth_message_response","response":"segredo"}"#)
        );

        out.clear();
        let start = Request::StartSession {
            cmd: vec!["koema-comp".into(), "--real-session".into()],
            env: vec![],
        };
        send(&mut out, &start).unwrap();
        assert_eq!(
            out,
            framed(r#"{"type":"start_session","cmd":["koema-comp","--real-session"],"env":[]}"#)
        );

        out.clear();
        send(&mut out, &Request::CancelSession).unwrap();
        assert_eq!(out, framed(r#"{"type":"cancel_session"}"#));
    }

    #[test]
    fn the_answers_of_greetd_are_read() {
        let read = |json: &str| receive(&mut framed(json).as_slice()).unwrap();
        assert_eq!(read(r#"{"type":"success"}"#), Response::Success);
        assert_eq!(
            read(r#"{"type":"error","error_type":"auth_error","description":"pam_authenticate: AUTH_ERR"}"#),
            Response::Error {
                error_type: ErrorType::AuthError,
                description: "pam_authenticate: AUTH_ERR".into()
            }
        );
        assert_eq!(
            read(r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "}"#),
            Response::AuthMessage {
                auth_message_type: MessageType::Secret,
                auth_message: "Password: ".into()
            }
        );
    }

    #[test]
    fn a_broken_peer_is_an_error_not_an_allocation() {
        let huge = u32::MAX.to_ne_bytes();
        assert!(receive(&mut huge.as_slice()).is_err());
        assert!(receive(&mut framed("not json").as_slice()).is_err());
        assert!(receive(&mut framed(r#"{"type":"surprise"}"#).as_slice()).is_err());
        // cut short
        assert!(receive(&mut &framed(r#"{"type":"success"}"#)[..6]).is_err());
    }

    #[test]
    fn a_password_is_erased_after_it_is_sent() {
        let mut request = Request::PostAuthMessageResponse {
            response: Some("segredo".into()),
        };
        let Request::PostAuthMessageResponse {
            response: Some(response),
        } = &request
        else {
            unreachable!()
        };
        let bytes = response.as_ptr();
        request.erase();
        assert_eq!(
            request,
            Request::PostAuthMessageResponse {
                response: Some(String::new())
            }
        );
        // the buffer it had is zeros, not what it was
        // SAFETY: the String keeps its allocation after `clear`
        assert_eq!(unsafe { std::slice::from_raw_parts(bytes, 7) }, [0; 7]);
    }
}
