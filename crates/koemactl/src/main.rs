use std::{path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let socket = std::env::var_os("KOEMAWM_SOCKET").map(PathBuf::from);
    koemactl::run(
        &args,
        socket.as_deref(),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
    .into()
}
