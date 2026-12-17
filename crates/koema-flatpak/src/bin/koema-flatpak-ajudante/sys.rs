//! The only file that touches libflatpak, and the only `unsafe` of the crate. `libflatpak` 0.7 on
//! crates.io needs glib 0.21 and this tree has 0.22 (the two `-sys` crates claim the same `links`),
//! so the few functions the helper needs are declared here by hand, over the glib and gio already in
//! the tree. Every pointer enters as a `glib::Object` (reference counted by glib-rs) or a copied
//! `String` the moment it comes back, and the rest of the helper sees only safe types.
//!
//! The declarations are those of `flatpak/flatpak-*.h`, Flatpak 1.18. Ownership is as the headers
//! document it: "transfer full" values are freed here, "transfer none" ones are copied.

use std::{
    ffi::{CStr, CString, c_char, c_int},
    path::PathBuf,
    ptr,
};

use gio::{
    ffi::{GCancellable, GFile},
    prelude::*,
};
use glib::{
    Object, Value,
    ffi::{GError, GList, GPtrArray, gboolean},
    gobject_ffi::GObject,
    translate::*,
};

#[link(name = "flatpak")]
unsafe extern "C" {
    fn flatpak_get_default_arch() -> *const c_char;

    fn flatpak_installation_new_system(c: *mut GCancellable, e: *mut *mut GError) -> *mut GObject;
    fn flatpak_installation_get_path(i: *mut GObject) -> *mut GFile;
    fn flatpak_installation_list_installed_refs(i: *mut GObject, c: *mut GCancellable, e: *mut *mut GError) -> *mut GPtrArray;
    fn flatpak_installation_list_remotes(i: *mut GObject, c: *mut GCancellable, e: *mut *mut GError) -> *mut GPtrArray;
    fn flatpak_installation_get_remote_by_name(i: *mut GObject, name: *const c_char, c: *mut GCancellable, e: *mut *mut GError) -> *mut GObject;
    fn flatpak_installation_add_remote(i: *mut GObject, r: *mut GObject, if_needed: gboolean, c: *mut GCancellable, e: *mut *mut GError) -> gboolean;
    fn flatpak_installation_modify_remote(i: *mut GObject, r: *mut GObject, c: *mut GCancellable, e: *mut *mut GError) -> gboolean;
    fn flatpak_installation_update_appstream_sync(
        i: *mut GObject,
        remote: *const c_char,
        arch: *const c_char,
        changed: *mut gboolean,
        c: *mut GCancellable,
        e: *mut *mut GError,
    ) -> gboolean;

    fn flatpak_installation_list_unused_refs_with_options(
        i: *mut GObject,
        arch: *const c_char,
        metadata_injection: *mut glib::ffi::GHashTable,
        options: *mut glib::ffi::GVariant,
        c: *mut GCancellable,
        e: *mut *mut GError,
    ) -> *mut GPtrArray;
    fn flatpak_installation_update_remote_sync(i: *mut GObject, remote: *const c_char, c: *mut GCancellable, e: *mut *mut GError) -> gboolean;
    fn flatpak_installation_fetch_remote_ref_sync(
        i: *mut GObject,
        remote: *const c_char,
        kind: c_int,
        name: *const c_char,
        arch: *const c_char,
        branch: *const c_char,
        c: *mut GCancellable,
        e: *mut *mut GError,
    ) -> *mut GObject;
    fn flatpak_remote_ref_get_eol(r: *mut GObject) -> *const c_char;
    fn flatpak_remote_ref_get_eol_rebase(r: *mut GObject) -> *const c_char;

    fn flatpak_remote_new(name: *const c_char) -> *mut GObject;
    fn flatpak_remote_get_name(r: *mut GObject) -> *const c_char;
    fn flatpak_remote_get_url(r: *mut GObject) -> *mut c_char;
    fn flatpak_remote_get_title(r: *mut GObject) -> *mut c_char;
    fn flatpak_remote_get_gpg_verify(r: *mut GObject) -> gboolean;
    fn flatpak_remote_get_disabled(r: *mut GObject) -> gboolean;
    fn flatpak_remote_get_appstream_dir(r: *mut GObject, arch: *const c_char) -> *mut GFile;
    fn flatpak_remote_set_url(r: *mut GObject, url: *const c_char);
    fn flatpak_remote_set_title(r: *mut GObject, title: *const c_char);
    fn flatpak_remote_set_gpg_verify(r: *mut GObject, v: gboolean);
    fn flatpak_remote_set_gpg_key(r: *mut GObject, key: *mut glib::ffi::GBytes);
    fn flatpak_remote_set_disabled(r: *mut GObject, v: gboolean);

    fn flatpak_ref_get_name(r: *mut GObject) -> *const c_char;
    fn flatpak_ref_get_arch(r: *mut GObject) -> *const c_char;
    fn flatpak_ref_get_branch(r: *mut GObject) -> *const c_char;
    fn flatpak_ref_get_commit(r: *mut GObject) -> *const c_char;
    fn flatpak_ref_get_kind(r: *mut GObject) -> c_int;
    fn flatpak_installed_ref_get_origin(r: *mut GObject) -> *const c_char;
    fn flatpak_installed_ref_get_installed_size(r: *mut GObject) -> u64;
    fn flatpak_installed_ref_get_appdata_name(r: *mut GObject) -> *const c_char;
    fn flatpak_installed_ref_get_appdata_version(r: *mut GObject) -> *const c_char;
    fn flatpak_installed_ref_get_eol(r: *mut GObject) -> *const c_char;
    fn flatpak_installed_ref_get_eol_rebase(r: *mut GObject) -> *const c_char;

    fn flatpak_transaction_new_for_installation(i: *mut GObject, c: *mut GCancellable, e: *mut *mut GError) -> *mut GObject;
    fn flatpak_transaction_add_install(t: *mut GObject, remote: *const c_char, r: *const c_char, subpaths: *const *const c_char, e: *mut *mut GError) -> gboolean;
    fn flatpak_transaction_add_update(t: *mut GObject, r: *const c_char, subpaths: *const *const c_char, commit: *const c_char, e: *mut *mut GError) -> gboolean;
    fn flatpak_transaction_add_uninstall(t: *mut GObject, r: *const c_char, e: *mut *mut GError) -> gboolean;
    fn flatpak_transaction_get_operations(t: *mut GObject) -> *mut GList;
    fn flatpak_transaction_run(t: *mut GObject, c: *mut GCancellable, e: *mut *mut GError) -> gboolean;

    fn flatpak_transaction_operation_get_operation_type(o: *mut GObject) -> c_int;
    fn flatpak_transaction_operation_get_ref(o: *mut GObject) -> *const c_char;
    fn flatpak_transaction_operation_get_remote(o: *mut GObject) -> *const c_char;
    fn flatpak_transaction_operation_get_commit(o: *mut GObject) -> *const c_char;
    fn flatpak_transaction_operation_get_download_size(o: *mut GObject) -> u64;
    fn flatpak_transaction_operation_get_installed_size(o: *mut GObject) -> u64;
    fn flatpak_transaction_operation_get_is_skipped(o: *mut GObject) -> gboolean;
    fn flatpak_transaction_operation_get_metadata(o: *mut GObject) -> *mut glib::ffi::GKeyFile;
    fn flatpak_transaction_operation_get_old_metadata(o: *mut GObject) -> *mut glib::ffi::GKeyFile;
    fn flatpak_transaction_progress_get_progress(p: *mut GObject) -> c_int;
    fn flatpak_transaction_progress_set_update_frequency(p: *mut GObject, ms: u32);
}

/// A borrowed C string as an owned one.
fn text(p: *const c_char) -> Option<String> {
    // SAFETY: libflatpak hands back NUL-terminated strings or NULL, valid until the object that gave
    // them is dropped; this copies at once.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

/// A "transfer full" C string, copied and freed.
fn text_full(p: *mut c_char) -> Option<String> {
    let s = text(p);
    // SAFETY: `p` is NULL or came from g_malloc and is ours to free; `s` is a copy.
    unsafe { glib::ffi::g_free(p.cast()) };
    s
}

fn c(s: &str) -> CString {
    // the callers have validated what they pass: no NUL can be in an id, a ref or a remote name
    CString::new(s).unwrap_or_default()
}

fn error(e: *mut GError) -> glib::Error {
    // SAFETY: a function that returned failure set `e`, and the error is ours.
    unsafe { from_glib_full(e) }
}

fn cancellable(c: &gio::Cancellable) -> *mut GCancellable {
    c.as_ptr()
}

/// The objects of a GPtrArray (free function `g_object_unref`), referenced, and the array freed.
fn objects(array: *mut GPtrArray, e: *mut GError) -> Result<Vec<Object>, glib::Error> {
    if array.is_null() {
        return Err(error(e));
    }
    // SAFETY: `array` is a valid GPtrArray of GObject pointers, with `len` of them in `pdata`; each is
    // referenced before the array (which unrefs its own) is released.
    unsafe {
        let a = &*array;
        let out = (0..a.len as usize).map(|i| Object::from_glib_none((*a.pdata.add(i)) as *mut GObject)).collect();
        glib::ffi::g_ptr_array_unref(array);
        Ok(out)
    }
}

pub fn default_arch() -> String {
    // SAFETY: returns a static string.
    text(unsafe { flatpak_get_default_arch() }).unwrap_or_else(|| "x86_64".into())
}

pub struct RefInfo {
    pub app: bool,
    pub name: String,
    pub arch: String,
    pub branch: String,
    pub commit: String,
    pub origin: String,
    pub size: u64,
    pub title: Option<String>,
    pub version: Option<String>,
    pub eol: Option<String>,
    pub eol_rebase: Option<String>,
}

pub struct RemoteInfo {
    pub name: String,
    pub title: String,
    pub url: String,
    pub gpg_verify: bool,
    pub disabled: bool,
}

pub struct Installation(Object);

impl Installation {
    pub fn system(cancel: &gio::Cancellable) -> Result<Installation, glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid cancellable; on failure NULL and `e` set.
        let p = unsafe { flatpak_installation_new_system(cancellable(cancel), &mut e) };
        Installation::wrap(p, e)
    }

    fn wrap(p: *mut GObject, e: *mut GError) -> Result<Installation, glib::Error> {
        if p.is_null() {
            Err(error(e))
        } else {
            // SAFETY: a new object, "transfer full".
            Ok(Installation(unsafe { Object::from_glib_full(p) }))
        }
    }

    pub fn path(&self) -> PathBuf {
        // SAFETY: valid installation; the returned GFile is "transfer full".
        let file: gio::File = unsafe { from_glib_full(flatpak_installation_get_path(self.0.as_ptr())) };
        file.path().unwrap_or_default()
    }

    pub fn installed(&self, cancel: &gio::Cancellable) -> Result<Vec<RefInfo>, glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid installation and cancellable.
        let array = unsafe { flatpak_installation_list_installed_refs(self.0.as_ptr(), cancellable(cancel), &mut e) };
        Ok(objects(array, e)?
            .iter()
            .map(|o| {
                let r = o.as_ptr();
                // SAFETY: `r` is a live FlatpakInstalledRef held by `o`; every getter returns a string
                // owned by it or a number.
                unsafe {
                    RefInfo {
                        app: flatpak_ref_get_kind(r) == 0,
                        name: text(flatpak_ref_get_name(r)).unwrap_or_default(),
                        arch: text(flatpak_ref_get_arch(r)).unwrap_or_default(),
                        branch: text(flatpak_ref_get_branch(r)).unwrap_or_default(),
                        commit: text(flatpak_ref_get_commit(r)).unwrap_or_default(),
                        origin: text(flatpak_installed_ref_get_origin(r)).unwrap_or_default(),
                        size: flatpak_installed_ref_get_installed_size(r),
                        title: text(flatpak_installed_ref_get_appdata_name(r)),
                        version: text(flatpak_installed_ref_get_appdata_version(r)),
                        eol: text(flatpak_installed_ref_get_eol(r)),
                        eol_rebase: text(flatpak_installed_ref_get_eol_rebase(r)),
                    }
                }
            })
            .collect())
    }

    fn remote_info(o: &Object) -> RemoteInfo {
        let r = o.as_ptr();
        // SAFETY: `r` is a live FlatpakRemote held by `o`; url and title are "transfer full".
        unsafe {
            RemoteInfo {
                name: text(flatpak_remote_get_name(r)).unwrap_or_default(),
                title: text_full(flatpak_remote_get_title(r)).unwrap_or_default(),
                url: text_full(flatpak_remote_get_url(r)).unwrap_or_default(),
                gpg_verify: flatpak_remote_get_gpg_verify(r) != 0,
                disabled: flatpak_remote_get_disabled(r) != 0,
            }
        }
    }

    pub fn remotes(&self, cancel: &gio::Cancellable) -> Result<Vec<RemoteInfo>, glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid installation and cancellable.
        let array = unsafe { flatpak_installation_list_remotes(self.0.as_ptr(), cancellable(cancel), &mut e) };
        Ok(objects(array, e)?.iter().map(Installation::remote_info).collect())
    }

    fn remote(&self, name: &str, cancel: &gio::Cancellable) -> Result<Object, glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid installation, NUL-terminated name, valid cancellable; "transfer full" result.
        let p = unsafe { flatpak_installation_get_remote_by_name(self.0.as_ptr(), c(name).as_ptr(), cancellable(cancel), &mut e) };
        if p.is_null() { Err(error(e)) } else { Ok(unsafe { Object::from_glib_full(p) }) }
    }

    /// The refs nothing uses once the ones in `uninstalled` are gone.
    pub fn unused_after(&self, uninstalled: &[String], arch: &str, cancel: &gio::Cancellable) -> Result<Vec<String>, glib::Error> {
        let options = glib::VariantDict::new(None);
        options.insert_value("exclude-refs", &uninstalled.to_variant());
        let options = options.end();
        let mut e = ptr::null_mut();
        // SAFETY: valid installation, arch and cancellable, no metadata injection, an a{sv} dictionary.
        let array = unsafe {
            flatpak_installation_list_unused_refs_with_options(self.0.as_ptr(), c(arch).as_ptr(), ptr::null_mut(), options.to_glib_none().0, cancellable(cancel), &mut e)
        };
        Ok(objects(array, e)?
            .iter()
            .map(|o| {
                let r = o.as_ptr();
                // SAFETY: `r` is a live FlatpakRef held by `o`; the getters return strings it owns.
                let (app, name, arch, branch) = unsafe {
                    (
                        flatpak_ref_get_kind(r) == 0,
                        text(flatpak_ref_get_name(r)).unwrap_or_default(),
                        text(flatpak_ref_get_arch(r)).unwrap_or_default(),
                        text(flatpak_ref_get_branch(r)).unwrap_or_default(),
                    )
                };
                format!("{}/{name}/{arch}/{branch}", if app { "app" } else { "runtime" })
            })
            .collect())
    }

    /// Why a remote has no ref it should have: "no such ref" is what libflatpak says when it could not
    /// read the remote's summary (no network, a bad signature). Fetching the summary says why.
    pub fn why_missing(&self, remote: &str, cancel: &gio::Cancellable) -> Option<glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid installation, NUL-terminated name and cancellable.
        let ok = unsafe { flatpak_installation_update_remote_sync(self.0.as_ptr(), c(remote).as_ptr(), cancellable(cancel), &mut e) };
        if ok == 0 { Some(error(e)) } else { None }
    }

    fn fetch_remote_ref(&self, remote: &str, app: bool, name: &str, arch: &str, branch: &str, cancel: &gio::Cancellable) -> (Option<Object>, Option<glib::Error>) {
        let mut e = ptr::null_mut();
        // SAFETY: valid installation, NUL-terminated strings and cancellable; "transfer full" result or NULL.
        let p = unsafe {
            flatpak_installation_fetch_remote_ref_sync(
                self.0.as_ptr(),
                c(remote).as_ptr(),
                if app { 0 } else { 1 },
                c(name).as_ptr(),
                c(arch).as_ptr(),
                c(branch).as_ptr(),
                cancellable(cancel),
                &mut e,
            )
        };
        // SAFETY: "transfer full".
        if p.is_null() { (None, Some(error(e))) } else { (Some(unsafe { Object::from_glib_full(p) }), None) }
    }

    /// What the remote says of a ref being end of life: the reason and what takes its place.
    pub fn remote_eol(&self, remote: &str, app: bool, name: &str, arch: &str, branch: &str, cancel: &gio::Cancellable) -> Option<(String, String)> {
        let remote_ref = self.fetch_remote_ref(remote, app, name, arch, branch, cancel).0?;
        // SAFETY: a live FlatpakRemoteRef held by `remote_ref`; its strings are copied.
        let (reason, rebase) = unsafe { (text(flatpak_remote_ref_get_eol(remote_ref.as_ptr())), text(flatpak_remote_ref_get_eol_rebase(remote_ref.as_ptr()))) };
        reason.filter(|r| !r.is_empty()).map(|r| (r, rebase.unwrap_or_default()))
    }

    /// A new remote, signatures checked with `key` (an OpenPGP keyring).
    pub fn add_remote(&self, name: &str, url: &str, title: &str, key: &[u8], cancel: &gio::Cancellable) -> Result<(), glib::Error> {
        // SAFETY: a new FlatpakRemote ("transfer full") given its strings (copied by libflatpak) and a
        // GBytes of the key (the setter takes its own reference).
        let remote: Object = unsafe {
            let r = flatpak_remote_new(c(name).as_ptr());
            flatpak_remote_set_url(r, c(url).as_ptr());
            flatpak_remote_set_title(r, c(title).as_ptr());
            flatpak_remote_set_gpg_verify(r, 1);
            let bytes = glib::Bytes::from(key);
            flatpak_remote_set_gpg_key(r, bytes.to_glib_none().0);
            Object::from_glib_full(r)
        };
        let mut e = ptr::null_mut();
        // SAFETY: valid installation, remote and cancellable; not "if needed": the caller checked.
        let ok = unsafe { flatpak_installation_add_remote(self.0.as_ptr(), remote.as_ptr(), 0, cancellable(cancel), &mut e) };
        if ok != 0 { Ok(()) } else { Err(error(e)) }
    }

    pub fn enable_remote(&self, name: &str, cancel: &gio::Cancellable) -> Result<(), glib::Error> {
        let remote = self.remote(name, cancel)?;
        let mut e = ptr::null_mut();
        // SAFETY: valid installation, remote and cancellable.
        let ok = unsafe {
            flatpak_remote_set_disabled(remote.as_ptr(), 0);
            flatpak_installation_modify_remote(self.0.as_ptr(), remote.as_ptr(), cancellable(cancel), &mut e)
        };
        if ok != 0 { Ok(()) } else { Err(error(e)) }
    }

    /// Downloads the remote's AppStream files: whether they changed, and the folder they are in. (The
    /// `changed` libflatpak gives is not true when they did, so it is the folder's own link that says.)
    pub fn refresh(&self, name: &str, cancel: &gio::Cancellable) -> Result<(bool, PathBuf), glib::Error> {
        let remote = self.remote(name, cancel)?;
        // SAFETY: valid remote; the GFile is "transfer full".
        let dir: gio::File = unsafe { from_glib_full(flatpak_remote_get_appstream_dir(remote.as_ptr(), ptr::null())) };
        let dir = dir.path().unwrap_or_default();
        let before = std::fs::read_link(&dir).ok();
        let (mut e, mut changed) = (ptr::null_mut(), 0);
        // SAFETY: valid installation, NUL-terminated name, NULL arch (the default), valid out pointers.
        let ok = unsafe {
            flatpak_installation_update_appstream_sync(self.0.as_ptr(), c(name).as_ptr(), ptr::null(), &mut changed, cancellable(cancel), &mut e)
        };
        if ok == 0 {
            return Err(error(e));
        }
        Ok((changed != 0 || before != std::fs::read_link(&dir).ok(), dir))
    }
}

#[derive(Clone)]
pub struct Op {
    /// 0 install, 1 update, 2 bundle, 3 uninstall.
    pub kind: i32,
    pub reference: String,
    pub remote: String,
    pub commit: String,
    pub download: u64,
    pub on_disk: u64,
    pub skipped: bool,
    pub metadata: String,
    pub old_metadata: String,
}

fn key_file(p: *mut glib::ffi::GKeyFile) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a GKeyFile owned by the operation ("transfer none"); `from_glib_none` takes a reference.
    unsafe { glib::KeyFile::from_glib_none(p) }.to_data().to_string()
}

impl Op {
    fn of(o: &Object) -> Op {
        let p = o.as_ptr();
        // SAFETY: `p` is a live FlatpakTransactionOperation held by `o`.
        unsafe {
            Op {
                kind: flatpak_transaction_operation_get_operation_type(p),
                reference: text(flatpak_transaction_operation_get_ref(p)).unwrap_or_default(),
                remote: text(flatpak_transaction_operation_get_remote(p)).unwrap_or_default(),
                commit: text(flatpak_transaction_operation_get_commit(p)).unwrap_or_default(),
                download: flatpak_transaction_operation_get_download_size(p),
                on_disk: flatpak_transaction_operation_get_installed_size(p),
                skipped: flatpak_transaction_operation_get_is_skipped(p) != 0,
                metadata: key_file(flatpak_transaction_operation_get_metadata(p)),
                old_metadata: key_file(flatpak_transaction_operation_get_old_metadata(p)),
            }
        }
    }
}

pub struct Transaction(Object);

impl Transaction {
    pub fn new(installation: &Installation, cancel: &gio::Cancellable) -> Result<Transaction, glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid installation and cancellable.
        let p = unsafe { flatpak_transaction_new_for_installation(installation.0.as_ptr(), cancellable(cancel), &mut e) };
        if p.is_null() {
            return Err(error(e));
        }
        // SAFETY: "transfer full".
        Ok(Transaction(unsafe { Object::from_glib_full(p) }))
    }

    pub fn add_install(&self, remote: &str, reference: &str) -> Result<(), glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid transaction, NUL-terminated strings, no subpaths.
        let ok = unsafe { flatpak_transaction_add_install(self.0.as_ptr(), c(remote).as_ptr(), c(reference).as_ptr(), ptr::null(), &mut e) };
        if ok != 0 { Ok(()) } else { Err(error(e)) }
    }

    pub fn add_update(&self, reference: &str) -> Result<(), glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: as `add_install`; no subpaths and no fixed commit (the newest).
        let ok = unsafe { flatpak_transaction_add_update(self.0.as_ptr(), c(reference).as_ptr(), ptr::null(), ptr::null(), &mut e) };
        if ok != 0 { Ok(()) } else { Err(error(e)) }
    }

    pub fn add_uninstall(&self, reference: &str) -> Result<(), glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid transaction and NUL-terminated string.
        let ok = unsafe { flatpak_transaction_add_uninstall(self.0.as_ptr(), c(reference).as_ptr(), &mut e) };
        if ok != 0 { Ok(()) } else { Err(error(e)) }
    }

    /// The operations as they are now (after `ready`, the ones that will run), skipped ones too.
    pub fn operations(&self) -> Vec<Op> {
        // SAFETY: valid transaction. The list is "transfer full" and so are its elements, taken one by one
        // with `from_glib_full`; the list nodes are freed after.
        unsafe {
            let list = flatpak_transaction_get_operations(self.0.as_ptr());
            let mut out = Vec::new();
            let mut at = list;
            while !at.is_null() {
                let o = Object::from_glib_full((*at).data as *mut GObject);
                out.push(Op::of(&o));
                at = (*at).next;
            }
            glib::ffi::g_list_free(list);
            out
        }
    }

    pub fn run(&self, cancel: &gio::Cancellable) -> Result<(), glib::Error> {
        let mut e = ptr::null_mut();
        // SAFETY: valid transaction and cancellable; blocks this thread, signals come from it.
        let ok = unsafe { flatpak_transaction_run(self.0.as_ptr(), cancellable(cancel), &mut e) };
        if ok != 0 { Ok(()) } else { Err(error(e)) }
    }

    /// The transaction is ready: before the password is asked (`pre_auth`), `f` answers whether to go on.
    pub fn on_ready(&self, pre_auth: bool, f: impl Fn(&Transaction) -> bool + 'static) {
        self.0.connect_local(if pre_auth { "ready-pre-auth" } else { "ready" }, false, move |v| {
            let t = Transaction(v[0].get::<Object>().ok()?);
            Some(f(&t).to_value())
        });
    }

    /// A new operation starts, with its progress: `f(op's ref)` and, whenever the progress changes,
    /// `g(op's ref, percent)`.
    pub fn on_new_operation(&self, f: impl Fn(&Op) + 'static, g: impl Fn(&Op, u8) + Clone + 'static) {
        self.0.connect_local("new-operation", false, move |v| {
            let op = Op::of(&v[1].get::<Object>().ok()?);
            let progress = v[2].get::<Object>().ok()?;
            // SAFETY: valid FlatpakTransactionProgress held by `progress`.
            unsafe { flatpak_transaction_progress_set_update_frequency(progress.as_ptr(), 100) };
            f(&op);
            let g = g.clone();
            progress.connect_local("changed", false, move |v| {
                let p = v[0].get::<Object>().ok()?;
                // SAFETY: the signal's own object, a live FlatpakTransactionProgress.
                let percent = unsafe { flatpak_transaction_progress_get_progress(p.as_ptr()) };
                g(&op, percent.clamp(0, 100) as u8);
                None
            });
            None
        });
    }

    pub fn on_done(&self, f: impl Fn(&Op) + 'static) {
        self.0.connect_local("operation-done", false, move |v| {
            f(&Op::of(&v[1].get::<Object>().ok()?));
            None
        });
    }

    /// An operation failed: `f(op, error, non-fatal)` answers whether to go on with the others.
    pub fn on_operation_error(&self, f: impl Fn(&Op, &glib::Error, bool) -> bool + 'static) {
        self.0.connect_local("operation-error", false, move |v| {
            let op = Op::of(&v[1].get::<Object>().ok()?);
            let err = v[2].get::<glib::Error>().ok()?;
            // SAFETY: the signal's fourth argument is a GFlags value, which `g_value_get_flags` reads.
            let detail = unsafe { glib::gobject_ffi::g_value_get_flags(v[3].to_glib_none().0) };
            Some(f(&op, &err, detail & 1 != 0).to_value())
        });
    }

    /// The remote to take a runtime from when several have it: `f(for_ref, runtime_ref, remotes)` is an index, or -1.
    pub fn on_choose_remote(&self, f: impl Fn(&str, &[String]) -> i32 + 'static) {
        self.0.connect_local("choose-remote-for-ref", false, move |v| {
            let for_ref = v[1].get::<String>().ok()?;
            let remotes = v[3].get::<Vec<String>>().ok()?;
            Some(f(&for_ref, &remotes).to_value())
        });
    }

    /// `f(ref, reason, rebase)`: something to install or update is end of life.
    pub fn on_end_of_life(&self, f: impl Fn(&str, &str, &str) + 'static) {
        self.0.connect_local("end-of-lifed", false, move |v| {
            let get = |at: usize| v.get(at).and_then(|x: &Value| x.get::<Option<String>>().ok().flatten()).unwrap_or_default();
            f(&get(1), &get(2), &get(3));
            None
        });
    }

    /// `f(url)`: the transaction wants a remote that is not here. Never added: always answers no.
    pub fn on_new_remote(&self, f: impl Fn(&str) + 'static) {
        self.0.connect_local("add-new-remote", false, move |v| {
            let url = v.get(4).and_then(|x: &Value| x.get::<Option<String>>().ok().flatten()).unwrap_or_default();
            f(&url);
            Some(false.to_value())
        });
    }
}
