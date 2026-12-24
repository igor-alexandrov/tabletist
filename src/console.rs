//! `tabletist.com`, the console program a Windows release ships beside
//! `tabletist.exe`. A release `tabletist.exe` is a windowed program
//! (`src/main.rs`): a console neither shows what it writes nor waits for
//! it. This one is a console program, which a console runs first when
//! `tabletist` is typed (`.COM` comes before `.EXE` in `PATHEXT`): it runs
//! the commands itself, and opens the window by starting `tabletist.exe`.

fn main() -> std::process::ExitCode {
    tabletist::entrypoint::run_in_console()
}
