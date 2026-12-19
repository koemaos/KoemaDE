//! Prints what the Loja's walk would do for each dependency named on the command line, asking the
//! system's own pacman and sync databases (read-only queries, as the person's user).

use std::sync::Arc;

use koema_loja::pacman::{Pacman, System};

fn main() {
    let pacman = Pacman::new(Arc::new(System::new("/usr/bin".into())), "/var/lib/pacman/sync".into());
    let deps: Vec<String> = std::env::args().skip(1).collect();
    let said = pacman.resolve(&deps);
    for dep in &deps {
        if said.satisfied.contains(dep) {
            println!("{dep}: satisfied by what is installed; nothing is picked or installed");
            continue;
        }
        match said.providers.get(dep).map(Vec::as_slice) {
            Some([pick, rest @ ..]) => println!("{dep}: pick {pick} (Trocar: {})", rest.join(", ")),
            Some([]) => println!("{dep}: no repository answers; goes to the AUR"),
            _ => println!("{dep}: not a valid dependency; never passed to pacman"),
        }
    }
}
