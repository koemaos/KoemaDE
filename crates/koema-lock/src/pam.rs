//! The real [`Authenticator`]: a small hand-written binding to `libpam` (`pam_start`,
//! `pam_authenticate`, `pam_end` and a conversation function), as the shell's polkit and crypt
//! bindings are. The service is `koema-lock` (`/etc/pam.d/koema-lock`, which includes the
//! system's password stack, so the failures count in the same `pam_faillock` as the login's).
//!
//! Only `pam_authenticate`, not `pam_acct_mgmt`: a lock screen cannot change an expired password,
//! and an owner locked out of their own session is worse than one more day with the old password;
//! the login catches it on the next sign-in.
//!
//! Nothing in this crate's tests calls [`Pam::check`]: it would ask this machine's PAM about a
//! real account. It is proven on a virtual machine.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr,
};

use crate::authenticator::{Authenticator, Message, Password, Style, Verdict, converse};

/// The PAM service of the lock screen.
pub const SERVICE: &str = "koema-lock";

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_CONV_ERR: c_int = 19;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;

#[repr(C)]
struct PamMessage {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct PamResponse {
    response: *mut c_char,
    retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int,
    data: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conv: *const PamConv,
        handle: *mut *mut c_void,
    ) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
}

unsafe extern "C" {
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn malloc(size: usize) -> *mut c_void;
    fn free(pointer: *mut c_void);
    fn newlocale(mask: c_int, locale: *const c_char, base: *mut c_void) -> *mut c_void;
    fn uselocale(locale: *mut c_void) -> *mut c_void;
    fn freelocale(locale: *mut c_void);
}

/// glibc's `LC_MESSAGES_MASK`.
const LC_MESSAGES_MASK: c_int = 1 << 5;

/// The name of a PAM return code, as the login screen's [`koema_login::pam::failure`] reads it
/// (greetd reports the same names).
fn code_name(code: c_int) -> String {
    match code {
        6 => "PERM_DENIED".into(),
        7 => "AUTH_ERR".into(),
        8 => "CRED_INSUFFICIENT".into(),
        9 => "AUTHINFO_UNAVAIL".into(),
        10 => "USER_UNKNOWN".into(),
        11 => "MAXTRIES".into(),
        12 => "NEW_AUTHTOK_REQD".into(),
        13 => "ACCT_EXPIRED".into(),
        16 => "CRED_EXPIRED".into(),
        PAM_CONV_ERR => "CONV_ERR".into(),
        other => format!("{other}"),
    }
}

/// What the conversation function reads and writes while `pam_authenticate` runs.
struct Conversation<'a> {
    password: &'a Password,
    asked: bool,
    said: Vec<String>,
}

extern "C" fn conversation(
    count: c_int,
    messages: *mut *const PamMessage,
    responses: *mut *mut PamResponse,
    data: *mut c_void,
) -> c_int {
    if count <= 0 || messages.is_null() || responses.is_null() || data.is_null() {
        return PAM_CONV_ERR;
    }
    // SAFETY: `data` is the `Conversation` that `Pam::check` keeps alive across pam_authenticate,
    // and PAM calls this on that thread only.
    let conversation = unsafe { &mut *data.cast::<Conversation>() };
    let heard: Vec<Message> = (0..count as usize)
        .map(|index| {
            // SAFETY: PAM hands over `count` pointers to messages with NUL-ended texts.
            let message = unsafe { &**messages.add(index) };
            let text = if message.text.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(message.text) }
                    .to_string_lossy()
                    .into_owned()
            };
            let style = match message.style {
                PAM_PROMPT_ECHO_OFF => Style::Secret,
                PAM_PROMPT_ECHO_ON => Style::Visible,
                PAM_ERROR_MSG => Style::Error,
                PAM_TEXT_INFO => Style::Info,
                // a style that is not known is a question: it is never answered
                _ => Style::Visible,
            };
            Message { style, text }
        })
        .collect();
    let Some(replies) = converse(
        &heard,
        conversation.password,
        &mut conversation.asked,
        &mut conversation.said,
    ) else {
        return PAM_CONV_ERR;
    };
    // PAM frees the array and each answer with free(3)
    let array = unsafe { calloc(count as usize, size_of::<PamResponse>()) }.cast::<PamResponse>();
    if array.is_null() {
        return PAM_BUF_ERR;
    }
    for (index, reply) in replies.into_iter().enumerate() {
        let Some(mut bytes) = reply else { continue };
        let copy = unsafe { malloc(bytes.len() + 1) }.cast::<u8>();
        if !copy.is_null() {
            unsafe {
                ptr::copy_nonoverlapping(bytes.as_ptr(), copy, bytes.len());
                *copy.add(bytes.len()) = 0;
                (*array.add(index)).response = copy.cast();
            }
        }
        bytes.fill(0);
        if copy.is_null() {
            for done in 0..index {
                unsafe { free((*array.add(done)).response.cast()) };
            }
            unsafe { free(array.cast()) };
            return PAM_BUF_ERR;
        }
    }
    unsafe { *responses = array };
    PAM_SUCCESS
}

/// PAM's messages in English for this thread only: the lock screen matches the English text of
/// Linux-PAM's sentences (as the login screen does) and puts them in Portuguese itself.
struct EnglishMessages {
    previous: *mut c_void,
    english: *mut c_void,
}

impl EnglishMessages {
    fn begin() -> Self {
        let english = unsafe { newlocale(LC_MESSAGES_MASK, c"C".as_ptr(), ptr::null_mut()) };
        let previous = if english.is_null() {
            ptr::null_mut()
        } else {
            unsafe { uselocale(english) }
        };
        Self { previous, english }
    }
}

impl Drop for EnglishMessages {
    fn drop(&mut self) {
        // a thread of a pool is used again: give back its locale
        if !self.english.is_null() {
            unsafe {
                uselocale(self.previous);
                freelocale(self.english);
            }
        }
    }
}

/// PAM, as the user of the session.
pub struct Pam;

impl Authenticator for Pam {
    fn check(&self, user: &str, password: Password) -> Verdict {
        let refused = |failure: &str| Verdict {
            granted: false,
            said: Vec::new(),
            failure: failure.to_owned(),
        };
        let (Ok(service), Ok(user)) = (CString::new(SERVICE), CString::new(user)) else {
            return refused("pam_start: USER_UNKNOWN");
        };
        let _english = EnglishMessages::begin();
        let mut conversation = Conversation {
            password: &password,
            asked: false,
            said: Vec::new(),
        };
        let conv = PamConv {
            conv: self::conversation,
            data: ptr::from_mut(&mut conversation).cast(),
        };
        let mut handle = ptr::null_mut();
        // SAFETY: the strings and `conv` outlive pam_end below; the handle is ended on every path.
        let started = unsafe { pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut handle) };
        if started != PAM_SUCCESS {
            return refused(&format!("pam_start: {}", code_name(started)));
        }
        let result = unsafe { pam_authenticate(handle, 0) };
        unsafe { pam_end(handle, result) };
        Verdict {
            granted: result == PAM_SUCCESS,
            said: conversation.said,
            failure: if result == PAM_SUCCESS {
                String::new()
            } else {
                format!("pam_authenticate: {}", code_name(result))
            },
        }
    }
}

/// Where the PAM service `koema-lock` is configured. Without one PAM falls back to `other`,
/// which denies: a lock nobody can open. Koema Comp looks at the same two files before it starts
/// this program.
pub const SERVICE_FILES: [&str; 2] = ["/etc/pam.d/koema-lock", "/usr/lib/pam.d/koema-lock"];

/// Whether any of `files` exists.
pub fn service_installed(files: &[&std::path::Path]) -> bool {
    files.iter().any(|file| file.is_file())
}

#[cfg(test)]
mod tests {
    #[test]
    fn without_the_pam_service_file_the_lock_screen_does_not_lock() {
        let dir = std::env::temp_dir().join(format!("koema-lock-pam-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (first, second) = (dir.join("a"), dir.join("b"));
        assert!(!super::service_installed(&[&first, &second]));
        std::fs::write(&second, "auth required pam_unix.so\n").unwrap();
        assert!(super::service_installed(&[&first, &second]));
    }

    use super::*;

    #[test]
    fn the_codes_are_named_as_greetd_names_them() {
        assert_eq!(code_name(7), "AUTH_ERR");
        assert_eq!(code_name(10), "USER_UNKNOWN");
        assert_eq!(code_name(11), "MAXTRIES");
        assert_eq!(code_name(99), "99");
    }

    #[test]
    fn the_conversation_function_answers_the_first_question_and_keeps_what_pam_says() {
        // the callback alone, as PAM would call it: nothing of this machine's PAM is asked
        let password = Password::new("certa123");
        let mut conversation = Conversation {
            password: &password,
            asked: false,
            said: Vec::new(),
        };
        let info = CString::new("(15 minutes left to unlock)").unwrap();
        let ask = CString::new("Password: ").unwrap();
        let messages = [
            PamMessage {
                style: PAM_TEXT_INFO,
                text: info.as_ptr(),
            },
            PamMessage {
                style: PAM_PROMPT_ECHO_OFF,
                text: ask.as_ptr(),
            },
        ];
        let mut pointers = [
            &messages[0] as *const PamMessage,
            &messages[1] as *const PamMessage,
        ];
        let mut responses = ptr::null_mut();
        let code = conversation_for_test(&mut pointers, &mut responses, &mut conversation);
        assert_eq!(code, PAM_SUCCESS);
        assert_eq!(conversation.said, ["(15 minutes left to unlock)"]);
        let responses = unsafe { std::slice::from_raw_parts(responses, 2) };
        assert!(responses[0].response.is_null());
        let answer = unsafe { CStr::from_ptr(responses[1].response) };
        assert_eq!(answer.to_bytes(), b"certa123");
        unsafe {
            free(responses[1].response.cast());
            free(responses.as_ptr().cast_mut().cast());
        }
        // a second question is an error of the conversation
        let mut again = [&messages[1] as *const PamMessage];
        let mut none = ptr::null_mut();
        assert_eq!(
            conversation_for_test(&mut again, &mut none, &mut conversation),
            PAM_CONV_ERR
        );
        assert!(none.is_null());
    }

    fn conversation_for_test(
        pointers: &mut [*const PamMessage],
        responses: &mut *mut PamResponse,
        conversation: &mut Conversation,
    ) -> c_int {
        conversation_fn(
            pointers.len() as c_int,
            pointers.as_mut_ptr(),
            responses,
            conversation,
        )
    }

    fn conversation_fn(
        count: c_int,
        messages: *mut *const PamMessage,
        responses: &mut *mut PamResponse,
        conversation: &mut Conversation,
    ) -> c_int {
        super::conversation(count, messages, responses, ptr::from_mut(conversation).cast())
    }
}
