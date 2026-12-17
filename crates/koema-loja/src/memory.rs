//! The memory a page leaves behind. The pictures of an app's page are big once decoded; glibc keeps
//! what was freed in its heaps (its limit for what is mapped alone grows with each free of a big
//! block), so the window stayed 200 MB fatter after ten pages. A moment after a page is left the
//! allocator is asked to give back what is free.

use std::{
    cell::RefCell,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use gtk4::{gio, glib};

unsafe extern "C" {
    fn malloc_trim(pad: usize) -> i32;
}

/// How long after the last page change the memory is given back: a person clicking through pages
/// asks for it once, when they stop.
const AFTER: Duration = if cfg!(test) { Duration::from_millis(60) } else { Duration::from_secs(2) };

/// How many times the memory was asked back.
pub static GIVEN_BACK: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static PENDING: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
}

/// Gives back what is free, on a thread of its own so the window never waits for it.
fn give_back() {
    GIVEN_BACK.fetch_add(1, Ordering::Relaxed);
    let _ = gio::spawn_blocking(|| {
        // SAFETY: `malloc_trim` only returns free memory to the system; it takes no pointer
        unsafe { malloc_trim(0) };
    });
}

/// A page was left: asks for the memory it freed back, once `AFTER` has passed without another.
pub fn after_leaving_a_page() {
    PENDING.with(|pending| {
        if let Some(old) = pending.borrow_mut().take() {
            old.remove();
        }
        *pending.borrow_mut() = Some(glib::timeout_add_local_once(AFTER, || {
            PENDING.with(|pending| pending.borrow_mut().take());
            give_back();
        }));
    });
}

/// The tests of the bin that run the main context (this one's and `opening`'s) take turns: they
/// share the thread-default context, and a closure made on one thread is not run on another.
#[cfg(test)]
pub static CONTEXT: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn run_for(time: Duration) {
        let end = std::time::Instant::now() + time;
        let context = glib::MainContext::default();
        while std::time::Instant::now() < end {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_memory_is_asked_back_once_after_a_run_of_pages_and_again_after_the_next() {
        let _turn = CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let before = GIVEN_BACK.load(Ordering::Relaxed);
        // ten pages one after the other: nothing yet, then once
        for _ in 0..10 {
            after_leaving_a_page();
            run_for(Duration::from_millis(10));
        }
        assert_eq!(GIVEN_BACK.load(Ordering::Relaxed), before);
        run_for(Duration::from_millis(300));
        assert_eq!(GIVEN_BACK.load(Ordering::Relaxed), before + 1);
        // nothing is asked while nothing happens
        run_for(Duration::from_millis(300));
        assert_eq!(GIVEN_BACK.load(Ordering::Relaxed), before + 1);
        after_leaving_a_page();
        run_for(Duration::from_millis(300));
        assert_eq!(GIVEN_BACK.load(Ordering::Relaxed), before + 2);
    }
}
