//! A fake UDisks2 for tests, on a private bus: drives and their blocks, with invented names. A
//! mount fills the block's `MountPoints`, an unmount empties them; what fails is scripted. Every
//! call is kept by the service (`Service::calls`, `<path> <method>`).

use std::sync::{Arc, Mutex};

use glib::variant::{ObjectPath, ToVariant};

use crate::private_objects::{Behaviour, Call, Interfaces, Properties, Service, Tree};

pub const NAME: &str = "org.freedesktop.UDisks2";
pub const ROOT: &str = "/org/freedesktop/UDisks2";
pub const BLOCK: &str = "org.freedesktop.UDisks2.Block";
pub const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
pub const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";
pub const DRIVE: &str = "org.freedesktop.UDisks2.Drive";

const XML: &str = r#"<node>
<interface name="org.freedesktop.UDisks2.Block">
  <property name="Drive" type="o" access="read"/>
  <property name="HintSystem" type="b" access="read"/>
  <property name="HintIgnore" type="b" access="read"/>
  <property name="IdLabel" type="s" access="read"/>
  <property name="Size" type="t" access="read"/>
</interface>
<interface name="org.freedesktop.UDisks2.Filesystem">
  <property name="MountPoints" type="aay" access="read"/>
  <method name="Mount"><arg type="a{sv}" direction="in"/><arg type="s" direction="out"/></method>
  <method name="Unmount"><arg type="a{sv}" direction="in"/></method>
</interface>
<interface name="org.freedesktop.UDisks2.Encrypted">
  <method name="Unlock"><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
</interface>
<interface name="org.freedesktop.UDisks2.Drive">
  <property name="Vendor" type="s" access="read"/>
  <property name="Model" type="s" access="read"/>
  <property name="Size" type="t" access="read"/>
  <property name="ConnectionBus" type="s" access="read"/>
  <property name="Removable" type="b" access="read"/>
  <property name="MediaRemovable" type="b" access="read"/>
  <property name="Ejectable" type="b" access="read"/>
  <property name="CanPowerOff" type="b" access="read"/>
  <method name="Eject"><arg type="a{sv}" direction="in"/></method>
  <method name="PowerOff"><arg type="a{sv}" direction="in"/></method>
</interface>
</node>"#;

/// What fails, by the error's name.
#[derive(Default)]
pub struct Script {
    pub mount_fails: Option<String>,
    pub unmount_fails: Option<String>,
}

pub struct Udisks {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
}

pub fn drive_path(name: &str) -> String {
    format!("{ROOT}/drives/{name}")
}

pub fn block_path(name: &str) -> String {
    format!("{ROOT}/block_devices/{name}")
}

fn object(path: &str) -> glib::Variant {
    ObjectPath::try_from(path).unwrap().to_variant()
}

/// A drive: `bus` is its `ConnectionBus`; `ejectable` and `power_off` what it can.
pub fn drive(
    vendor: &str,
    model: &str,
    bus: &str,
    removable: bool,
    ejectable: bool,
    power_off: bool,
) -> Interfaces {
    let properties = Properties::from([
        ("Vendor".to_owned(), vendor.to_variant()),
        ("Model".to_owned(), model.to_variant()),
        ("Size".to_owned(), 16_000_000_000u64.to_variant()),
        ("ConnectionBus".to_owned(), bus.to_variant()),
        ("Removable".to_owned(), removable.to_variant()),
        ("MediaRemovable".to_owned(), removable.to_variant()),
        ("Ejectable".to_owned(), ejectable.to_variant()),
        ("CanPowerOff".to_owned(), power_off.to_variant()),
    ]);
    Interfaces::from([(DRIVE.to_owned(), properties)])
}

/// A USB stick that is powered off, not ejected.
pub fn stick() -> Interfaces {
    drive("Kingston", "DataTraveler", "usb", true, false, true)
}

/// The block of a file system of the drive `drive_name`, with `label`.
pub fn block(drive_name: &str, label: &str, system: bool, ignore: bool) -> Interfaces {
    let properties = Properties::from([
        ("Drive".to_owned(), object(&drive_path(drive_name))),
        ("HintSystem".to_owned(), system.to_variant()),
        ("HintIgnore".to_owned(), ignore.to_variant()),
        ("IdLabel".to_owned(), label.to_variant()),
        ("Size".to_owned(), 8_000_000_000u64.to_variant()),
    ]);
    let filesystem = Properties::from([("MountPoints".to_owned(), Vec::<Vec<u8>>::new().to_variant())]);
    Interfaces::from([
        (BLOCK.to_owned(), properties),
        (FILESYSTEM.to_owned(), filesystem),
    ])
}

/// A block that is a volume to unlock, not a file system.
pub fn locked(drive_name: &str) -> Interfaces {
    let mut interfaces = block(drive_name, "", false, false);
    interfaces.remove(FILESYSTEM);
    interfaces.insert(ENCRYPTED.to_owned(), Properties::new());
    interfaces
}

impl Udisks {
    /// UDisks2 on the bus at `address`, with `objects` (path, interfaces) already there.
    pub fn start(address: &str, objects: Vec<(String, Interfaces)>) -> Self {
        let tree: Tree = objects.into_iter().collect();
        let script = Arc::new(Mutex::new(Script::default()));
        let on_call = script.clone();
        let behaviour = Behaviour {
            call: Box::new(move |service, call| answer(service, call, &on_call)),
            set: Box::new(|_, _, _, _, _| false),
        };
        let service = Service::start(address, NAME, ROOT, XML, tree, behaviour);
        Self { service, script }
    }

    pub fn mounted_at(&self, block: &str) -> bool {
        self.service
            .get(block, FILESYSTEM, "MountPoints")
            .and_then(|points| points.get::<Vec<Vec<u8>>>())
            .is_some_and(|points| !points.is_empty())
    }
}

fn answer(service: &Service, call: Call, script: &Arc<Mutex<Script>>) {
    match call.method.as_str() {
        "Mount" => {
            if let Some(error) = script.lock().unwrap().mount_fails.clone() {
                return call.invocation.return_dbus_error(&error, "no way");
            }
            let label = service
                .get(&call.path, BLOCK, "IdLabel")
                .and_then(|label| label.str().map(str::to_owned))
                .unwrap_or_default();
            let point = format!("/run/media/test/{label}");
            let mut bytes = point.clone().into_bytes();
            bytes.push(0);
            service.set(&call.path, FILESYSTEM, "MountPoints", vec![bytes].to_variant());
            call.invocation.return_value(Some(&(point,).to_variant()));
        }
        "Unmount" => {
            if let Some(error) = script.lock().unwrap().unmount_fails.clone() {
                return call
                    .invocation
                    .return_dbus_error(&error, "target is busy (raw words of the service)");
            }
            service.set(
                &call.path,
                FILESYSTEM,
                "MountPoints",
                Vec::<Vec<u8>>::new().to_variant(),
            );
            call.invocation.return_value(None);
        }
        _ => call.invocation.return_value(None),
    }
}
