//! `tabletist` as the background service's process tests run it: the same
//! commands, answered by the same code, over a keyring in a file
//! (`store.rs`) and folders of the test's own. It reads the test's root
//! from its environment, which `tabletist` never does for a keyring: this
//! program is built only with the `service-fixture` feature, and is in no
//! release.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use tabletist_cli::commands::Sub;
use tabletist_cli::dispatch::{Built, build};
use tabletist_core::paths::AppDirs;
use tabletist_core::secrets::Keyring;

mod store;

#[derive(Debug, Parser)]
#[command(name = "tabletist", version, disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    command: Sub,
}

fn main() -> ExitCode {
    let Some(root) = std::env::var_os("TABLETIST_FIXTURE_ROOT").map(PathBuf::from) else {
        eprintln!("the fixture is given its folder in TABLETIST_FIXTURE_ROOT");
        return ExitCode::FAILURE;
    };
    let dirs = AppDirs::at(&root);
    let endpoint = dirs.agents_dir();
    match build(Cli::parse().command) {
        Built::Ask(mut invocation) => {
            invocation.endpoint.get_or_insert(endpoint);
            tabletist_core::cli::main(invocation)
        }
        Built::Done(code) => code,
        Built::Own(sub @ (Sub::Serve { .. } | Sub::Service { .. })) => {
            tabletist_core::service::main(sub, || tabletist_core::service::Setup {
                endpoint,
                keyring: Keyring::start(store::FileStore::new(&root)),
                dirs,
            })
        }
        Built::Own(Sub::Doctor { format, .. }) => {
            let format = format.map_or(tabletist_core::cli::Format::Json, Into::into);
            tabletist_core::cli::doctor::main(
                format,
                tabletist_core::cli::doctor::Places {
                    settings: dirs.settings_file(),
                    managed: dirs.managed.clone(),
                    endpoint,
                },
            )
        }
        Built::Own(_) => {
            eprintln!("the fixture does not answer that command");
            ExitCode::FAILURE
        }
    }
}
