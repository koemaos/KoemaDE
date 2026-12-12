//! The BlueZ agent (`org.bluez.Agent1`) as an object on the caller's system bus connection:
//! what bluetoothd asks of the user while pairing. Only the export is here; what is answered is
//! [`super::dbus::Source`]'s, which holds each call until the user answers.
//!
//! Only bluetoothd, which runs as root, reaches an object of a connection on the system bus: the
//! bus's own policy keeps the others from calling methods on a name nobody owns. A call from
//! anyone but the owner of `org.bluez` is refused all the same, as a PIN typed goes back to the
//! caller.

/// Where the agent is exported, while the page that asks is shown.
pub const PATH: &str = "/org/koema/painel/bluetooth/agent";

const INTERFACE: &str = "org.bluez.Agent1";
const XML: &str = r#"<node><interface name="org.bluez.Agent1">
  <method name="Release"/>
  <method name="RequestPinCode">
    <arg type="o" direction="in"/>
    <arg type="s" direction="out"/>
  </method>
  <method name="DisplayPinCode">
    <arg type="o" direction="in"/>
    <arg type="s" direction="in"/>
  </method>
  <method name="RequestPasskey">
    <arg type="o" direction="in"/>
    <arg type="u" direction="out"/>
  </method>
  <method name="DisplayPasskey">
    <arg type="o" direction="in"/>
    <arg type="u" direction="in"/>
    <arg type="q" direction="in"/>
  </method>
  <method name="RequestConfirmation">
    <arg type="o" direction="in"/>
    <arg type="u" direction="in"/>
  </method>
  <method name="RequestAuthorization">
    <arg type="o" direction="in"/>
  </method>
  <method name="AuthorizeService">
    <arg type="o" direction="in"/>
    <arg type="s" direction="in"/>
  </method>
  <method name="Cancel"/>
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
            if sender.is_none() || sender != bluez(&connection).as_deref() {
                return invocation.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "");
            }
            called(method, args, invocation)
        })
        .build()
}

/// The unique name that owns `org.bluez` now, if any.
fn bluez(connection: &gio::DBusConnection) -> Option<String> {
    let reply = connection.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
        Some(&("org.bluez",).into()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        gio::Cancellable::NONE,
    );
    reply.ok()?.child_value(0).get::<String>()
}
