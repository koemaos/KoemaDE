//! A company's network (WPA Enterprise, 802.1X): the six EAP methods, the fields each one asks,
//! when "Conectar" is free, and the settings NetworkManager is sent. The names are those of
//! `nm-settings-dbus` (sections `802-1x` and `802-11-wireless-security`).
//!
//! The form holds secrets, so it has no derived `Debug`: nothing printed by accident shows them.

use std::collections::HashMap;

use gettextrs::gettext;
use glib::variant::ToVariant;

use crate::system_objects::Properties;

/// The most bytes of a file's path (Linux's `PATH_MAX`).
pub const MAX_PATH: usize = 4096;
/// The most bytes of a login or a password typed here.
pub const MAX_TEXT: usize = 1024;

/// The EAP method of the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eap {
    /// The usual one: the password goes through a tunnel, as MSCHAPv2.
    Peap,
    Ttls,
    Tls,
    Leap,
    Fast,
    Pwd,
}

impl Eap {
    pub const ALL: [Eap; 6] = [Eap::Peap, Eap::Ttls, Eap::Tls, Eap::Leap, Eap::Fast, Eap::Pwd];

    /// NetworkManager's name for it, in `802-1x.eap`.
    pub fn key(self) -> &'static str {
        match self {
            Eap::Peap => "peap",
            Eap::Ttls => "ttls",
            Eap::Tls => "tls",
            Eap::Leap => "leap",
            Eap::Fast => "fast",
            Eap::Pwd => "pwd",
        }
    }

    /// The name shown: the methods' own, which no language translates.
    pub fn label(self) -> &'static str {
        match self {
            Eap::Peap => "PEAP",
            Eap::Ttls => "TTLS",
            Eap::Tls => "TLS",
            Eap::Leap => "LEAP",
            Eap::Fast => "FAST",
            Eap::Pwd => "PWD",
        }
    }

    /// The text fields it asks, in the order they are shown.
    pub fn fields(self) -> &'static [Field] {
        use Field::*;
        match self {
            Eap::Peap | Eap::Ttls => &[Identity, AnonymousIdentity, Password, CaCert],
            Eap::Fast => &[Identity, AnonymousIdentity, Password, CaCert, PacFile],
            Eap::Tls => &[Identity, CaCert, ClientCert, PrivateKey, PrivateKeyPassword],
            Eap::Leap | Eap::Pwd => &[Identity, Password],
        }
    }

    /// The inner methods it allows, the first the usual one; none for a method with no tunnel.
    pub fn inners(self) -> &'static [Inner] {
        // a literal, so that each list is a constant
        macro_rules! inner {
            ($label:literal, $key:literal, $value:literal) => {
                Inner {
                    label: $label,
                    key: $key,
                    value: $value,
                }
            };
        }
        match self {
            Eap::Peap => &[
                inner!("MSCHAPv2", "phase2-auth", "mschapv2"),
                inner!("GTC", "phase2-auth", "gtc"),
                inner!("MD5", "phase2-auth", "md5"),
            ],
            Eap::Ttls => &[
                inner!("MSCHAPv2", "phase2-auth", "mschapv2"),
                inner!("PAP", "phase2-auth", "pap"),
                inner!("CHAP", "phase2-auth", "chap"),
                inner!("MSCHAP", "phase2-auth", "mschap"),
                inner!("EAP-MSCHAPv2", "phase2-autheap", "mschapv2"),
                inner!("EAP-GTC", "phase2-autheap", "gtc"),
                inner!("EAP-MD5", "phase2-autheap", "md5"),
            ],
            Eap::Fast => &[
                inner!("MSCHAPv2", "phase2-auth", "mschapv2"),
                inner!("GTC", "phase2-auth", "gtc"),
            ],
            Eap::Tls | Eap::Leap | Eap::Pwd => &[],
        }
    }

    /// Whether it can provision its credentials on the way (EAP-FAST's PAC).
    pub fn provisions(self) -> bool {
        self == Eap::Fast
    }
}

/// An inner ("phase 2") method of a tunnel, as NetworkManager names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inner {
    pub label: &'static str,
    /// The property: `phase2-auth` or `phase2-autheap`.
    pub key: &'static str,
    pub value: &'static str,
}

/// A text field of the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Identity,
    AnonymousIdentity,
    Password,
    /// The network's certificate, which the server is checked against.
    CaCert,
    ClientCert,
    PrivateKey,
    PrivateKeyPassword,
    PacFile,
}

impl Field {
    /// Whether it is a file's path.
    pub fn is_path(self) -> bool {
        matches!(
            self,
            Field::CaCert | Field::ClientCert | Field::PrivateKey | Field::PacFile
        )
    }

    /// Whether what is typed is hidden.
    pub fn is_secret(self) -> bool {
        matches!(self, Field::Password | Field::PrivateKeyPassword)
    }

    /// Whether `eap` cannot go without it. The PAC file is asked with the provisioning: either.
    fn required(self, eap: Eap) -> bool {
        match self {
            Field::Identity | Field::Password => true,
            Field::ClientCert | Field::PrivateKey => eap == Eap::Tls,
            _ => false,
        }
    }

    /// The label shown.
    pub fn label(self) -> String {
        match self {
            Field::Identity => gettext("Usuário"),
            Field::AnonymousIdentity => gettext("Identidade anônima"),
            Field::Password => gettext("Senha"),
            Field::CaCert => gettext("Certificado da rede"),
            Field::ClientCert => gettext("Certificado do usuário"),
            Field::PrivateKey => gettext("Chave do usuário"),
            Field::PrivateKeyPassword => gettext("Senha da chave"),
            Field::PacFile => gettext("Arquivo PAC"),
        }
    }
}

/// Whether the credentials are provisioned in-line (EAP-FAST), and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provisioning {
    Off,
    Anonymous,
    Authenticated,
    Both,
}

impl Provisioning {
    pub const ALL: [Provisioning; 4] = [
        Provisioning::Off,
        Provisioning::Anonymous,
        Provisioning::Authenticated,
        Provisioning::Both,
    ];

    /// `802-1x.phase1-fast-provisioning`.
    pub fn key(self) -> &'static str {
        match self {
            Provisioning::Off => "0",
            Provisioning::Anonymous => "1",
            Provisioning::Authenticated => "2",
            Provisioning::Both => "3",
        }
    }

    pub fn label(self) -> String {
        match self {
            Provisioning::Off => gettext("Desligado"),
            Provisioning::Anonymous => gettext("Anônimo"),
            Provisioning::Authenticated => gettext("Autenticado"),
            Provisioning::Both => gettext("Os dois"),
        }
    }
}

/// What is typed for a company's network. The secrets are in it for as long as it lives: made
/// from the fields at "Conectar" and dropped with the call.
#[derive(Clone, PartialEq, Eq)]
pub struct Form {
    pub eap: Eap,
    /// The inner method, by its place in [`Eap::inners`].
    pub inner: usize,
    pub provisioning: Provisioning,
    pub identity: String,
    pub anonymous_identity: String,
    pub password: String,
    pub ca_cert: String,
    pub client_cert: String,
    pub private_key: String,
    pub private_key_password: String,
    pub pac_file: String,
    /// The server is not checked when no network certificate is given: chosen on purpose, as
    /// a false network of the same name could then take the password.
    pub unverified: bool,
}

impl std::fmt::Debug for Form {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Form({})", self.eap.label())
    }
}

impl Form {
    /// The form of `eap`, empty, with its usual inner method.
    pub fn new(eap: Eap) -> Self {
        Self {
            eap,
            inner: 0,
            provisioning: Provisioning::Anonymous,
            identity: String::new(),
            anonymous_identity: String::new(),
            password: String::new(),
            ca_cert: String::new(),
            client_cert: String::new(),
            private_key: String::new(),
            private_key_password: String::new(),
            pac_file: String::new(),
            unverified: false,
        }
    }

    pub fn get(&self, field: Field) -> &str {
        match field {
            Field::Identity => &self.identity,
            Field::AnonymousIdentity => &self.anonymous_identity,
            Field::Password => &self.password,
            Field::CaCert => &self.ca_cert,
            Field::ClientCert => &self.client_cert,
            Field::PrivateKey => &self.private_key,
            Field::PrivateKeyPassword => &self.private_key_password,
            Field::PacFile => &self.pac_file,
        }
    }

    pub fn set(&mut self, field: Field, text: &str) {
        let slot = match field {
            Field::Identity => &mut self.identity,
            Field::AnonymousIdentity => &mut self.anonymous_identity,
            Field::Password => &mut self.password,
            Field::CaCert => &mut self.ca_cert,
            Field::ClientCert => &mut self.client_cert,
            Field::PrivateKey => &mut self.private_key,
            Field::PrivateKeyPassword => &mut self.private_key_password,
            Field::PacFile => &mut self.pac_file,
        };
        *slot = text.to_owned();
    }

    /// Why "Conectar" is not free, in a few words; `None` when it is.
    pub fn rule(&self) -> Option<String> {
        let shown = self.eap.fields();
        // in the order the fields are shown: the first one wrong is the one said
        for field in shown {
            let text = self.get(*field);
            if text.is_empty() && field.required(self.eap) {
                return Some(match field {
                    Field::Identity => gettext("Digite o usuário"),
                    Field::Password => gettext("Digite a senha"),
                    Field::ClientCert => gettext("Escolha o certificado do usuário"),
                    _ => gettext("Escolha a chave do usuário"),
                });
            }
            // a file is a full path, or nothing where it is optional
            if field.is_path() && !text.is_empty() && !path_acceptable(text) {
                return Some(gettext("Um arquivo é dado pelo caminho completo, de /"));
            }
        }
        if (shown.iter()).any(|field| !field.is_path() && self.get(*field).len() > MAX_TEXT) {
            return Some(gettext("O texto é longo demais"));
        }
        if self.eap.provisions() && self.pac_file.is_empty() && self.provisioning == Provisioning::Off {
            return Some(gettext("Escolha o arquivo PAC ou deixe o provisionamento ligado"));
        }
        None
    }

    /// Whether the method checks the server by a certificate (LEAP and PWD have none to check).
    pub fn checks_server(&self) -> bool {
        self.eap.fields().contains(&Field::CaCert)
    }

    pub fn acceptable(&self) -> bool {
        self.rule().is_none()
    }

    /// What NetworkManager is sent besides the connection's own: the key management and the
    /// 802.1X settings, with the secrets kept by NetworkManager itself (flags 0), as the
    /// Wi-Fi's password is. Only what the method asks, and no field left empty.
    pub fn settings(&self) -> HashMap<String, Properties> {
        let mut dot1x = Properties::new();
        let mut put = |key: &str, value: glib::Variant| {
            dot1x.insert(key.to_owned(), value);
        };
        put("eap", vec![self.eap.key()].to_variant());
        for field in self
            .eap
            .fields()
            .iter()
            .filter(|field| !self.get(**field).is_empty())
        {
            let text = self.get(*field);
            let (key, value) = match field {
                Field::Identity => ("identity", text.to_variant()),
                Field::AnonymousIdentity => ("anonymous-identity", text.to_variant()),
                Field::Password => ("password", text.to_variant()),
                Field::PrivateKeyPassword => ("private-key-password", text.to_variant()),
                Field::PacFile => ("pac-file", text.to_variant()),
                Field::CaCert => ("ca-cert", path_bytes(text)),
                Field::ClientCert => ("client-cert", path_bytes(text)),
                Field::PrivateKey => ("private-key", path_bytes(text)),
            };
            put(key, value);
        }
        // 0: NetworkManager keeps them, there is nobody else in the session to
        if !self.password.is_empty() && self.eap.fields().contains(&Field::Password) {
            put("password-flags", 0u32.to_variant());
        }
        if !self.private_key_password.is_empty() && self.eap == Eap::Tls {
            put("private-key-password-flags", 0u32.to_variant());
        }
        if let Some(inner) = self.eap.inners().get(self.inner) {
            put(inner.key, inner.value.to_variant());
        }
        // with no network certificate, the server is checked against the system's trusted ones,
        // unless the user chose not to check it (decided by the owner, 2026-12-06)
        if self.checks_server() && self.ca_cert.is_empty() && !self.unverified {
            put("system-ca-certs", true.to_variant());
        }
        if self.eap.provisions() && self.provisioning != Provisioning::Off {
            put("phase1-fast-provisioning", self.provisioning.key().to_variant());
        }
        HashMap::from([
            (
                "802-11-wireless-security".to_owned(),
                Properties::from([("key-mgmt".to_owned(), "wpa-eap".to_variant())]),
            ),
            ("802-1x".to_owned(), dot1x),
        ])
    }
}

/// Whether `path` can be a file's path: absolute, whole, with nothing unprinted.
pub fn path_acceptable(path: &str) -> bool {
    path.starts_with('/') && path.len() <= MAX_PATH && !path.chars().any(char::is_control)
}

/// A file's path as `802-1x` takes it: UTF-8, prefixed with `file://` and ended by a NUL byte.
fn path_bytes(path: &str) -> glib::Variant {
    let mut bytes = format!("file://{path}").into_bytes();
    bytes.push(0);
    bytes.to_variant()
}
