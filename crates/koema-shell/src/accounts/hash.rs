//! The crypted hash AccountsService's `SetPassword` takes: it never gets the password itself, as
//! GNOME's own page does not give it. Made by libxcrypt (`libcrypt`, which glibc's own `passwd`,
//! PAM and `shadow` use on Arch), yescrypt (`$y$`), the system's default, with a random salt from
//! the kernel. The password is the caller's `&str`; this keeps no copy, and wipes the library's
//! work area, which held it.

use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};

#[link(name = "crypt")]
unsafe extern "C" {
    fn crypt_gensalt_rn(
        prefix: *const c_char,
        count: c_ulong,
        rbytes: *const c_char,
        nrbytes: c_int,
        output: *mut c_char,
        size: c_int,
    ) -> *mut c_char;
    fn crypt_rn(phrase: *const c_char, setting: *const c_char, data: *mut c_void, size: c_int)
    -> *mut c_char;
}

/// libxcrypt's `struct crypt_data` is 32 KiB; a work area twice that is always enough.
const WORK: usize = 64 * 1024;

/// The hash of `password` with a new salt, or `None` if it has a NUL or the library fails.
pub fn crypt(password: &str) -> Option<String> {
    let mut random = [0u8; 64];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").ok()?, &mut random).ok()?;
    let mut setting = [0 as c_char; 256];
    // SAFETY: the buffers are as long as the sizes passed; the prefix is a C string
    let made = unsafe {
        crypt_gensalt_rn(
            c"$y$".as_ptr(),
            0,
            random.as_ptr().cast(),
            random.len() as c_int,
            setting.as_mut_ptr(),
            setting.len() as c_int,
        )
    };
    if made.is_null() {
        return None;
    }
    let phrase = CString::new(password).ok()?;
    let mut work = vec![0u8; WORK];
    // SAFETY: `work` is the work area `crypt_rn` is told it is; `setting` was just made, NUL ended
    let hashed = unsafe {
        crypt_rn(
            phrase.as_ptr(),
            setting.as_ptr(),
            work.as_mut_ptr().cast(),
            WORK as c_int,
        )
    };
    let hash = (!hashed.is_null())
        // SAFETY: a non-null result is a NUL-ended string inside `work`
        .then(|| unsafe { CStr::from_ptr(hashed) }.to_string_lossy().into_owned())
        // the library's failure token starts with `*`
        .filter(|hash| hash.starts_with('$'));
    let mut bytes = phrase.into_bytes();
    bytes.fill(0);
    work.fill(0);
    std::hint::black_box((&bytes, &work));
    hash
}

/// Whether `hash` is the hash of `password` (for the tests).
pub fn verify(password: &str, hash: &str) -> bool {
    let (Ok(phrase), Ok(setting)) = (CString::new(password), CString::new(hash)) else {
        return false;
    };
    let mut work = vec![0u8; WORK];
    // SAFETY: as in `crypt`
    let again = unsafe {
        crypt_rn(
            phrase.as_ptr(),
            setting.as_ptr(),
            work.as_mut_ptr().cast(),
            WORK as c_int,
        )
    };
    // SAFETY: a non-null result is a NUL-ended string inside `work`
    !again.is_null() && unsafe { CStr::from_ptr(again) }.to_bytes() == hash.as_bytes()
}
