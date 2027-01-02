//! Command line, logging, and the native window.

pub(crate) use tabletist_cli::help;

use std::path::PathBuf;

use clap::{CommandFactory, Parser};

/// Command-line flags.
#[derive(Debug, Parser)]
#[command(
    name = "tabletist",
    version,
    about = "A native database client",
    disable_help_subcommand = true,
    after_help = help::after_help()
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Sub>,
    /// Log at debug level.
    #[arg(long)]
    pub verbose: bool,
    /// Run with sample data in a throwaway profile.
    #[arg(long)]
    pub demo: bool,
    /// With --demo: save a screenshot of the settled window to this PNG, then quit.
    #[arg(long, requires = "demo")]
    pub demo_shot: Option<PathBuf>,
    /// With --demo: the window's inner size, as WIDTHxHEIGHT.
    #[arg(long, requires = "demo", value_parser = parse_size)]
    pub demo_size: Option<[f32; 2]>,
    /// Started by an update's helper after a restart to install it: the
    /// windows of the last quit come back, whatever the launch setting
    /// says, with their SQL editors. Every later release accepts it.
    #[arg(long, hide = true)]
    pub relaunch: bool,
    /// Serve the command in this process from a profile your administrator
    /// provisioned, without the app: read-only.
    #[arg(long, global = true)]
    pub standalone: bool,
    /// With --standalone: the profile your administrator provisioned, by name.
    #[arg(long, global = true, value_name = "NAME", requires = "standalone")]
    pub profile: Option<String>,
}

// The commands, their flags and their help: shared with the standalone
// command line.
pub use tabletist_cli::commands::{Common, FormatArg, KindArg, ReportFormat, Sub};

/// The arguments, read by clap. Where those of `run`, `propose` or
/// `proposal` are wrong, what is said names the kind of mistake and none of what was typed: a word clap did
/// not expect there may be a value (`month=2026-12-01` without its
/// `--param`), and a value is the caller's to keep. Help, a version and
/// every other command's mistakes are clap's own words.
pub fn parse(arguments: &[std::ffi::OsString]) -> Cli {
    parse_with(Cli::command(), arguments)
}

/// The desktop's clap command as standalone mode says it, for
/// `tabletist --standalone`'s help and help as JSON: the commands teach
/// `tabletist --standalone --profile`, the refused ones say so, and the
/// window's flags, which it refuses, are not shown.
pub fn standalone_command() -> clap::Command {
    let mut command = help::standalone_command(Cli::command(), &help::invocation("tabletist"))
        .after_help(tabletist_cli::standalone::after_help());
    for flag in ["demo", "demo_shot", "demo_size", "verbose"] {
        command = command.mut_arg(flag, |arg| arg.hide(true));
    }
    command
}

/// [`parse`] with the clap command `program`: the desktop's, or its
/// standalone mode's ([`standalone_command`]), which take the same
/// arguments.
fn parse_with(program: clap::Command, arguments: &[std::ffi::OsString]) -> Cli {
    use clap::FromArgMatches;
    use clap::error::ErrorKind;
    let error = match program
        .clone()
        .try_get_matches_from(arguments)
        .and_then(|matches| Cli::from_arg_matches(&matches))
    {
        Ok(cli) => return cli,
        Err(error) => error,
    };
    let said_by_clap = matches!(
        error.kind(),
        ErrorKind::DisplayHelp
            | ErrorKind::DisplayVersion
            | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    );
    let Some(command) =
        tabletist_cli::commands::keeps_values(&program, arguments).filter(|_| !said_by_clap)
    else {
        error.exit();
    };
    eprintln!(
        "{}",
        tabletist_cli::commands::redacted("tabletist", error.kind(), command)
    );
    std::process::exit(i32::from(crate::cli::exit::USAGE));
}

/// Whether `sub` would look at, or change, the person's own service, login
/// or keyring: a demo's profile is a throwaway, and has none of them.
fn not_in_a_demo(sub: &Sub) -> bool {
    matches!(
        sub,
        Sub::Serve { .. } | Sub::Service { .. } | Sub::Doctor { .. }
    )
}

/// Runs a command of `tabletist`'s own, before the logger, the settings
/// and the window: none of them is needed, and stdout is the answer's.
fn command(sub: Sub, demo: bool) -> std::process::ExitCode {
    use tabletist_cli::dispatch::{Built, build};
    if demo && not_in_a_demo(&sub) {
        return crate::cli::failed(
            tabletist_cli::dispatch::format_of(&sub),
            &crate::cli::Failed::new(
                "invalid_arguments",
                "A demo has no background service and no programs to look at: run this without \
                 --demo.",
            ),
        );
    }
    let sub = match build(sub) {
        Built::Ask(invocation) => return crate::cli::main(invocation),
        Built::Done(code) => return code,
        Built::Own(sub) => sub,
    };
    match sub {
        Sub::Mcp { endpoint } => {
            help::mcp_notice();
            crate::relay::main(endpoint)
        }
        Sub::Help { command, json } => help::main(Cli::command(), command.as_deref(), json),
        Sub::Doctor { format, endpoint } => {
            let format = format.map(Into::into).unwrap_or_else(|| {
                use std::io::IsTerminal;
                crate::cli::Format::default_for(std::io::stdout().is_terminal())
            });
            let mut places = crate::cli::doctor::Places::discover();
            if let Some(endpoint) = endpoint {
                places.endpoint = endpoint;
                // Of a test's own: the person's keyring and the system's
                // record of start at login are not looked at.
                #[cfg(any(unix, windows))]
                {
                    places.own = None;
                }
            }
            crate::cli::doctor::main(format, places)
        }
        Sub::Completions { shell } => {
            let mut stdout = std::io::stdout();
            clap_complete::generate(shell, &mut Cli::command(), "tabletist", &mut stdout);
            std::process::ExitCode::SUCCESS
        }
        #[cfg(any(unix, windows))]
        sub @ (Sub::Serve { .. } | Sub::Service { .. }) => crate::service::main(
            sub,
            || {
                let dirs = AppDirs::discover();
                crate::service::Setup {
                    endpoint: dirs.agents_dir(),
                    dirs,
                    keyring: crate::secrets::Keyring::native(),
                }
            },
            crate::startup::login::Login::native,
        ),
        // `build` asks every other command.
        other => crate::cli::failed(
            tabletist_cli::dispatch::format_of(&other),
            &crate::cli::Failed::new("internal", "That command is not asked here."),
        ),
    }
}

/// Whether `arguments` ask for standalone mode: `--standalone` anywhere
/// before a `--`. Read before anything else, so that an update's flags
/// beside it are clap's to refuse, never the updater's to act on.
pub fn asks_standalone(arguments: &[std::ffi::OsString]) -> bool {
    arguments
        .iter()
        .skip(1)
        .take_while(|word| *word != "--")
        .any(|word| word == "--standalone")
}

/// Runs a command in standalone mode (design §2): refused, as clap refuses
/// a conflict, beside the window's flags or with no command, before
/// anything is read.
fn standalone(cli: Cli) -> std::process::ExitCode {
    use clap::error::ErrorKind;
    let window = [
        ("--demo", cli.demo),
        ("--demo-shot", cli.demo_shot.is_some()),
        ("--demo-size", cli.demo_size.is_some()),
        ("--relaunch", cli.relaunch),
        ("--verbose", cli.verbose),
    ];
    if let Some((flag, _)) = window.iter().find(|(_, given)| *given) {
        standalone_command()
            .error(
                ErrorKind::ArgumentConflict,
                format!("the argument '--standalone' cannot be used with '{flag}'"),
            )
            .exit();
    }
    let Some(sub) = cli.command else {
        standalone_command()
            .error(
                ErrorKind::MissingSubcommand,
                "--standalone needs a command: it never opens the window",
            )
            .exit();
    };
    match sub {
        Sub::Help { command, json } => {
            help::main_in(standalone_command(), command.as_deref(), json, true)
        }
        // The program's own script, which serves both its modes: the
        // desktop's commands, and `--standalone` among its options.
        Sub::Completions { shell } => {
            let mut stdout = std::io::stdout();
            clap_complete::generate(shell, &mut Cli::command(), "tabletist", &mut stdout);
            std::process::ExitCode::SUCCESS
        }
        sub => tabletist_cli::standalone::serve(standalone_command(), cli.profile, sub),
    }
}

fn parse_size(text: &str) -> Result<[f32; 2], String> {
    let (width, height) = text
        .split_once('x')
        .ok_or_else(|| format!("expected WIDTHxHEIGHT, got {text:?}"))?;
    let parse = |part: &str| {
        part.trim()
            .parse::<f32>()
            .map_err(|_| format!("not a number: {part:?}"))
    };
    Ok([parse(width)?, parse(height)?])
}

use crate::app::App;
use crate::paths::AppDirs;
use crate::settings::Settings;

/// The Wayland app-id and X11 WM class, matching the `.desktop` file so
/// Hyprland window rules and launchers find the window.
pub const APP_ID: &str = "dev.tabletist.Tabletist";

/// Runs the app, and tells the user why when it cannot start. A release
/// build on Windows has no console, and an app launched from a menu has no
/// terminal, so stderr alone would be a silent exit.
pub fn run() -> std::process::ExitCode {
    // Standalone mode is asked for before the updater is: never an update's
    // helper, never a relaunch, and an update's flag beside it is an
    // argument clap does not know (design §2).
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if asks_standalone(&arguments) {
        return standalone(parse_with(standalone_command(), &arguments));
    }
    // A window the background service opens: this one argument, and the
    // link to it on the standard input. Taken before anything else is
    // started or run, and never an updater's helper.
    #[cfg(any(unix, windows))]
    if let [_, flag] = arguments.as_slice()
        && flag == crate::link::FLAG
    {
        let Some(link) = crate::link::inherit() else {
            // No dialog: nobody asked for a window.
            eprintln!(
                "tabletist: {} is for the background service",
                crate::link::FLAG
            );
            return std::process::ExitCode::FAILURE;
        };
        // No dialog here either: the service says that no window came up.
        return match attached(link, &arguments) {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{}", startup_error_message(&error));
                log::error!("{}", startup_error_message(&error));
                std::process::ExitCode::FAILURE
            }
        };
    }
    // First of all: `--apply-update <job>` makes this process an update's
    // helper, which installs it and exits. Otherwise the receipt or the
    // error an update's relaunch carries is taken out of the arguments
    // before clap reads them (`crate::update`).
    let launch = fastframe_update::intercept(&crate::update::CONFIG);
    let cli = parse(&launch.arguments);
    // Never reached past the scan above; refused all the same.
    if cli.standalone {
        return standalone(cli);
    }
    // Before the logger, the settings and the window: the relay writes
    // nothing but the protocol to stdout and shows no dialog, and a
    // command writes nothing but its answer.
    let cli = match cli.command {
        Some(sub) => return command(sub, cli.demo),
        None => cli,
    };
    #[cfg(any(unix, windows))]
    let service = match beside(&cli, &launch) {
        crate::service::Opening::There => return std::process::ExitCode::SUCCESS,
        crate::service::Opening::Here(beginning) => beginning,
    };
    opened(main_beside(
        cli,
        launch,
        #[cfg(any(unix, windows))]
        service,
    ))
}

/// What an ordinary start finds of a background service. A demo has its own
/// folders, and no service.
#[cfg(any(unix, windows))]
fn beside(cli: &Cli, launch: &fastframe_update::Launch) -> crate::service::Opening {
    use crate::service::Opening;
    if cli.demo {
        return Opening::Here(crate::backend::Beginning::Embedded);
    }
    // One that asks for something of its own is not another's to open.
    let plain = launch.arguments.len() <= 1 && launch.receipt.is_none();
    crate::service::opening(AppDirs::discover().agents_dir(), plain)
}

/// The window of a desktop the service started. The flag goes no further:
/// a restart of this window is an ordinary start.
#[cfg(any(unix, windows))]
fn attached(link: crate::link::Inherited, arguments: &[std::ffi::OsString]) -> anyhow::Result<()> {
    let plain = arguments.get(..1).unwrap_or_default().to_vec();
    let cli = parse(&plain);
    let launch = fastframe_update::Launch {
        arguments: plain,
        receipt: None,
        error: None,
        failure: None,
    };
    let dir = AppDirs::discover().agents_dir();
    main_beside(cli, launch, crate::backend::Beginning::Attached(link, dir))
}

fn opened(result: anyhow::Result<()>) -> std::process::ExitCode {
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            report_startup_error(&error);
            std::process::ExitCode::FAILURE
        }
    }
}

/// Runs `tabletist.com`, the console program beside a Windows release's
/// windowed one (`src/console.rs`): a command here, in the console it was
/// typed in, which waits for it and takes its exit code; anything else
/// opens the window, from `tabletist.exe` beside it, with the same
/// arguments. `--help` and `--version` are clap's, and print here.
pub fn run_in_console() -> std::process::ExitCode {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if asks_standalone(&arguments) {
        return standalone(parse_with(standalone_command(), &arguments));
    }
    let cli = parse(&arguments);
    match cli.command {
        Some(sub) => command(sub, cli.demo),
        None => open_the_window(arguments.get(1..).unwrap_or_default()),
    }
}

/// The windowed program beside the console program at `console`:
/// `tabletist.exe` beside `tabletist.com`.
pub fn windowed_program(console: &std::path::Path) -> PathBuf {
    console.with_file_name(format!("tabletist{}", std::env::consts::EXE_SUFFIX))
}

/// Starts the windowed program with `arguments`, and leaves it running.
fn open_the_window(arguments: &[std::ffi::OsString]) -> std::process::ExitCode {
    use std::process::{Command, ExitCode, Stdio};
    let this = match std::env::current_exe() {
        Ok(this) => this,
        Err(error) => {
            eprintln!("tabletist: could not find where this program is: {error}");
            return ExitCode::FAILURE;
        }
    };
    let window = windowed_program(&this);
    // Never itself, which would start itself again and again.
    if window == this {
        eprintln!("tabletist: no windowed program beside {}", this.display());
        return ExitCode::FAILURE;
    }
    let started = Command::new(&window)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "tabletist: could not start the window from {}: {error}",
                window.display()
            );
            ExitCode::FAILURE
        }
    }
}

/// The text of the startup error dialog, with every cause in the chain.
pub fn startup_error_message(error: &anyhow::Error) -> String {
    format!("Tabletist could not start: {error:#}")
}

/// Logs the error and shows it in a native dialog. rfd's message dialog
/// needs no running event loop, so it works after eframe gave up.
fn report_startup_error(error: &anyhow::Error) {
    let message = startup_error_message(error);
    // The logger prints to stderr too; before it is up, print directly.
    if log::max_level() == log::LevelFilter::Off {
        eprintln!("{message}");
    } else {
        log::error!("{message}");
    }
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Tabletist")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

pub fn main(cli: Cli, launch: fastframe_update::Launch) -> anyhow::Result<()> {
    main_beside(
        cli,
        launch,
        #[cfg(any(unix, windows))]
        crate::backend::Beginning::Embedded,
    )
}

fn main_beside(
    cli: Cli,
    launch: fastframe_update::Launch,
    #[cfg(any(unix, windows))] service: crate::backend::Beginning,
) -> anyhow::Result<()> {
    // Demo runs use a throwaway profile: their settings, connections and
    // secrets are never the user's. Like any start they take the desktop's
    // theme and font (and, installed from a package, set up its Omarchy
    // theme as a first start does). The profile lives until the window
    // closes and is removed when `main` returns.
    let demo_root = if cli.demo {
        Some(demo_profile()?)
    } else {
        None
    };
    let dirs = match &demo_root {
        Some(root) => AppDirs::at(root.path()),
        None => AppDirs::discover(),
    };
    // Files connections: the readers DuckDB installs (Excel's) are kept in
    // the app's own folder, and a path under the home folder is shown with
    // `~`, found once here and never in a frame.
    tabletist_db::set_extension_directory(dirs.duckdb_extensions_dir());
    tabletist_db::files::set_home(dirs.home.clone());
    let mut logging = fastframe_log::Logging::new("tabletist", env!("CARGO_PKG_VERSION"))
        .filter(log_filter(cli.verbose))
        .redact(without_agents_words);
    // fastframe-log would create the log's folder itself, but with default
    // permissions; made here first, it is private to the user.
    if let Err(error) = dirs.ensure() {
        eprintln!("could not create {}: {error}", dirs.state.display());
    }
    if !cli.demo {
        logging = logging.file(dirs.log_file()).panic_log(dirs.panic_log());
    }
    logging.init()?;
    for line in rollback_lines(&launch) {
        log::error!("{line}");
    }
    let update_receipt = launch.receipt;
    // What the helper starts the next version with, but the program's
    // name.
    let launch_arguments: Vec<String> = launch
        .arguments
        .iter()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let relaunched = cli.relaunch && !cli.demo;

    let settings = Settings::load(&dirs);
    let demo = cli.demo;
    let follow_desktop = follows_desktop(&cli);
    let shot = cli.demo_shot.clone().map(Shot::new);
    eframe::run_native(
        "Tabletist",
        native_options(cli.demo_size, !demo),
        Box::new(move |cc| {
            let repaint = cc.egui_ctx.clone();
            #[cfg(any(unix, windows))]
            let embedded = matches!(service, crate::backend::Beginning::Embedded);
            let backend = crate::backend::Backend::start_as(
                crate::backend::Waker::new(move || repaint.request_repaint()),
                keyring_for(demo),
                #[cfg(any(unix, windows))]
                service,
            );
            let mut app = match relaunched {
                true => App::relaunched(dirs, settings, backend),
                false => App::new(dirs, settings, backend),
            };
            app.launch_arguments = launch_arguments;
            #[cfg(any(unix, windows))]
            if !embedded {
                app.found_service();
            }
            app.attach(&cc.egui_ctx, follow_desktop);
            app.keep_scripts();
            // Not for a demo: its profile and its keyring are throwaway.
            if !demo {
                app.serve_agents();
                #[cfg(any(unix, windows))]
                app.starts_at_login(crate::startup::login::Login::native);
            }
            if demo {
                demo_setup(&mut app);
            } else {
                // Not for a demo either: it checks only when asked.
                app.watch_updates();
            }
            // The menu bar is up by now: winit builds its own before the
            // window, and this one takes its place.
            let menu = crate::menu::Bar::attach(cc, &app, &cc.egui_ctx);
            if menu.is_none() && crate::menu::Platform::current().is_some() {
                log::warn!("the menu bar could not be attached");
            }
            Ok(Box::new(Window {
                app,
                shot,
                demo,
                update_receipt,
                #[cfg(any(unix, windows))]
                tells: !embedded,
                #[cfg(target_os = "macos")]
                title_bar: None,
                menu,
            }))
        }),
    )
    .map_err(|error| anyhow::anyhow!("could not open the window: {error}"))
}

/// Whether the window takes the desktop's theme and font: a demo does, to
/// show the app as it looks there, but a demo's screenshot does not, so the
/// picture does not change with them. It still takes the system's light or
/// dark, as every start does.
fn follows_desktop(cli: &Cli) -> bool {
    cli.demo_shot.is_none()
}

/// The keyring for saved passwords. Demo runs keep secrets in memory, so a
/// throwaway profile never reads or writes the user's OS keyring.
fn keyring_for(demo: bool) -> crate::secrets::Keyring {
    if demo {
        crate::secrets::Keyring::memory()
    } else {
        crate::secrets::Keyring::native()
    }
}

/// A fresh directory under the system temp dir for a demo profile. The name
/// is random and the directory is created exclusively (0700 on Unix), so a
/// directory someone else prepared in a shared temp dir is never reused. It
/// is removed when dropped.
fn demo_profile() -> anyhow::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("tabletist-demo-");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    Ok(builder.tempdir()?)
}

/// Fills a demo profile: the shared SQLite fixture as a saved "Demo"
/// connection, connected in the first tab with the users table open.
pub fn demo_setup(app: &mut App) {
    let path = app.dirs.state.join("demo.sqlite");
    if let Err(error) = std::fs::create_dir_all(&app.dirs.state) {
        log::error!("could not create the demo profile: {error}");
        return;
    }
    if !path.exists()
        && let Err(error) = tabletist_db::fixtures::write_sqlite_demo(&path)
    {
        log::error!("could not write the demo database: {error}");
        return;
    }
    let saved = crate::connections::SavedConnection {
        id: crate::connections::ConnectionId::new(),
        name: "Demo".into(),
        group: None,
        environment: crate::env::Environment::Dev,
        read_only: None,
        password: crate::connections::PasswordMode::None,
        ssh_secret: crate::connections::PasswordMode::None,
        password_command: Vec::new(),
        spec: tabletist_db::ConnectSpec::sqlite(&path),
        agents: Default::default(),
    };
    let conn = saved.id.clone();
    app.connections.upsert(saved);
    let tab = app.active_tab_id();
    app.apply(crate::model::Action::Connect { tab, conn });
    if let Some(workspace) = app.workspace_mut(tab) {
        workspace.pending_open = Some((
            tabletist_db::ObjectRef::new("main", "users"),
            tabletist_db::ObjectKind::Table,
        ));
    }
}

pub fn native_options(size: Option<[f32; 2]>, persist: bool) -> eframe::NativeOptions {
    let viewport = egui::ViewportBuilder::default()
        .with_title("Tabletist")
        .with_app_id(APP_ID)
        .with_inner_size(size.unwrap_or([1280.0, 800.0]))
        .with_min_inner_size([720.0, 480.0]);
    // The window, taskbar and Dock icon. macOS gets the plate on Apple's icon
    // grid, the same art as the bundle's .icns: eframe hands this icon to
    // setApplicationIconImage, and a binary run outside Tabletist.app (cargo
    // run) has no .icns, so without it the Dock shows the generic "exec" icon.
    let png: &[u8] = if cfg!(target_os = "macos") {
        include_bytes!("../packaging/macos/icon-1024.png")
    } else {
        include_bytes!("../assets/icon/tabletist-256.png")
    };
    let viewport = match eframe::icon_data::from_png_bytes(png) {
        Ok(icon) => viewport.with_icon(icon),
        Err(error) => {
            log::warn!("could not load the window icon: {error}");
            viewport
        }
    };
    // macOS: no separate title strip. The connection bar sits in the title
    // bar next to the window buttons, as Safari's tabs do.
    let viewport = if cfg!(target_os = "macos") {
        viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
    } else {
        viewport
    };
    eframe::NativeOptions {
        viewport,
        persist_window: persist,
        ..Default::default()
    }
}

/// A pending --demo-shot: when to take it and where to write it.
struct Shot {
    path: PathBuf,
    due: std::time::Instant,
    asked: bool,
    /// The frame read back, put here by egui's screenshot callback.
    taken: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>>>,
}

impl Shot {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            // Enough frames for fonts, icons and (later) demo queries to land.
            due: std::time::Instant::now() + std::time::Duration::from_millis(1500),
            asked: false,
            taken: Default::default(),
        }
    }
}

struct Window {
    app: App,
    shot: Option<Shot>,
    demo: bool,
    /// Set when an update's helper started this version. Confirmed once
    /// the first frame is painted: until then the helper stands ready to
    /// put the previous version back.
    update_receipt: Option<fastframe_update::Receipt>,
    /// A service waits to hear that the first frame is painted.
    #[cfg(any(unix, windows))]
    tells: bool,
    /// macOS: the window whose unified title bar the tabs share, once it
    /// exists.
    #[cfg(target_os = "macos")]
    title_bar: Option<crate::macos::UnifiedTitleBar>,
    /// The menu bar, where the platform has one.
    menu: Option<crate::menu::Bar>,
}

impl Window {
    fn drive_shot(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.shot.as_mut() else {
            return;
        };
        ctx.request_repaint();
        if !shot.asked && std::time::Instant::now() >= shot.due {
            let taken = shot.taken.clone();
            ctx.request_screenshot(move |image| {
                *taken
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(image);
            });
            shot.asked = true;
        }
        let taken = shot
            .taken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(image) = taken else {
            return;
        };
        let [width, height] = image.resolution().map(|side| side as u32);
        let pixels: Vec<u8> = image
            .pixels()
            .iter()
            .flat_map(|pixel| pixel.to_srgba_unmultiplied())
            .collect();
        match ::image::RgbaImage::from_raw(width, height, pixels) {
            Some(buffer) => match buffer.save(&shot.path) {
                Ok(()) => log::info!("wrote {width}x{height} to {}", shot.path.display()),
                Err(error) => log::error!("could not write {}: {error}", shot.path.display()),
            },
            None => log::error!("the frame buffer did not match {width}x{height}"),
        }
        self.shot = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for Window {
    fn persist_egui_memory(&self) -> bool {
        !self.demo
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        // Before the frame's `logic`: a key a menu took goes back into
        // this frame's input.
        if let Some(menu) = &mut self.menu {
            menu.input(raw, &self.app);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let clicks = self
            .menu
            .as_mut()
            .map(crate::menu::Bar::clicks)
            .unwrap_or_default();
        for item in clicks {
            match crate::menu::window_command(item) {
                Some(command) => {
                    ctx.send_viewport_cmd(command);
                    // A paste lands in the next frame's input.
                    ctx.request_repaint();
                }
                None => self.app.choose(item),
            }
        }
        self.app.logic(ctx);
        self.drive_shot(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // What is open, for the next launch.
        self.app.save_session();
        // And the SQL editors, with what was typed since the last write.
        self.app.save_scripts();
        // And them for the copy that starts, where the quit installs an
        // update.
        self.app.save_relaunch();
        // Connections and known hosts saved just before quitting still land,
        // and the library, descriptions and approvals being written, with
        // what approvals waited behind them.
        self.app.flush_at_exit(std::time::Duration::from_secs(5));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        {
            if self.title_bar.is_none() {
                self.title_bar = crate::macos::UnifiedTitleBar::attach();
            }
            if let Some(title_bar) = &self.title_bar {
                self.app.titlebar = title_bar.measure();
            }
        }
        self.app.frame_ui(ui);
        #[cfg(any(unix, windows))]
        if self.tells {
            if ui.ctx().cumulative_frame_nr() == 0 {
                ui.ctx().request_repaint();
            } else {
                self.tells = false;
                self.app.painted();
            }
        }
        // The first frame is painted, and the window shown, before the
        // second runs: then tell the update's helper this version started,
        // so it keeps it. Off the interface thread, as the receipt asks.
        if self.update_receipt.is_some() && ui.ctx().cumulative_frame_nr() == 0 {
            ui.ctx().request_repaint();
        } else if let Some(receipt) = self.update_receipt.take() {
            std::thread::spawn(move || {
                if let Err(error) = receipt.acknowledge() {
                    log::error!("could not confirm the update: {error:#}");
                }
            });
        }
        #[cfg(target_os = "macos")]
        if let Some(title_bar) = &self.title_bar {
            let zoom = ui.ctx().zoom_factor();
            title_bar.place_buttons(crate::ui::window_buttons_line(&self.app, zoom) * zoom);
        }
        // After the frame's actions (`frame_ui` applies them): what is
        // enabled now, and the keys if the keymap or the look changed.
        if let Some(menu) = &mut self.menu {
            menu.sync(&self.app);
        }
    }
}

/// What the log says when the helper put the previous version back: this
/// one. The next run shows the message in the window; until then the log
/// has it, with the step that failed and why, which only the log keeps. A
/// helper older than fastframe 0.15.5 sends the message alone.
fn rollback_lines(launch: &fastframe_update::Launch) -> Vec<String> {
    let message = launch.error.iter().cloned();
    let failure = launch
        .failure
        .iter()
        .map(|failure| format!("the update failed: {failure}"));
    message.chain(failure).collect()
}

/// What the app's log takes, at its usual level and at `--verbose`.
///
/// Never a line of the MCP server's SDK (`rmcp`, and `tracing`, which
/// writes lines of its own for the SDK's spans), of `sqlparser`, which
/// reads an agent's statement, or of `tokio_postgres`, which writes the
/// statement it runs and its values at debug, and a server's notice at
/// info, or of `ureq_proto`, which writes a request's and an answer's bytes
/// at trace, ClickHouse's password among them: they write what a client
/// sent, or what its statement made the server say, and `tabletist.log`
/// holds none of that (`AGENTS.md`). `RUST_LOG`, where it is set, takes the
/// filter's place as a whole: [`without_agents_words`] is what holds then.
fn log_filter(verbose: bool) -> &'static str {
    match verbose {
        true => {
            "info,tabletist=debug,tabletist_db=debug,rmcp=off,tracing=off,sqlparser=off,tokio_postgres=off,ureq_proto=off"
        }
        false => {
            "warn,tabletist=info,rmcp=off,tracing=off,sqlparser=off,tokio_postgres=off,ureq_proto=off"
        }
    }
}

/// The crates whose lines can hold what an agent sent, or a password
/// (`ureq_proto`). `mysql_async` writes no line of its own: its spans are
/// behind a feature that is not built.
const AGENTS_WORDS: [&str; 5] = [
    "rmcp",
    "tracing",
    "sqlparser",
    "tokio_postgres",
    "ureq_proto",
];

/// A line of one of [`AGENTS_WORDS`] without its words, for when a
/// `RUST_LOG` lets it through: that the line was there, and nothing of it.
fn without_agents_words(
    record: &log::Record<'_>,
    _message: &str,
) -> Option<std::borrow::Cow<'static, str>> {
    let target = record.target();
    let theirs = AGENTS_WORDS
        .iter()
        .any(|crate_name| target == *crate_name || target.starts_with(&format!("{crate_name}::")));
    theirs.then_some(std::borrow::Cow::Borrowed(
        "(a line left out: it can hold what an agent sent)",
    ))
}

#[cfg(test)]
mod tests {
    /// Both programs ask this before anything of the person's is made or
    /// read. Nothing is run here.
    #[test]
    fn a_demo_has_no_service_no_login_and_no_doctor() {
        use clap::Parser;
        let refused = |words: &str| {
            let cli = super::Cli::try_parse_from(words.split(' ')).unwrap();
            assert!(cli.demo);
            super::not_in_a_demo(&cli.command.unwrap())
        };
        for word in [
            "start",
            "status",
            "stop",
            "restart",
            "install",
            "enable",
            "disable",
            "uninstall",
        ] {
            assert!(refused(&format!("tabletist --demo service {word}")));
        }
        assert!(refused("tabletist --demo serve"));
        assert!(refused("tabletist --demo serve --at-login"));
        assert!(refused("tabletist --demo doctor"));
        assert!(!refused("tabletist --demo completions zsh"));
    }

    /// The desktop's help as JSON is what it was before the command line
    /// moved into `tabletist-cli` (captured from `tabletist help --json`
    /// and `tabletist help <command> --json` of 71606dba), but for the
    /// `standalone` key each command gained, and the version, which each
    /// release moves.
    #[test]
    fn the_desktop_help_is_what_it_was_but_standalone_mode() {
        use serde_json::Value as Json;
        // What standalone mode added: each command's `standalone` key, and
        // the two global options every command now lists.
        // The flags of Phase 4.5, and the examples that show them.
        fn since(item: &Json) -> bool {
            const FLAGS: [&str; 3] = ["--compact", "--investigation", "--reference"];
            // The one example of ClickHouse's own placeholders.
            const TYPED: &str = "tabletist query Events 'SELECT count() FROM views \
                                 WHERE id = {p1:UInt64}' --params '[42]'";
            let said = item.as_str().or_else(|| item.get("long")?.as_str());
            said.is_some_and(|said| said == TYPED || FLAGS.iter().any(|flag| said.contains(flag)))
        }
        fn kept(mut value: Json) -> Json {
            fn without(value: &mut Json) {
                match value {
                    Json::Object(map) => {
                        map.remove("standalone");
                        map.remove("version");
                        // A command with no option of its own now has the
                        // global two: its usage says `[OPTIONS]`.
                        if let Some(Json::String(usage)) = map.get_mut("usage") {
                            *usage = usage.replace(" [OPTIONS]", "");
                        }
                        map.values_mut().for_each(without);
                    }
                    Json::Array(items) => {
                        items.retain(|item| {
                            !matches!(
                                item.get("long").and_then(Json::as_str),
                                Some("--standalone" | "--profile")
                            ) && !since(item)
                        });
                        items.iter_mut().for_each(without);
                    }
                    _ => {}
                }
            }
            without(&mut value);
            value
        }
        let mut cli = super::Cli::command();
        cli.build();
        // The commands for Redis came after: every other is as it was.
        const SINCE: [&str; 3] = ["keys", "inspect", "ttl"];
        let mut program = help::program_json(&cli);
        let listed = program["commands"].as_array_mut().unwrap();
        let before = listed.len();
        listed.retain(|command| !SINCE.contains(&command["name"].as_str().unwrap()));
        assert_eq!(before - listed.len(), SINCE.len());
        assert_eq!(program["version"], env!("CARGO_PKG_VERSION"));
        let base: Json = serde_json::from_str(include_str!(
            "../crates/tabletist-cli/tests/fixtures/help-desktop.json"
        ))
        .unwrap();
        assert_eq!(kept(program), kept(base));
        let commands =
            include_str!("../crates/tabletist-cli/tests/fixtures/help-desktop-commands.tsv");
        let mut seen = 0;
        for line in commands.lines().map(|line| line.trim_end_matches('\r')) {
            let (name, json) = line.split_once('\t').unwrap();
            let found = cli
                .get_subcommands()
                .find(|sub| sub.get_name() == name)
                .unwrap();
            let base: Json = serde_json::from_str(json).unwrap();
            assert_eq!(
                kept(help::command_json("tabletist", found)),
                kept(base),
                "{name}"
            );
            seen += 1;
        }
        assert_eq!(
            seen + SINCE.len(),
            cli.get_subcommands()
                .filter(|sub| !sub.is_hide_set())
                .count()
        );
    }

    use super::*;

    /// `tabletist --standalone`'s help, on each path: its examples begin
    /// `tabletist --standalone --profile` and parse, the commands it
    /// refuses say so, its doctor runs here alone, and the window's flags,
    /// which it refuses, are not shown. Plain `tabletist` keeps its own
    /// (the test above).
    #[test]
    fn the_standalone_help_teaches_standalone_mode() {
        let mut command = standalone_command();
        command.build();
        let top = command.render_long_help().to_string();
        for hidden in ["--demo", "--verbose"] {
            assert!(!top.contains(hidden), "{hidden}");
        }
        assert!(
            top.contains("3 profile, policy or audit log unavailable"),
            "{top}"
        );
        assert!(!top.contains("opens its window"), "{top}");
        let json = help::program_json_in(&command, true);
        let mut examples = 0;
        for entry in json["commands"].as_array().unwrap() {
            let name = entry["name"].as_str().unwrap();
            let text = entry.to_string();
            assert!(!text.contains("running Tabletist"), "{name}: {text}");
            assert!(!text.contains("Bookshop · "), "{name}: {text}");
            if ["mcp", "propose", "proposal", "keys", "inspect", "ttl"].contains(&name) {
                assert!(entry["examples"].as_array().unwrap().is_empty(), "{name}");
                continue;
            }
            for example in entry["examples"].as_array().unwrap() {
                let example = example.as_str().unwrap();
                assert!(
                    example.starts_with(&format!("tabletist --standalone --profile ci {name}")),
                    "{example}"
                );
                let line = example.split(" < ").next().unwrap();
                let words = shell_words(line);
                if let Err(error) = standalone_command().try_get_matches_from(&words) {
                    panic!("{example}: {error}");
                }
                examples += 1;
            }
        }
        assert!(examples >= 20, "{examples}");
        let doctor = command
            .find_subcommand_mut("doctor")
            .unwrap()
            .render_long_help()
            .to_string();
        assert!(doctor.contains("asks no app"), "{doctor}");
        // The same arguments parse as the desktop's.
        let cli = parse_with(
            standalone_command(),
            &[
                "tabletist",
                "--standalone",
                "--profile",
                "ci",
                "connections",
            ]
            .map(Into::into),
        );
        assert!(cli.standalone);
        assert_eq!(cli.profile.as_deref(), Some("ci"));
    }

    /// The words of an example: single quotes, nothing else.
    fn shell_words(line: &str) -> Vec<String> {
        let mut words = vec![String::new()];
        let mut quoted = false;
        for c in line.chars() {
            match c {
                '\'' => quoted = !quoted,
                ' ' if !quoted => words.push(String::new()),
                c => words.last_mut().unwrap().push(c),
            }
        }
        words.retain(|word| !word.is_empty());
        words
    }

    #[test]
    fn a_run_is_found_past_options_and_their_values() {
        let runs = |words: &[&str]| {
            let arguments: Vec<std::ffi::OsString> = std::iter::once("tabletist")
                .chain(words.iter().copied())
                .map(Into::into)
                .collect();
            tabletist_cli::commands::runs(&super::Cli::command(), &arguments)
        };
        assert!(runs(&["run", "Shop", "q"]));
        // The value of an option before it is not the command.
        assert!(runs(&[
            "--demo-shot",
            "shot.png",
            "run",
            "Shop",
            "q",
            "m=x"
        ]));
        assert!(runs(&["--demo", "--demo-size", "800x600", "run", "Shop"]));
        assert!(runs(&["--demo-shot=shot.png", "--verbose", "run", "Shop"]));
        assert!(runs(&["--", "run", "Shop"]));
        // An option clap does not know: a later `run` counts.
        assert!(runs(&["--bogus", "x", "run", "Shop", "m=x"]));
        assert!(runs(&["-z", "run"]));
        // Not a run: another command, or `run` as an option's value.
        assert!(!runs(&["tables", "run"]));
        assert!(!runs(&["--demo-shot", "run", "tables", "Shop"]));
        assert!(!runs(&["--verbose"]));
        assert!(!runs(&[]));
    }

    /// A proposal's JSON, its reason, or anything after an id, given where
    /// `propose` or `proposal` takes none, is never said back: their
    /// mistakes are said as `run`'s are, by kind.
    #[test]
    fn a_proposal_s_mistaken_arguments_are_said_without_them() {
        use clap::Parser as _;
        let words = |words: &[&str]| -> Vec<std::ffi::OsString> {
            std::iter::once("tabletist")
                .chain(words.iter().copied())
                .map(Into::into)
                .collect()
        };
        let secret = r#"{"reason": "zzsecret", "changes": []}"#;
        for (asked, command) in [
            (
                words(&["propose", "Shop", secret, "--json-stdin"]),
                "propose",
            ),
            (
                words(&["propose", "Shop", "--sql-stdin", "--reasn", "zzsecret"]),
                "propose",
            ),
            (words(&["proposal", "pr_1", "zzsecret"]), "proposal"),
            (
                words(&["--verbose", "proposal", "pr_1", "zzsecret"]),
                "proposal",
            ),
            (words(&["run", "Shop", "q", "zzsecret"]), "run"),
            (words(&["keys", "Cache", "--patern", "zzsecret*"]), "keys"),
            (words(&["keys", "Cache", "--limit", "zzsecret"]), "keys"),
            (words(&["inspect", "Cache", "-zzsecret"]), "inspect"),
            (
                words(&["ttl", "Cache", "k", "--timeout", "zzsecret"]),
                "ttl",
            ),
        ] {
            let refused = super::Cli::try_parse_from(&asked).unwrap_err();
            assert_eq!(
                tabletist_cli::commands::keeps_values(&super::Cli::command(), &asked),
                Some(command),
                "{asked:?}"
            );
            let said = tabletist_cli::commands::redacted("tabletist", refused.kind(), command);
            assert!(!said.contains("zzsecret"), "{said}");
            assert!(
                said.contains(&format!("`tabletist help {command}`")),
                "{said}"
            );
            assert!(said.ends_with("(invalid_arguments)"), "{said}");
        }
        assert_eq!(
            tabletist_cli::commands::keeps_values(
                &super::Cli::command(),
                &words(&["tables", "propose"])
            ),
            None
        );
        assert_eq!(
            tabletist_cli::commands::keeps_values(
                &super::Cli::command(),
                &words(&["connections", "x"])
            ),
            None
        );
    }

    #[test]
    fn the_console_program_opens_the_window_from_the_program_beside_it() {
        let suffix = std::env::consts::EXE_SUFFIX;
        let folder = std::path::Path::new("Programs").join("Tabletist");
        assert_eq!(
            super::windowed_program(&folder.join("tabletist.com")),
            folder.join(format!("tabletist{suffix}"))
        );
        assert_eq!(
            super::windowed_program(&folder.join(format!("tabletist-console{suffix}"))),
            folder.join(format!("tabletist{suffix}"))
        );
    }

    #[test]
    fn a_rollback_logs_its_message_and_the_step_that_failed() {
        let launch = |error: Option<&str>, failure: Option<&str>| fastframe_update::Launch {
            arguments: Vec::new(),
            receipt: None,
            error: error.map(str::to_owned),
            failure: failure.map(str::to_owned),
        };
        let restored = "The update did not finish, so nothing changed. Restart to try again.";
        assert_eq!(
            rollback_lines(&launch(
                Some(restored),
                Some("the new version did not start within a minute")
            )),
            [
                restored.to_owned(),
                "the update failed: the new version did not start within a minute".to_owned(),
            ]
        );
        // A helper older than fastframe 0.15.5 sends the message alone.
        assert_eq!(rollback_lines(&launch(Some(restored), None)), [restored]);
        // A start no helper made logs nothing about updates.
        assert!(rollback_lines(&launch(None, None)).is_empty());
    }

    #[test]
    fn a_line_that_can_hold_an_agents_words_is_written_without_them() {
        let line = |target: &str| {
            let record = log::Record::builder()
                .target(target)
                .level(log::Level::Debug)
                .args(format_args!("received request SELECT email FROM customers"))
                .build();
            without_agents_words(&record, "received request SELECT email FROM customers")
        };
        for target in [
            "rmcp",
            "rmcp::service",
            "tracing::span",
            "sqlparser::parser",
            "tokio_postgres::query",
            "tokio_postgres::connection",
        ] {
            let written = line(target).expect(target);
            assert!(!written.contains("SELECT"), "{target}: {written}");
        }
        // Every other crate's line is as it was, the app's own among them.
        for target in [
            "tabletist",
            "tabletist_access::server",
            "zbus",
            "rmcpx",
            "tracingfoo",
            "tokio_postgres_rustls",
        ] {
            assert_eq!(line(target), None, "{target}");
        }
    }

    #[test]
    fn the_log_takes_nothing_of_what_writes_an_agents_words() {
        for verbose in [false, true] {
            let filter = log_filter(verbose);
            for theirs in AGENTS_WORDS {
                let off = format!("{theirs}=off");
                assert!(filter.split(',').any(|said| said == off), "{filter}");
            }
            // And the app's own crates are as they were.
            assert!(filter.contains("tabletist="), "{filter}");
        }
    }

    /// ureq-proto writes each byte of a request and of its answer, sixteen
    /// a line, at trace: over ClickHouse's HTTP interface, the password too.
    #[test]
    fn the_log_takes_no_bytes_of_an_http_request() {
        for verbose in [false, true] {
            let filter = log_filter(verbose);
            assert!(
                filter.split(',').any(|said| said == "ureq_proto=off"),
                "{filter}"
            );
        }
        // And where `RUST_LOG=trace` stands in the filter's place.
        let dumped = "582d 436c 6963 6b48 6f75 7365 2d4b 6579 X-ClickHouse-Key";
        let line = |target: &str| {
            without_agents_words(
                &log::Record::builder()
                    .target(target)
                    .level(log::Level::Trace)
                    .args(format_args!("{dumped}"))
                    .build(),
                dumped,
            )
        };
        for target in ["ureq_proto", "ureq_proto::util", "ureq_proto::client"] {
            let written = line(target).expect(target);
            assert!(
                !written.contains("Key") && !written.contains("582d"),
                "{target}: {written}"
            );
        }
        // ureq's own lines, of the check for updates, are as they were.
        assert_eq!(line("ureq::run"), None);
    }

    #[test]
    fn demo_mode_never_uses_the_os_keyring() {
        assert!(!keyring_for(true).is_native());
        assert!(keyring_for(false).is_native());
    }

    #[test]
    fn the_demo_follows_the_desktop_and_its_screenshot_does_not() {
        let follows = |args: &[&str]| {
            follows_desktop(&Cli::try_parse_from([&["tabletist"], args].concat()).unwrap())
        };
        assert!(follows(&[]));
        assert!(follows(&["--demo"]));
        assert!(follows(&["--demo", "--demo-size", "1200x750"]));
        assert!(!follows(&["--demo", "--demo-shot", "demo.png"]));
    }

    #[test]
    fn each_demo_profile_is_fresh_private_and_removed_afterwards() {
        let first = demo_profile().unwrap();
        let second = demo_profile().unwrap();
        assert_ne!(first.path(), second.path());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(first.path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        let path = first.path().to_path_buf();
        drop(first);
        assert!(!path.exists());
    }

    #[test]
    fn sizes_parse_as_width_by_height() {
        assert_eq!(parse_size("1280x800"), Ok([1280.0, 800.0]));
        assert!(parse_size("1280").is_err());
        assert!(parse_size("wide x 800").is_err());
    }

    #[test]
    fn a_startup_error_names_the_app_and_every_cause() {
        let error =
            anyhow::anyhow!("no suitable adapter found").context("could not open the window");
        assert_eq!(
            startup_error_message(&error),
            "Tabletist could not start: could not open the window: no suitable adapter found"
        );
    }

    #[test]
    fn native_options_carry_the_app_id_and_size() {
        let options = native_options(Some([900.0, 600.0]), false);
        assert_eq!(options.viewport.app_id.as_deref(), Some(APP_ID));
        assert_eq!(options.viewport.inner_size, Some(egui::vec2(900.0, 600.0)));
        assert!(!options.persist_window);
    }

    #[test]
    fn the_desktop_file_names_the_app_id() {
        let desktop = include_str!("../packaging/linux/dev.tabletist.Tabletist.desktop");
        assert!(desktop.contains("StartupWMClass=dev.tabletist.Tabletist"));
        assert!(desktop.contains("Exec=tabletist"));
    }

    #[test]
    fn the_macos_icon_sits_on_apples_icon_grid() {
        // Apple's template centres an 824 px plate in the 1024 px canvas; a
        // plate that fills the canvas looks too big in the Dock and Finder.
        let icon = image::load_from_memory(include_bytes!("../packaging/macos/icon-1024.png"))
            .expect("the icon is a PNG")
            .to_rgba8();
        assert_eq!(icon.dimensions(), (1024, 1024));
        // The opaque plate's bounds; the shadow around it is translucent.
        let (left, right, top, bottom) = icon
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[3] == 255)
            .fold((u32::MAX, 0, u32::MAX, 0), |(l, r, t, b), (x, y, _)| {
                (l.min(x), r.max(x), t.min(y), b.max(y))
            });
        for (edge, value, expected) in [
            ("left", left, 100),
            ("right", right, 923),
            ("top", top, 100),
            ("bottom", bottom, 923),
        ] {
            assert!(
                value.abs_diff(expected) <= 2,
                "the plate's {edge} edge is at {value}, not {expected}"
            );
        }
    }

    #[test]
    fn demo_mode_browses_the_fixture_end_to_end_at_every_size() {
        use crate::testing::Harness;
        for size in [
            egui::vec2(720.0, 480.0),
            egui::vec2(1280.0, 800.0),
            egui::vec2(2560.0, 1440.0),
        ] {
            let backend = crate::backend::Backend::start_with(
                crate::backend::Waker::default(),
                keyring_for(true),
            );
            let mut harness = Harness::with_backend(size, backend);
            demo_setup(&mut harness.app);
            let loaded = harness.run_until(std::time::Duration::from_secs(20), |app| {
                app.workspace(app.active_tab_id())
                    .and_then(|workspace| workspace.active_object_tab())
                    .and_then(|object| object.page())
                    .is_some_and(|page| page.rows.len() == 5)
            });
            assert!(loaded, "the demo users table loads at {size:?}");
            assert!(harness.has("users tab"));
            assert!(harness.has("email"));
            assert!(harness.has("Rows 1–5 of 5"));
            harness.click("Row 3");
            assert!(harness.has("Copy email"));
            harness.click("Structure");
            assert!(
                harness.run_until(std::time::Duration::from_secs(10), |app| {
                    app.workspace(app.active_tab_id())
                        .and_then(|workspace| workspace.active_object_tab())
                        .is_some_and(|object| object.structure.value.is_some())
                })
            );
            assert!(harness.has("users_name_idx"));
        }
    }

    #[test]
    fn a_session_closed_while_idle_connects_again_for_the_next_fetch() {
        use crate::testing::Harness;
        let backend = crate::backend::Backend::start_with(
            crate::backend::Waker::default(),
            keyring_for(true),
        );
        let mut harness = Harness::with_backend(egui::vec2(1280.0, 800.0), backend);
        demo_setup(&mut harness.app);
        let rows = |app: &crate::app::App| {
            app.workspace(app.active_tab_id())
                .and_then(|workspace| workspace.active_object_tab())
                .and_then(|object| object.page())
                .map(|page| page.rows.len())
        };
        let wait = std::time::Duration::from_secs(20);
        // And nothing else waited for: a session still asked for the
        // structure or the sidebar's lists is in use, and not closed.
        let settled = |app: &crate::app::App| {
            rows(app) == Some(5)
                && app
                    .workspace(app.active_tab_id())
                    .is_some_and(|workspace| !workspace.waits())
        };
        assert!(harness.run_until(wait, settled));
        let tab = harness.app.active_tab_id();
        let old = harness.app.workspace(tab).unwrap().session;
        let later = std::time::Instant::now() + std::time::Duration::from_secs(31 * 60);
        harness.app.close_idle(later);
        assert!(matches!(
            harness.app.workspace(tab).unwrap().status,
            crate::model::SessionStatus::Idle
        ));
        harness.app.apply(crate::model::Action::Refresh(tab));
        let answered = harness.run_until(wait, |app| {
            let workspace = app.workspace(tab).unwrap();
            matches!(workspace.status, crate::model::SessionStatus::Connected)
                && workspace.session != old
                && workspace
                    .active_object_tab()
                    .is_some_and(|object| !object.rows.is_loading() && object.rows.error.is_none())
        });
        assert!(answered, "the new session answers the fetch");
        assert_eq!(rows(&harness.app), Some(5));
    }

    #[test]
    fn the_desktop_entry_matches_the_app_id() {
        let entry = include_str!("../packaging/linux/dev.tabletist.Tabletist.desktop");
        assert!(entry.contains(&format!("StartupWMClass={APP_ID}")));
        assert!(entry.contains(&format!("Icon={APP_ID}")));
        assert!(entry.contains("Exec=tabletist"));
    }

    #[test]
    fn the_window_has_the_app_icon() {
        let options = native_options(None, false);
        let icon = options.viewport.icon.expect("an icon");
        // macOS gets the plate on Apple's icon grid, like the .icns.
        let size = if cfg!(target_os = "macos") { 1024 } else { 256 };
        assert_eq!((icon.width, icon.height), (size, size));
    }
}
