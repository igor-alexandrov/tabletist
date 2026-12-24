//! `tabletist-cli`: Tabletist's read-only command line without the app.

fn main() -> std::process::ExitCode {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().collect();
    tabletist_cli::standalone::main(&arguments)
}
