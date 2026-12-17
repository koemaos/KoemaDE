//! A fake AccountsService for tests, on a private bus: it has one user, whose real name and
//! photo it keeps as it is asked, more that a test adds, and it creates, deletes and changes the
//! type of accounts as it is asked, noting how the asking was made. No test reaches the service
//! of the machine it runs on: a photo or a name chosen in a test must never change this
//! computer's accounts.

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use glib::{
    Variant,
    variant::{ObjectPath, ToVariant},
};

use crate::private_objects::{Behaviour, Interfaces, Properties, Service, Tree};

const ACCOUNTS: &str = "org.freedesktop.Accounts";
const ACCOUNTS_PATH: &str = "/org/freedesktop/Accounts";
const USER: &str = "org.freedesktop.Accounts.User";

const XML: &str = r#"<node>
<interface name="org.freedesktop.Accounts">
  <method name="FindUserById">
    <arg name="id" type="x" direction="in"/>
    <arg name="user" type="o" direction="out"/>
  </method>
  <method name="ListCachedUsers"><arg name="users" type="ao" direction="out"/></method>
  <method name="CreateUser">
    <arg name="name" type="s" direction="in"/>
    <arg name="fullname" type="s" direction="in"/>
    <arg name="accountType" type="i" direction="in"/>
    <arg name="user" type="o" direction="out"/>
  </method>
  <method name="DeleteUser">
    <arg name="id" type="x" direction="in"/>
    <arg name="removeFiles" type="b" direction="in"/>
  </method>
  <signal name="UserAdded"><arg name="user" type="o"/></signal>
  <signal name="UserDeleted"><arg name="user" type="o"/></signal>
</interface>
<interface name="org.freedesktop.Accounts.User">
  <method name="SetRealName"><arg name="name" type="s" direction="in"/></method>
  <method name="SetIconFile"><arg name="filename" type="s" direction="in"/></method>
  <method name="SetAccountType"><arg name="accountType" type="i" direction="in"/></method>
  <method name="SetPassword">
    <arg name="password" type="s" direction="in"/>
    <arg name="hint" type="s" direction="in"/>
  </method>
  <method name="SetPasswordMode"><arg name="mode" type="i" direction="in"/></method>
  <property name="Uid" type="t" access="read"/>
  <property name="UserName" type="s" access="read"/>
  <property name="RealName" type="s" access="read"/>
  <property name="IconFile" type="s" access="read"/>
  <property name="AccountType" type="i" access="read"/>
  <signal name="Changed"/>
</interface>
<interface name="com.endlessm.ParentalControls.AppFilter">
  <property name="AppFilter" type="(bas)" access="readwrite"/>
  <property name="OarsFilter" type="(sa{ss})" access="readwrite"/>
  <property name="AllowUserInstallation" type="b" access="readwrite"/>
  <property name="AllowSystemInstallation" type="b" access="readwrite"/>
</interface>
</node>"#;

/// malcontent's interface on the users: a user has it only when a test gives it.
pub const PARENTAL: &str = "com.endlessm.ParentalControls.AppFilter";

/// What the fake saw of one `SetIconFile`, at the moment it was called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconCall {
    pub path: PathBuf,
    /// Whether the file existed then.
    pub existed: bool,
    /// Its mode's permission bits.
    pub mode: u32,
    /// The size in pixels of the PNG it held, if it was one.
    pub size: Option<(u32, u32)>,
}

#[derive(Default)]
pub struct Script {
    /// What a change is refused with, if anything: the D-Bus error's name.
    pub refused: Option<&'static str>,
    pub names: Vec<String>,
    pub icons: Vec<IconCall>,
    /// For each change asked, whether the call allowed the interactive authorization.
    pub interactive: Vec<bool>,
    /// What `CreateUser` was asked: the login name, the real name and the type.
    pub created: Vec<(String, String, i32)>,
    /// What `DeleteUser` was asked: the uid, and whether to remove the files.
    pub deleted: Vec<(i64, bool)>,
    /// What `SetAccountType` was asked, by the account's login name.
    pub kinds: Vec<(String, i32)>,
    /// What `SetPassword` was given (the crypted hash), by the account's login name.
    pub passwords: Vec<(String, String)>,
    /// What `SetPasswordMode` was asked, by the account's login name.
    pub modes: Vec<(String, i32)>,
    /// Each property of malcontent's interface that was set, as `Properties.Set` asked: the
    /// account's object path, the name, and whether the call allowed the interactive authorization.
    pub sets: Vec<(String, String, bool)>,
    /// What `GetAll` of malcontent's interface answers instead of the real values: the whole
    /// reply's body, `(a{sv})` or anything a hostile service would say.
    pub answer: Option<Variant>,
    /// What `GetAll` of malcontent's interface is answered with instead: a D-Bus error's name.
    pub get_error: Option<&'static str>,
    /// `GetAll` of malcontent's interface is never answered (a service that is stuck).
    pub hang: bool,
    /// `FindUserById`, the first question, is never answered either.
    pub stuck: bool,
}

/// The change methods, which the flags are noted of.
const CHANGES: [&str; 7] = [
    "SetRealName",
    "SetIconFile",
    "SetAccountType",
    "SetPassword",
    "SetPasswordMode",
    "CreateUser",
    "DeleteUser",
];

fn user_properties(uid: u32, user_name: &str, real_name: &str, administrator: bool) -> Properties {
    Properties::from([
        ("UserName".to_owned(), user_name.to_variant()),
        ("RealName".to_owned(), real_name.to_variant()),
        ("IconFile".to_owned(), "".to_variant()),
        ("AccountType".to_owned(), i32::from(administrator).to_variant()),
        ("Uid".to_owned(), u64::from(uid).to_variant()),
    ])
}

pub struct Accounts {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
    path: String,
}

impl Accounts {
    /// The service on the bus at `address`, with the user `uid` called `user_name`, whose real
    /// name is `real_name`, an administrator or not. A photo the user chooses is kept in `icons`.
    pub fn start(
        address: &str,
        uid: u32,
        user_name: &str,
        real_name: &str,
        administrator: bool,
        icons: &Path,
    ) -> Self {
        let path = format!("{ACCOUNTS_PATH}/User{uid}");
        let script = Arc::new(Mutex::new(Script::default()));
        let (state, own_path, icons) = (script.clone(), path.clone(), icons.to_owned());
        let behaviour = Behaviour {
            call: Box::new(move |service, call| {
                let one = |index: usize| call.args.child_value(index);
                let refused = state.lock().unwrap().refused;
                let user_of = |path: &str| {
                    service
                        .get(path, USER, "UserName")
                        .and_then(|name| name.get::<String>())
                        .unwrap_or_default()
                };
                match call.method.as_str() {
                    "FindUserById" if find_uid(service, one(0).get::<i64>().unwrap_or(-1)).is_some() => call
                        .invocation
                        .return_value(Some(&Variant::tuple_from_iter([ObjectPath::try_from(
                            find_uid(service, one(0).get::<i64>().unwrap_or(-1)).unwrap(),
                        )
                        .unwrap()
                        .to_variant()]))),
                    "FindUserById" => call
                        .invocation
                        .return_dbus_error("org.freedesktop.Accounts.Error.Failed", "no such user"),
                    "ListCachedUsers" => {
                        let paths: Vec<ObjectPath> = service
                            .tree()
                            .keys()
                            .filter(|path| path.starts_with(&format!("{ACCOUNTS_PATH}/User")))
                            .map(|path| ObjectPath::try_from(path.clone()).unwrap())
                            .collect();
                        call.invocation
                            .return_value(Some(&Variant::tuple_from_iter([paths.to_variant()])))
                    }
                    "CreateUser" | "DeleteUser" | "SetAccountType" | "SetPassword" | "SetPasswordMode"
                        if refused.is_some() =>
                    {
                        call.invocation
                            .return_dbus_error(refused.unwrap(), "refused by the script")
                    }
                    "CreateUser" => {
                        let (login, real) =
                            (one(0).get::<String>().unwrap(), one(1).get::<String>().unwrap());
                        let kind = one(2).get::<i32>().unwrap();
                        let tree = service.tree();
                        let taken = tree.values().filter_map(|object| object.get(USER)).any(|user| {
                            user.get("UserName")
                                .and_then(|name| name.get::<String>())
                                .as_deref()
                                == Some(&login)
                        });
                        if taken {
                            return call.invocation.return_dbus_error(
                                "org.freedesktop.Accounts.Error.UserExists",
                                &format!("A user with name '{login}' already exists"),
                            );
                        }
                        let next = tree
                            .values()
                            .filter_map(|object| object.get(USER)?.get("Uid")?.get::<u64>())
                            .max()
                            .map_or(1000, |top| top.max(999) + 1) as u32;
                        state
                            .lock()
                            .unwrap()
                            .created
                            .push((login.clone(), real.clone(), kind));
                        let path = format!("{ACCOUNTS_PATH}/User{next}");
                        service.add(
                            &path,
                            Interfaces::from([(
                                USER.to_owned(),
                                user_properties(next, &login, &real, kind == 1),
                            )]),
                        );
                        let body = Variant::tuple_from_iter([ObjectPath::try_from(path.clone())
                            .unwrap()
                            .to_variant()]);
                        // the answer comes once the job that registers the object has run (it
                        // is queued on this very thread): the caller uses the object at once
                        let invocation = call.invocation;
                        service.run(move |service| {
                            let body =
                                Variant::tuple_from_iter([ObjectPath::try_from(path).unwrap().to_variant()]);
                            service.signal(ACCOUNTS_PATH, ACCOUNTS, "UserAdded", Some(body))
                        });
                        glib::MainContext::ref_thread_default().spawn_local(async move {
                            glib::timeout_future(std::time::Duration::from_millis(30)).await;
                            invocation.return_value(Some(&body));
                        });
                    }
                    "DeleteUser" => {
                        let (id, files) = (one(0).get::<i64>().unwrap(), one(1).get::<bool>().unwrap());
                        state.lock().unwrap().deleted.push((id, files));
                        let found = service.tree().into_iter().find(|(_, object)| {
                            object.get(USER).and_then(|user| user.get("Uid")?.get::<u64>()) == Some(id as u64)
                        });
                        let Some((path, _)) = found else {
                            return call
                                .invocation
                                .return_dbus_error("org.freedesktop.Accounts.Error.Failed", "no such user");
                        };
                        service.remove(&path);
                        let body =
                            Variant::tuple_from_iter([ObjectPath::try_from(path).unwrap().to_variant()]);
                        service.run(move |service| {
                            service.signal(ACCOUNTS_PATH, ACCOUNTS, "UserDeleted", Some(body))
                        });
                        call.invocation.return_value(None)
                    }
                    "SetAccountType" => {
                        let kind = one(0).get::<i32>().unwrap();
                        state.lock().unwrap().kinds.push((user_of(&call.path), kind));
                        service.set(&call.path, USER, "AccountType", kind.to_variant());
                        call.invocation.return_value(None)
                    }
                    "SetPassword" => {
                        let hash = one(0).get::<String>().unwrap();
                        state.lock().unwrap().passwords.push((user_of(&call.path), hash));
                        call.invocation.return_value(None)
                    }
                    "SetPasswordMode" => {
                        let mode = one(0).get::<i32>().unwrap();
                        state.lock().unwrap().modes.push((user_of(&call.path), mode));
                        call.invocation.return_value(None)
                    }
                    "SetRealName" | "SetIconFile" => {
                        let asked = one(0).get::<String>().unwrap();
                        if let Some(name) = refused {
                            return call.invocation.return_dbus_error(name, "refused by the script");
                        }
                        if call.method == "SetRealName" {
                            state.lock().unwrap().names.push(asked.clone());
                            service.set(&call.path, USER, "RealName", asked.to_variant());
                        } else {
                            let icon = look_at(Path::new(&asked));
                            // the service keeps a copy of its own, as the real one does
                            let kept = icons.join(format!("user{uid}.png"));
                            let copied = std::fs::copy(&asked, &kept).is_ok();
                            state.lock().unwrap().icons.push(icon);
                            if copied {
                                service.set(
                                    &call.path,
                                    USER,
                                    "IconFile",
                                    kept.to_string_lossy().to_variant(),
                                );
                            }
                        }
                        call.invocation.return_value(None);
                    }
                    other => call
                        .invocation
                        .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", other),
                }
            }),
            set: Box::new(|_, _, interface, _, _| interface == PARENTAL),
        };
        let user = user_properties(uid, user_name, real_name, administrator);
        let tree = Tree::from([
            (
                ACCOUNTS_PATH.to_owned(),
                Interfaces::from([(ACCOUNTS.to_owned(), Properties::new())]),
            ),
            (path.clone(), Interfaces::from([(USER.to_owned(), user)])),
        ]);
        let service = Service::start(address, ACCOUNTS, "/fake", XML, tree, behaviour);
        // the flags of each change asked, as the message came: only the connection sees them
        let record = script.clone();
        let garbled = Arc::new(Mutex::new(Vec::<u32>::new()));
        service.run(move |service| {
            service.connection().add_filter(move |connection, message, incoming| {
                let member = message.member();
                let member = member.as_deref().unwrap_or_default();
                if !incoming {
                    // the answer a test wants in place of the real one
                    let answer = record.lock().unwrap().answer.clone();
                    if let (Some(body), true) = (answer, garbled.lock().unwrap().contains(&message.reply_serial())) {
                        let reply = message.copy().unwrap();
                        reply.set_body(&body);
                        return Some(reply);
                    }
                    return Some(message.clone());
                }
                if CHANGES.contains(&member) {
                    let flags = message.flags();
                    record
                        .lock()
                        .unwrap()
                        .interactive
                        .push(flags.contains(gio::DBusMessageFlags::ALLOW_INTERACTIVE_AUTHORIZATION));
                }
                if member == "FindUserById" && record.lock().unwrap().stuck {
                    return None;
                }
                let first = message.body().and_then(|body| body.child_value(0).get::<String>());
                if first.as_deref() == Some(PARENTAL) && member == "Set" {
                    let name = message.body().unwrap().child_value(1).get::<String>().unwrap_or_default();
                    let interactive = message
                        .flags()
                        .contains(gio::DBusMessageFlags::ALLOW_INTERACTIVE_AUTHORIZATION);
                    let refused = {
                        let mut script = record.lock().unwrap();
                        script.sets.push((message.path().unwrap_or_default().to_string(), name, interactive));
                        script.refused
                    };
                    if let Some(refused) = refused {
                        let reply = message.new_method_error_literal(refused, "refused by the script");
                        let _ = connection.send_message(&reply, gio::DBusSendMessageFlags::NONE);
                        return None;
                    }
                }
                if first.as_deref() == Some(PARENTAL) && member == "GetAll" {
                    let (error, answer, hang) = {
                        let script = record.lock().unwrap();
                        (script.get_error, script.answer.is_some(), script.hang)
                    };
                    if hang {
                        return None;
                    }
                    if let Some(error) = error {
                        let reply = message.new_method_error_literal(error, "an error of the script");
                        let _ = connection.send_message(&reply, gio::DBusSendMessageFlags::NONE);
                        return None;
                    }
                    if answer {
                        garbled.lock().unwrap().push(message.serial());
                    }
                }
                Some(message.clone())
            });
        });
        Self {
            service,
            script,
            path,
        }
    }

    /// The name the account has now.
    pub fn real_name(&self) -> String {
        self.get("RealName").get::<String>().unwrap()
    }

    /// The photo's file the account has now; empty when it has none.
    pub fn icon_file(&self) -> String {
        self.get("IconFile").get::<String>().unwrap()
    }

    fn get(&self, property: &str) -> Variant {
        self.service.get(&self.path, USER, property).unwrap()
    }

    /// An account another program (or the test's set-up) made: it is there, and the service says so.
    pub fn add_user(&self, uid: u32, user_name: &str, real_name: &str, administrator: bool) {
        let path = format!("{ACCOUNTS_PATH}/User{uid}");
        self.service.add(
            &path,
            Interfaces::from([(
                USER.to_owned(),
                user_properties(uid, user_name, real_name, administrator),
            )]),
        );
        let body = Variant::tuple_from_iter([ObjectPath::try_from(path).unwrap().to_variant()]);
        self.service
            .run(move |service| service.signal(ACCOUNTS_PATH, ACCOUNTS, "UserAdded", Some(body)));
    }

    /// The logins of the accounts the service has, by uid.
    pub fn logins(&self) -> Vec<String> {
        let mut found: Vec<(u64, String)> = self
            .service
            .tree()
            .values()
            .filter_map(|object| {
                let user = object.get(USER)?;
                Some((
                    user.get("Uid")?.get::<u64>()?,
                    user.get("UserName")?.get::<String>()?,
                ))
            })
            .collect();
        found.sort();
        found.into_iter().map(|(_, login)| login).collect()
    }

    /// The user `uid` has malcontent's interface, with its default values (what AccountsService
    /// says of a user nobody limited).
    pub fn enable_parental(&self, uid: u32) {
        let defaults = Properties::from([
            ("AppFilter".to_owned(), (false, Vec::<String>::new()).to_variant()),
            (
                "OarsFilter".to_owned(),
                ("oars-1.1", std::collections::HashMap::<String, String>::new()).to_variant(),
            ),
            ("AllowUserInstallation".to_owned(), true.to_variant()),
            ("AllowSystemInstallation".to_owned(), true.to_variant()),
        ]);
        self.service
            .add_interface(&format!("{ACCOUNTS_PATH}/User{uid}"), PARENTAL, defaults);
    }

    /// The interface files are gone (the package is removed): the user has no such interface.
    pub fn disable_parental(&self, uid: u32) {
        self.service
            .remove_interface(&format!("{ACCOUNTS_PATH}/User{uid}"), PARENTAL);
    }

    /// What the service keeps of `property` of malcontent's interface for the user `uid`.
    pub fn parental(&self, uid: u32, property: &str) -> Option<Variant> {
        self.service
            .get(&format!("{ACCOUNTS_PATH}/User{uid}"), PARENTAL, property)
    }

    /// Another program (malcontent's own) changes `property` for the user `uid`, as it does.
    pub fn set_parental_elsewhere(&self, uid: u32, property: &str, value: Variant) {
        self.service
            .set(&format!("{ACCOUNTS_PATH}/User{uid}"), PARENTAL, property, value);
    }

    /// The type of the account `login` has now: 1 an administrator.
    pub fn kind_of(&self, login: &str) -> Option<i32> {
        self.service.tree().values().find_map(|object| {
            let user = object.get(USER)?;
            (user.get("UserName")?.get::<String>()?.as_str() == login)
                .then(|| user.get("AccountType")?.get::<i32>())?
        })
    }

    /// Another program changes the name, and the service says so as it does: `Changed`.
    pub fn rename_elsewhere(&self, name: &str) {
        self.service.set(&self.path, USER, "RealName", name.to_variant());
        self.service.signal(&self.path, USER, "Changed", None);
    }

    /// The service has `file` as the account's photo already (a picture test's), and says so.
    pub fn set_photo(&self, file: &Path) {
        self.service
            .set(&self.path, USER, "IconFile", file.to_string_lossy().to_variant());
    }

    /// Another program makes the user `uid` an administrator, or not.
    pub fn promote_user_elsewhere(&self, uid: u32, administrator: bool) {
        self.service.set(
            &format!("{ACCOUNTS_PATH}/User{uid}"),
            USER,
            "AccountType",
            i32::from(administrator).to_variant(),
        );
    }

    /// Another program makes the account an administrator, or not.
    pub fn promote_elsewhere(&self, administrator: bool) {
        self.service.set(
            &self.path,
            USER,
            "AccountType",
            i32::from(administrator).to_variant(),
        );
    }
}

/// The object path of the user with `uid`, if the service has one.
fn find_uid(service: &Service, uid: i64) -> Option<String> {
    service.tree().into_iter().find_map(|(path, object)| {
        (object.get(USER)?.get("Uid")?.get::<u64>()? == uid as u64).then_some(path)
    })
}

fn look_at(file: &Path) -> IconCall {
    let existed = file.exists();
    let mode = std::fs::metadata(file).map_or(0, |meta| meta.permissions().mode() & 0o777);
    let size = std::fs::File::open(file)
        .ok()
        .and_then(|open| png::Decoder::new(std::io::BufReader::new(open)).read_info().ok())
        .map(|reader| (reader.info().width, reader.info().height));
    IconCall {
        path: file.to_owned(),
        existed,
        mode,
        size,
    }
}
