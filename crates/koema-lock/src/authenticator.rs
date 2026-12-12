//! Who says whether the password is right. The lock screen only knows [`Authenticator`]: the real
//! one is [`crate::pam::Pam`]; the tests' is a fake that lives in test code only (this crate's
//! unit tests and `examples/fake_lock.rs`). Nothing in the shipped binary chooses between them:
//! `main` hands over `Pam`, and no variable of the environment or flag of the command line can
//! make the check say yes.

use gettextrs::gettext;
use koema_login::pam as sentences;

/// The password as typed, erased when it is no longer needed.
pub struct Password(Vec<u8>);

impl Password {
    pub fn new(typed: &str) -> Self {
        Self(typed.as_bytes().to_vec())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // volatile: the compiler may not drop the writes of a buffer that is freed next
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

/// What PAM said or asked in one message of its conversation, in its own (English) words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// A question whose answer is not shown (`PAM_PROMPT_ECHO_OFF`).
    Secret,
    /// A question whose answer is shown (`PAM_PROMPT_ECHO_ON`).
    Visible,
    /// `PAM_TEXT_INFO`.
    Info,
    /// `PAM_ERROR_MSG`.
    Error,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Message {
    pub style: Style,
    pub text: String,
}

/// What came of one check.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Verdict {
    pub granted: bool,
    /// What PAM said while it checked (the lock of the account, the minutes that are left), as
    /// it said it.
    pub said: Vec<String>,
    /// Why it was refused, as `<pam function>: <CODE>`; empty when granted.
    pub failure: String,
}

/// A check of one password. It blocks (PAM waits, and fails slowly on purpose): the screen
/// calls it off its main thread.
pub trait Authenticator: Send + Sync + 'static {
    fn check(&self, user: &str, password: Password) -> Verdict;
}

/// What the lock screen shows of a refusal: the notices PAM sent and the error, in the Koema's
/// words (the login screen's).
pub fn texts(verdict: &Verdict) -> (Vec<String>, Option<String>) {
    let notices = verdict.said.iter().map(|said| sentences::notice(said)).collect();
    let error = (!verdict.granted).then(|| match verdict.failure.as_str() {
        "" => gettext("Senha incorreta."),
        failure => sentences::failure(failure),
    });
    (notices, error)
}

/// What a PAM conversation does with what it is sent: the password answers the first question, a
/// second one is refused (a screen that asks again would be a screen that can be talked into
/// anything), and the information and errors are kept to be shown. `None` ends the conversation
/// with an error; otherwise one answer per message, `None` for those that want none.
pub fn converse(
    messages: &[Message],
    password: &Password,
    asked: &mut bool,
    said: &mut Vec<String>,
) -> Option<Vec<Option<Vec<u8>>>> {
    let mut replies = Vec::with_capacity(messages.len());
    for message in messages {
        match message.style {
            Style::Secret | Style::Visible => {
                if std::mem::replace(asked, true) {
                    return None;
                }
                replies.push(Some(password.as_bytes().to_vec()));
            }
            Style::Info | Style::Error => {
                said.push(message.text.clone());
                replies.push(None);
            }
        }
    }
    Some(replies)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(style: Style, text: &str) -> Message {
        Message {
            style,
            text: text.into(),
        }
    }

    /// A PAM of the tests: the same conversation as the real one, a password it accepts, and
    /// what it says when the password is wrong.
    struct Fake {
        right: &'static str,
        says: Vec<Message>,
    }

    impl Authenticator for Fake {
        fn check(&self, _user: &str, password: Password) -> Verdict {
            let mut conversation = vec![message(Style::Secret, "Password: ")];
            conversation.extend(self.says.clone());
            let (mut asked, mut said) = (false, Vec::new());
            let replies = converse(&conversation, &password, &mut asked, &mut said);
            let granted = replies
                .as_ref()
                .is_some_and(|replies| replies[0].as_deref() == Some(self.right.as_bytes()));
            Verdict {
                granted,
                said,
                failure: if granted {
                    String::new()
                } else {
                    "pam_authenticate: AUTH_ERR".into()
                },
            }
        }
    }

    #[test]
    fn the_password_answers_the_first_question_and_what_pam_says_is_kept() {
        let password = Password::new("certa123");
        let (mut asked, mut said) = (false, Vec::new());
        let replies = converse(
            &[
                message(Style::Info, "(15 minutes left to unlock)"),
                message(Style::Secret, "Password: "),
                message(Style::Error, "Sorry."),
            ],
            &password,
            &mut asked,
            &mut said,
        );
        assert_eq!(replies, Some(vec![None, Some(b"certa123".to_vec()), None]));
        assert_eq!(said, ["(15 minutes left to unlock)", "Sorry."]);
    }

    #[test]
    fn a_second_question_ends_the_conversation() {
        let password = Password::new("certa123");
        let (mut asked, mut said) = (false, Vec::new());
        let one = [message(Style::Secret, "Password: ")];
        assert!(converse(&one, &password, &mut asked, &mut said).is_some());
        assert_eq!(converse(&one, &password, &mut asked, &mut said), None);
        // two questions in one message, too
        let (mut asked, mut said) = (false, Vec::new());
        let two = [
            message(Style::Secret, "Password: "),
            message(Style::Visible, "Token: "),
        ];
        assert_eq!(converse(&two, &password, &mut asked, &mut said), None);
    }

    #[test]
    fn the_right_password_is_granted_and_the_wrong_one_says_so_in_portuguese() {
        let fake = Fake {
            right: "certa123",
            says: vec![],
        };
        let granted = fake.check("ana", Password::new("certa123"));
        assert!(granted.granted);
        assert_eq!(texts(&granted), (vec![], None));
        let refused = fake.check("ana", Password::new("errada"));
        assert!(!refused.granted);
        assert_eq!(texts(&refused), (vec![], Some("Senha incorreta.".to_string())));
    }

    #[test]
    fn what_pam_says_of_a_locked_account_goes_through_the_login_screens_sentences() {
        let fake = Fake {
            right: "nunca",
            says: vec![
                message(Style::Error, "The account is locked due to 3 failed logins."),
                message(Style::Info, "(15 minutes left to unlock)"),
            ],
        };
        let refused = fake.check("ana", Password::new("certa123"));
        assert_eq!(
            texts(&refused),
            (
                vec![
                    "A conta está travada por 3 tentativas de senha erradas.".to_string(),
                    "Faltam 15 minutos para destravar.".to_string()
                ],
                Some("Senha incorreta.".to_string())
            )
        );
    }

    #[test]
    fn a_refusal_without_a_code_still_says_the_password_is_wrong() {
        let verdict = Verdict {
            granted: false,
            said: vec![],
            failure: String::new(),
        };
        assert_eq!(texts(&verdict).1.as_deref(), Some("Senha incorreta."));
    }
}
