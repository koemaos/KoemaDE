//! The polkit authentication agent (`org.freedesktop.PolicyKit1.AuthenticationAgent`) as an object
//! on the caller's system bus connection: what polkitd asks of the user. Only the export is here;
//! what is answered is [`super::dbus::Source`]'s, which holds `BeginAuthentication` until the
//! authentication ends.
//!
//! Only polkitd, which runs as root, reaches an object of a connection on the system bus. A call
//! from anyone but the owner of `org.freedesktop.PolicyKit1` is refused all the same: it would
//! cancel, or begin, a request for a password.

/// Where the agent is exported.
pub const PATH: &str = "/org/koema/shell/polkit/agent";
/// The authority's name on the bus.
pub const AUTHORITY: &str = "org.freedesktop.PolicyKit1";

const INTERFACE: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
const XML: &str = r#"<node><interface name="org.freedesktop.PolicyKit1.AuthenticationAgent">
  <method name="BeginAuthentication">
    <arg type="s" direction="in"/>
    <arg type="s" direction="in"/>
    <arg type="s" direction="in"/>
    <arg type="a{ss}" direction="in"/>
    <arg type="s" direction="in"/>
    <arg type="a(sa{sv})" direction="in"/>
  </method>
  <method name="CancelAuthentication">
    <arg type="s" direction="in"/>
  </method>
</interface></node>"#;

/// Puts the agent on `connection`, `called` with each method and its arguments; the invocation
/// must be answered once.
pub fn export(
    connection: &gio::DBusConnection,
    called: impl Fn(&str, glib::Variant, gio::DBusMethodInvocation) + 'static,
) -> Result<gio::RegistrationId, glib::Error> {
    let info = gio::DBusNodeInfo::for_xml(XML)
        .expect("the interface is valid")
        .lookup_interface(INTERFACE)
        .expect("the interface is there");
    connection
        .register_object(PATH, &info)
        .method_call(move |connection, sender, _, _, method, args, invocation| {
            if sender.is_none() || sender != authority(&connection).as_deref() {
                return invocation.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "");
            }
            called(method, args, invocation)
        })
        .build()
}

/// The unique name that owns `org.freedesktop.PolicyKit1` now, if any.
fn authority(connection: &gio::DBusConnection) -> Option<String> {
    let reply = connection.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
        Some(&(AUTHORITY,).into()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        gio::Cancellable::NONE,
    );
    reply.ok()?.child_value(0).get::<String>()
}
