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
use tabletist_core::backend::Beginning;
use tabletist_core::paths::AppDirs;
use tabletist_core::secrets::Keyring;
use tabletist_core::service::Opening;

mod desktop;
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
    // As `tabletist` does: the link first of all, and an ordinary start.
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if let [word] = arguments.as_slice() {
        if word == tabletist_core::link::FLAG {
            return match tabletist_core::link::inherit() {
                Some(link) => desktop::run(&root, &dirs, Beginning::Attached(link, endpoint)),
                None => ExitCode::FAILURE,
            };
        }
        // What a window asks of the check, with the person there or not.
        if word == "check" || word == "authorize" {
            use tabletist_core::service::readiness::{authorize, check};
            let keyring = Keyring::start(store::FileStore::new(&root));
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            let said = runtime.block_on(async {
                match word == "check" {
                    true => serde_json::to_string(&check(&dirs, &keyring).await),
                    false => serde_json::to_string(&authorize(&dirs, &keyring).await),
                }
            });
            println!("{}", said.expect("an answer is JSON"));
            runtime.shutdown_background();
            return ExitCode::SUCCESS;
        }
        if word == "open" {
            return match tabletist_core::service::opening(endpoint, true) {
                Opening::There => ExitCode::SUCCESS,
                Opening::Here(beginning) => desktop::run(&root, &dirs, beginning),
            };
        }
    }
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
