use std::{path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // the second name is the one a session open since before the compositor was renamed gives
    let socket = ["KOEMA_COMP_SOCKET", "KOEMAWM_SOCKET"].into_iter().find_map(std::env::var_os).map(PathBuf::from);
    koemactl::run(
        &args,
        socket.as_deref(),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
    .into()
}
