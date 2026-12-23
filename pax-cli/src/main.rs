use clap::{crate_version, App, AppSettings, Arg, ArgMatches};
use color_eyre::config::HookBuilder;
use colored::{ColoredString, Colorize};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Arc, Mutex};

use pax_compiler::{CreateContext, HotReloadMode, RunContext, RunLifecycleObserver, RunTarget};
extern crate pax_language_server;

mod dev;
mod docs;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod managed;
mod network;
#[cfg(target_os = "macos")]
mod portal;
mod svg_import;
mod telemetry;
mod web;

use color_eyre::eyre::eyre;
use color_eyre::eyre::Report;
use color_eyre::eyre::Result;
use ctrlc;

/// `pax-cli` entrypoint
fn main() -> Result<(), Report> {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    if pax_process_host::dispatch(&std::env::args_os().skip(1).collect::<Vec<_>>())
        .map_err(|e| eyre!("{e:#}"))?
    {
        return Ok(());
    }
    network::initialize();
    // The private worker must not initialize command hooks, print a notice, or
    // recursively start update checks/telemetry.
    if network::run_worker_if_requested() {
        return Ok(());
    }
    HookBuilder::default()
        .display_location_section(false)
        .install()?;

    //Shared state to store child processes keyed by static unique string IDs, for cleanup tracking
    let process_child_ids: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(vec![]));
    // Shared state to store the new version info if available.
    let new_version_info = Arc::new(Mutex::new(None));

    let matches = cli().get_matches_from(normalize_cli_args(std::env::args().collect())?);
    if let ("telemetry", Some(args)) = matches.subcommand() {
        return telemetry::handle(args);
    }
    // Managed workers serve an already-counted user invocation.
    let public_command = if std::env::var_os("PAX_PORTAL_WORKER").is_some() {
        None
    } else {
        telemetry::public_command(&matches)
    };
    let telemetry = if public_command.is_some() {
        telemetry::TelemetrySession::for_public_command()
    } else {
        telemetry::TelemetrySession::disabled()
    };

    // Updates remain independent of telemetry; internal and management commands
    // do not need to contact the service.
    if public_command.is_some() {
        network::start_update_check(Arc::clone(&new_version_info));
    }
    let is_libdev_mode = resolve_matches_libdev_mode(&matches)?;

    let background = matches
        .subcommand_matches("run")
        .is_some_and(|args| args.is_present("background"));
    // CI must never see an interrupted verification or packaging as success.
    let fail_on_interrupt = background
        || matches.subcommand_matches("web").is_some()
        || matches
            .subcommand_matches("build")
            .is_some_and(|args| args.is_present("precompress"));
    let cloned_version_info = Arc::clone(&new_version_info);
    let cloned_process_child_ids = Arc::clone(&process_child_ids);
    ctrlc::set_handler(move || {
        eprintln!("\nInterrupt received.");
        perform_cleanup(
            Arc::clone(&cloned_version_info),
            Arc::clone(&cloned_process_child_ids),
            is_libdev_mode,
        );
        process::exit(if fail_on_interrupt { 130 } else { 0 });
    })
    .expect("ctrl-c hook should have been set up successfully");

    let res = perform_nominal_action(
        matches,
        Arc::clone(&process_child_ids),
        telemetry.lifecycle_observer(),
    );
    if let Some(command) = public_command {
        telemetry.command_finished(command, res.is_ok());
    }
    perform_cleanup(new_version_info, process_child_ids, is_libdev_mode);
    res
}

fn cli() -> App<'static, 'static> {
    #[allow(non_snake_case)]
    let ARG_PATH = Arg::with_name("path")
        .short("p")
        .long("path")
        .takes_value(true)
        .default_value(".")
        .help("Host application package. Select a sibling UI library with package.metadata.pax.cartridge in its Cargo.toml.");

    #[allow(non_snake_case)]
    let ARG_VERBOSE = Arg::with_name("verbose")
        .short("v")
        .long("verbose")
        .takes_value(false);

    const DEFAULT_TARGET: &str = "web";
    #[allow(non_snake_case)]
    let ARG_TARGET = Arg::with_name("target")
        .short("t")
        .long("target")
        .default_value(DEFAULT_TARGET)
        .possible_values(&["web", "macos", "ios", "ipados", "ipad", "windows", "linux", "android"])
        .help("Specify the target platform on which to run. Supported targets include web, macos, ios, ipados, windows, linux, and android (`ipad` is accepted as an alias).")
        .takes_value(true);

    #[allow(non_snake_case)]
    let ARG_RELEASE = Arg::with_name("release")
        .long("release")
        .takes_value(false)
        .help("Build in Release mode, with appropriate platform-specific optimizations.");

    let optimized_dev = Arg::with_name("optimized-dev").long("optimized-dev")
        .conflicts_with("release")
        .help("Optimize a managed target’s runtime code while retaining development checks and template reload.");
    #[allow(non_snake_case)]
    let ARG_PROFILING = Arg::with_name("profiling")
        .long("profiling")
        .takes_value(false)
        .help("Build an optimized web bundle with Wasm names preserved for size profiling.");

    #[allow(non_snake_case)]
    let ARG_HOT_RELOAD = Arg::with_name("hot-reload")
        .long("hot-reload")
        .takes_value(true)
        .possible_values(&["all", "pax", "logic", "off"])
        .help("Template reload: pax (default) or off. Legacy all maps to pax with a notice; logic is unsupported. Rust changes require rebuilding and restarting.");

    #[allow(non_snake_case)]
    let ARG_IOS_DEVICE = Arg::with_name("ios-device")
        .long("ios-device")
        .takes_value(true)
        .help("Select the iOS/iPadOS destination. Use `simulator` (default for `run`), `device`, `simulator:<name-or-udid>`, `device:<name-or-udid>`, or an exact device name/UDID.");

    #[allow(non_snake_case)]
    let ARG_IOS_DEVELOPMENT_TEAM = Arg::with_name("ios-development-team")
        .long("ios-development-team")
        .takes_value(true)
        .help("Set the Apple Development Team ID for iOS device builds, e.g. `TWM39MH96F`.");

    #[allow(non_snake_case)]
    let ARG_LIBDEV = Arg::with_name("libdev")
        .long("libdev")
        .takes_value(false)
        .conflicts_with("libdev-mode")
        .help("Signal to the compiler to run certain operations in libdev mode, offering certain ergonomic affordances for Pax library developers.")
        .hidden(true); //hidden because this is of negative value to end-users; things are expected to break when invoked outside of the pax monorepo

    #[allow(non_snake_case)]
    let ARG_LIBDEV_MODE = Arg::with_name("libdev-mode")
        .long("libdev-mode")
        .takes_value(true)
        .possible_values(&["auto", "true", "false"])
        .help("Controls libdev behavior. Auto enables libdev for Pax monorepo examples/tests only.")
        .hidden(true);

    App::new("pax")
        .name("pax")
        .bin_name("pax-cli")
        .about("Pax CLI including compiler and dev tooling")
        .version(crate_version!())
        .setting(AppSettings::SubcommandRequiredElseHelp)
        .author("Zack Brown <zack@pax.dev>")
        .subcommand(
            App::new("portal")
                .about("Open a project in the Pax Portal desktop app on macOS")
                .arg(Arg::with_name("project")
                    .value_name("PATH")
                    .index(1)
                    .default_value(".")
                    .help("Pax project directory containing Cargo.toml")),
        )
        .subcommand(
            App::new("run")
                .about("Build and run the Pax application for the selected platform")
                .arg(Arg::with_name("foreground").long("foreground").visible_alias("fg").conflicts_with("background")
                    .help("Build and run directly in this terminal, bypassing Pax Process Host."))
                .arg(Arg::with_name("background").long("background").visible_alias("bg")
                    .conflicts_with_all(&["project-server", "host-app", "host-session", "release"])
                    .help("Keep the development project running with Pax Process Host and exit after printing its preview URL or runtime ID. By default the terminal stays attached."))
                .arg(Arg::with_name("project-server").long("project-server")
                    .conflicts_with_all(&["release","host-session","host-app"])
                    .help("Serve managed Web and local desktop previews, plus Apple mobile previews on macOS. Rebuild active targets after Rust edits."))
                .arg(Arg::with_name("targets-file").long("targets-file").takes_value(true).requires("project-server")
                    .help("Local JSON array of build variants: web, linux, windows, macos, ios-simulator, ipados-simulator, ios-device, ipados-device."))
                .arg(Arg::with_name("host-session").long("host-session").takes_value(true).conflicts_with("host-app")
                    .help("Prepare a macOS guest for a running host, publish its descriptor at this new path, and retain it until stdin closes"))
                .arg(Arg::with_name("host-app").long("host-app").takes_value(true)
                    .help("Open this macOS development session inside a compatible Pax host application bundle"))
                .arg( ARG_PATH.clone() )
                .arg( ARG_TARGET.clone() )
                .arg(Arg::with_name("port").long("port").takes_value(true)
                    .help("Web server port; fail if the requested port is occupied"))
                .arg( ARG_IOS_DEVICE.clone() )
                .arg( ARG_IOS_DEVELOPMENT_TEAM.clone() )
                .arg( ARG_VERBOSE.clone() )
                .arg( ARG_LIBDEV.clone() )
                .arg( ARG_LIBDEV_MODE.clone() )
                .arg( ARG_HOT_RELOAD.clone() )
                .arg(optimized_dev.clone())
                .arg( ARG_RELEASE.clone().help("Run an optimized local iOS/iPadOS, Windows, Linux, or Android build. Disables designtime and hot reload; does not publish the app.") )
        )
        .subcommand(App::new("stop")
            .about("Stop the run managed by Pax Process Host for this project")
            .arg(ARG_PATH.clone()))
        .subcommand(
            App::new("build")
                .about("Builds the Pax project from the current working directory into a platform-specific executable, for the specific `target` platform.")
                .arg( ARG_PATH.clone() )
                .arg( ARG_TARGET.clone() )
                .arg( ARG_IOS_DEVICE.clone() )
                .arg( ARG_IOS_DEVELOPMENT_TEAM.clone() )
                .arg( ARG_VERBOSE.clone() )
                .arg( ARG_LIBDEV.clone() )
                .arg( ARG_LIBDEV_MODE.clone() )
                .arg( ARG_RELEASE.clone() )
                .arg(optimized_dev.clone().conflicts_with("profiling"))
                .arg( ARG_PROFILING.clone() )
                .arg(Arg::with_name("precompress").long("precompress")
                    .requires("release").conflicts_with_all(&["profiling", "optimized-dev"])
                    .help("Write .wasm.gz and .wasm.br alongside the original Web release modules. Serve them with HTTP content negotiation."))
        )
        .subcommand(
            App::new("clean")
                .arg( ARG_PATH.clone() )
                .arg( ARG_LIBDEV.clone() )
                .arg( ARG_LIBDEV_MODE.clone() )
                .about("Cleans the temporary files associated with the Pax project in the current working directory — notably, the temporary files generated into the .pax directory")
        )
        .subcommand(
            App::new("create")
                .about("Creates a new Pax + Rust project at the specified path, including necessary boilerplate and default configuration.")
                .alias("new")
                .arg(Arg::with_name("path")
                    .help("File system path where the new project should be created. It should directly follow 'create'")
                    .takes_value(true)
                    .required(true)
                    .index(1))  // Positional arg, `pax create positional_arg_here`
                .arg( ARG_LIBDEV.clone().help("Create with Pax path dependencies pointing to the monorepo used to build this CLI."))
                .arg( ARG_LIBDEV_MODE.clone())
                .arg(Arg::with_name("example")
                    .long("example")
                    .takes_value(true)
                    .value_name("name")
                    .help("Create from a curated bundled example (default: pax-logo)."))
        )
        .subcommand(
            App::new("libdev")
                .subcommand(
                    App::new("parse")
                        .arg( ARG_PATH.clone() )
                        .about("Parses the Pax program at the specified path and prints the manifest object, serialized to string. Also prints error messages if parsing fails.")
                )
                .about("Collection of tools for internal library development")
        )
        .subcommand(App::new("lsp").about("Start the Pax LSP server"))
        .subcommand(
            App::new("format")
                .about("Format Pax source files")
                .alias("fmt")
                .arg(Arg::with_name("format-path")
                    .help("File or directory to format (defaults to the current workspace)")
                    .takes_value(true)
                    .default_value(".")
                    .index(1))
                .arg(Arg::with_name("check")
                    .long("check")
                    .help("Check formatting without writing files")
                    .takes_value(false))
        )
        .subcommand(
            App::new("eject")
                .about("Ejects the chassis interface for the target platform")
                .arg( ARG_TARGET.clone())
                .arg( ARG_LIBDEV.clone())
                .arg( ARG_LIBDEV_MODE.clone())
        )
        .subcommand(
            App::new("designtime-server")
                .setting(AppSettings::Hidden)
                .arg(
                    Arg::with_name("serve-dir")
                        .long("serve-dir")
                        .takes_value(true)
                        .required(true),
                )
                .arg(
                    Arg::with_name("watch-dir")
                        .long("watch-dir")
                        .takes_value(true)
                        .required(true),
                )
                .arg(
                    Arg::with_name("manifest-path")
                        .long("manifest-path")
                        .takes_value(true)
                        .required(true),
                )
                .arg(Arg::with_name("dev-session-file").long("dev-session-file").takes_value(true).hidden(true))
                .arg(
                    Arg::with_name("macos-session-dir")
                        .long("macos-session-dir")
                        .takes_value(true)
                        .hidden(true),
                )
                .arg(
                    Arg::with_name("port")
                        .long("port")
                        .takes_value(true)
                        .default_value("0"),
                )
                .arg(
                    Arg::with_name("ready-file")
                        .long("ready-file")
                        .takes_value(true),
                )
                .arg(
                    Arg::with_name("suppress-address-log")
                        .long("suppress-address-log")
                        .takes_value(false)
                        .hidden(true),
                )
                .arg(ARG_HOT_RELOAD.clone().hidden(true)),
        )
        .subcommand(App::new("fonts")
            .about("Resolve and verify native desktop font assets")
            .arg(Arg::with_name("path").long("path").takes_value(true).default_value("."))
            .arg(Arg::with_name("refresh").long("refresh").help("Resolve source URLs again and update pax-fonts.lock")))
        .subcommand(web::command())
        .subcommand(docs::command())
        .subcommand(dev::command())
        .subcommand(svg_import::command())
        .subcommand(telemetry::command())
}

fn run_context(
    args: &ArgMatches<'_>,
    process_child_ids: Arc<Mutex<Vec<u64>>>,
) -> Result<RunContext> {
    let target = parse_run_target(args.value_of("target").unwrap())?;
    let path = PathBuf::from(args.value_of("path").unwrap());
    let is_release = args.is_present("release");
    if is_release
        && !matches!(
            target,
            RunTarget::iOS
                | RunTarget::iPadOS
                | RunTarget::Windows
                | RunTarget::Linux
                | RunTarget::Android
        )
    {
        return Err(eyre!(
            "run --release currently supports ios, ipados, windows, linux, and android; use build --release for other targets"
        ));
    }
    let port = args
        .value_of("port")
        .map(str::parse::<u16>)
        .transpose()
        .map_err(|_| eyre!("--port must be between 0 and 65535"))?;
    if port.is_some() && target != RunTarget::Web && !args.is_present("project-server") {
        return Err(eyre!("--port configures the web target only"));
    }
    let host_app = args.value_of("host-app").map(PathBuf::from);
    let host_session = args.value_of("host-session").map(PathBuf::from);
    if (host_app.is_some() || host_session.is_some()) && (target != RunTarget::macOS || is_release)
    {
        return Err(eyre!("Hosted previews require a macOS development session"));
    }
    if let Some(destination) = &host_session {
        if destination.try_exists()? {
            return Err(eyre!(
                "Guest descriptor already exists at {}",
                destination.display()
            ));
        }
    }
    let host_app = host_app
        .map(|path| -> Result<PathBuf> {
            if !path.join("Contents/Info.plist").is_file() {
                return Err(eyre!(
                    "Expected a macOS host .app bundle at {}",
                    path.display()
                ));
            }
            Ok(path.canonicalize()?)
        })
        .transpose()?;
    Ok(RunContext {
        template_inputs: None,
        host_app,
        host_session,
        port,
        target,
        is_libdev_mode: resolve_libdev_mode(args, &path)?,
        project_path: path,
        verbose: args.is_present("verbose"),
        should_also_run: true,
        process_child_ids,
        should_run_designtime: !is_release,
        // Release cartridges never include source-update machinery, even if
        // --hot-reload or the project/environment requests a live lane.
        hot_reload: if is_release {
            Some(HotReloadMode::Off)
        } else {
            parse_hot_reload_mode(args)?
        },
        optimized_dev: args.is_present("optimized-dev"),
        is_release,
        profile_wasm_size: false,
        ios_device: args.value_of("ios-device").map(str::to_string),
        ios_development_team: args.value_of("ios-development-team").map(str::to_string),
        lifecycle_observer: None,
    })
}

fn perform_nominal_action(
    matches: ArgMatches<'_>,
    process_child_ids: Arc<Mutex<Vec<u64>>>,
    lifecycle_observer: Option<Arc<dyn RunLifecycleObserver>>,
) -> Result<(), Report> {
    match matches.subcommand() {
        ("fonts", Some(args)) => pax_compiler::prepare_native_fonts(
            Path::new(args.value_of("path").unwrap()),
            args.is_present("refresh"),
        ),
        ("portal", Some(args)) => {
            #[cfg(target_os = "macos")]
            {
                portal::open(Path::new(args.value_of_os("project").unwrap()))
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = args;
                Err(eyre!("The Pax Portal desktop app requires macOS. Use pax-cli run to preview this project on this workstation."))
            }
        }
        ("run", Some(args)) => {
            #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
            if args.is_present("background") {
                return Err(eyre!("Pax Process Host is unavailable on this workstation. Use --fg for a direct run."));
            }
            let mut context = run_context(args, process_child_ids)?;
            context.lifecycle_observer = lifecycle_observer;
            if args.is_present("project-server") {
                return pax_compiler::design_server::serve_project(
                    context,
                    args.value_of("targets-file").map(PathBuf::from),
                );
            }
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            {
                let supported = !context.is_release && context.target.supports_managed_preview();
                if args.is_present("background") && !supported {
                    return Err(eyre!("Background development supports Web, the local desktop target, and Apple mobile targets on macOS. Use --fg for a direct run of another supported target."));
                }
                if supported
                    && !args.is_present("foreground")
                    && context.host_session.is_none()
                    && context.host_app.is_none()
                    && std::env::var_os("PAX_PORTAL_WORKER").is_none()
                {
                    let libdev = match parse_libdev_mode(args)? {
                        LibdevMode::Auto => None,
                        LibdevMode::Enabled => Some(true),
                        LibdevMode::Disabled => Some(false),
                    };
                    return managed::run(&context, args.is_present("background"), libdev);
                }
            }
            let _ = pax_compiler::perform_build(&context)?;

            Ok(())
        }
        ("stop", Some(args)) => {
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            {
                managed::stop(Path::new(args.value_of("path").unwrap()))
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
            {
                let _ = args;
                Err(eyre!(
                    "Use Ctrl-C in the foreground terminal to stop this workstation's run."
                ))
            }
        }
        ("web", Some(args)) => web::handle(args),
        ("build", Some(args)) => {
            let target = args.value_of("target").unwrap().to_lowercase();
            let path = args.value_of("path").unwrap().to_string(); //default value "."
            let verbose = args.is_present("verbose");
            let is_libdev_mode = resolve_libdev_mode(args, Path::new(&path))?;
            let precompress = args.is_present("precompress");
            if precompress && target != "web" {
                return Err(eyre!("--precompress requires a Web release build"));
            }
            let profile_wasm_size = args.is_present("profiling");
            let is_release = args.is_present("release") || profile_wasm_size;
            let ios_device = args.value_of("ios-device").map(str::to_string);
            let ios_development_team = args.value_of("ios-development-team").map(str::to_string);
            let should_run_designtime = !is_release;
            if profile_wasm_size && target != "web" {
                return Err(eyre!(
                    "--profiling is currently only supported for web builds"
                ));
            }

            let ctx = RunContext {
                template_inputs: None,
                host_app: None,
                host_session: None,
                port: None,
                target: parse_run_target(&target)?,
                project_path: PathBuf::from(path),
                should_also_run: false,
                should_run_designtime,
                hot_reload: None,
                verbose,
                is_libdev_mode,
                process_child_ids,
                optimized_dev: args.is_present("optimized-dev"),
                is_release,
                profile_wasm_size,
                ios_device,
                ios_development_team,
                lifecycle_observer: None,
            };
            if precompress {
                pax_compiler::perform_build_with_web_output(&ctx, web::precompress)?;
            } else {
                pax_compiler::perform_build(&ctx)?;
            }
            Ok(())
        }
        ("clean", Some(args)) => {
            println!("🧹 Cleaning cached & temporary files...");
            let path = args.value_of("path").unwrap().to_string(); //default value "."

            pax_compiler::perform_clean(&path);

            println!("Done.");
            Ok(())
        }
        ("create", Some(args)) => {
            let path = args.value_of("path").unwrap().to_string(); //default value "."
            let is_libdev_mode = resolve_libdev_mode(args, Path::new(&path))?;
            let version = crate_version!().to_string(); // Note: this could also be parameterized, but an easy default is to clamp to the CLI version

            pax_compiler::perform_create(&CreateContext {
                path,
                is_libdev_mode,
                use_local_dependencies: matches!(parse_libdev_mode(args)?, LibdevMode::Enabled),
                version,
                example: args.value_of("example").map(str::to_string),
            })
            .map_err(|error| eyre!(error))?;
            Ok(())
        }
        ("eject", Some(args)) => {
            let target = args.value_of("target").unwrap().to_lowercase();
            let is_libdev_mode = resolve_libdev_mode(args, Path::new("."))?;

            let _ = pax_compiler::perform_eject(&RunContext {
                template_inputs: None,
                host_app: None,
                host_session: None,
                port: None,
                target: parse_run_target(&target)?,
                project_path: PathBuf::from("."),
                should_also_run: false,
                should_run_designtime: false,
                hot_reload: None,
                verbose: false,
                is_libdev_mode,
                process_child_ids,
                optimized_dev: false,
                is_release: false,
                profile_wasm_size: false,
                ios_device: None,
                ios_development_team: None,
                lifecycle_observer: None,
            })?;

            Ok(())
        }
        ("libdev", Some(args)) => {
            match args.subcommand() {
                ("parse", Some(args)) => {
                    let path = args.value_of("path").unwrap().to_string(); //default value "."
                    let manifest =
                        pax_compiler::static_analysis::build_manifest(&PathBuf::from(path))?;
                    println!("{}", serde_json::to_string_pretty(&vec![manifest])?);

                    Ok(())
                }
                _ => {
                    unreachable!()
                }
            }
        }
        ("lsp", Some(_)) => {
            tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(pax_language_server::start_server());
            Ok(())
        }
        ("format", Some(args)) => {
            let format_path = PathBuf::from(args.value_of("format-path").unwrap());
            let check = args.is_present("check");
            let summary = pax_language::formatting::format_path(&format_path, check)?;
            if check && !summary.changed_files.is_empty() {
                let paths = summary
                    .changed_files
                    .iter()
                    .map(|path| format!("  {}", path.display()))
                    .collect::<Vec<_>>()
                    .join("\n");
                return Err(eyre!(
                    "{} file(s) require formatting:\n{}",
                    summary.changed_files.len(),
                    paths
                ));
            }

            if check {
                println!("Checked {} Pax source file(s)", summary.files_checked);
            } else {
                println!(
                    "Formatted {} of {} Pax source file(s)",
                    summary.changed_files.len(),
                    summary.files_checked
                );
            }
            Ok(())
        }
        ("designtime-server", Some(args)) => {
            let serve_dir = args.value_of("serve-dir").unwrap();
            let watch_dir = args.value_of("watch-dir").unwrap();
            let manifest_path = PathBuf::from(args.value_of("manifest-path").unwrap());
            let manifest_bytes = std::fs::read(&manifest_path)?;
            let (manifest, restart_snapshot) =
                pax_compiler::design_server::decode_restart_manifest(&manifest_bytes)?;
            let port = args
                .value_of("port")
                .unwrap()
                .parse::<u16>()
                .map_err(|_| eyre!("--port must be an unsigned 16-bit integer"))?;
            let ready_file = args.value_of("ready-file").map(PathBuf::from);
            let show_address_log = !args.is_present("suppress-address-log");
            let hot_reload = parse_hot_reload_mode(args)?.unwrap_or_default();
            let logic_reload = args.value_of("macos-session-dir").map(|session_dir| {
                pax_compiler::design_server::LogicReloadConfig::Native(
                    pax_compiler::design_server::NativeLogicReloadConfig {
                        session_dir: PathBuf::from(session_dir),
                        manifest_path: manifest_path.clone(),
                    },
                )
            });
            let dev_session = args
                .value_of("dev-session-file")
                .map(|path| -> Result<pax_compiler::dev_session::DevSession> {
                    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
                })
                .transpose()?;
            pax_compiler::design_server::start_server(
                serve_dir,
                watch_dir,
                manifest,
                Some(port),
                ready_file,
                show_address_log,
                dev_session,
                logic_reload,
                hot_reload,
                restart_snapshot,
                Some(manifest_path),
            )?;
            Ok(())
        }
        ("docs", Some(args)) => docs::handle(args),
        ("dev", Some(args)) => dev::handle(args, process_child_ids),
        ("svg-import", Some(args)) => svg_import::handle(args),
        _ => unreachable!(), // If all subcommands are defined above, anything else is unreachable
    }
}

fn parse_hot_reload_mode(args: &ArgMatches<'_>) -> Result<Option<HotReloadMode>, Report> {
    args.value_of("hot-reload")
        .map(str::parse)
        .transpose()
        .map_err(|error: String| eyre!(error))
}

fn parse_run_target(target: &str) -> Result<RunTarget, Report> {
    RunTarget::parse(target).map_err(|error| eyre!(error))
}

fn normalize_cli_args(args: Vec<String>) -> Result<Vec<String>, Report> {
    let mut normalized = Vec::with_capacity(args.len());
    let mut iter = args.into_iter().peekable();

    while let Some(arg) = iter.next() {
        if arg == "--libdev" {
            match iter.peek().map(String::as_str) {
                Some("true") | Some("false") | Some("auto") => {
                    let value = iter.next().unwrap();
                    normalized.push(format!("--libdev-mode={value}"));
                }
                _ => normalized.push(arg),
            }
        } else if let Some(value) = arg.strip_prefix("--libdev=") {
            if value == "true" || value == "false" || value == "auto" {
                normalized.push(format!("--libdev-mode={value}"));
            } else {
                return Err(eyre!(
                    "`--libdev` only accepts `true`, `false`, or `auto`, got `{}`",
                    value
                ));
            }
        } else {
            normalized.push(arg);
        }
    }

    Ok(normalized)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LibdevMode {
    Auto,
    Enabled,
    Disabled,
}

fn resolve_matches_libdev_mode(matches: &ArgMatches<'_>) -> Result<bool, Report> {
    match matches.subcommand() {
        ("run", Some(args)) | ("build", Some(args)) | ("clean", Some(args)) => {
            let path = args.value_of("path").unwrap_or(".");
            resolve_libdev_mode(args, Path::new(path))
        }
        ("create", Some(args)) => {
            let path = args.value_of("path").unwrap_or(".");
            resolve_libdev_mode(args, Path::new(path))
        }
        ("eject", Some(args)) => resolve_libdev_mode(args, Path::new(".")),
        ("libdev", _) => Ok(true),
        _ => Ok(false),
    }
}

fn resolve_libdev_mode(args: &ArgMatches<'_>, project_path: &Path) -> Result<bool, Report> {
    match parse_libdev_mode(args)? {
        LibdevMode::Enabled => Ok(true),
        LibdevMode::Disabled => Ok(false),
        LibdevMode::Auto => Ok(auto_libdev_mode_for_project(project_path)),
    }
}

fn parse_libdev_mode(args: &ArgMatches<'_>) -> Result<LibdevMode, Report> {
    if args.is_present("libdev") {
        return Ok(LibdevMode::Enabled);
    }

    match args.value_of("libdev-mode") {
        Some("true") => Ok(LibdevMode::Enabled),
        Some("false") => Ok(LibdevMode::Disabled),
        Some("auto") | None => Ok(LibdevMode::Auto),
        Some(value) => Err(eyre!(
            "`--libdev` only accepts `true`, `false`, or `auto`, got `{}`",
            value
        )),
    }
}

fn auto_libdev_mode_for_project(project_path: &Path) -> bool {
    let Some(workspace_root) = local_pax_workspace_root() else {
        return false;
    };
    let project_path = absolute_path(project_path);

    [
        workspace_root.join("examples"),
        workspace_root.join("tests").join("src"),
    ]
    .iter()
    .any(|libdev_root| project_path.starts_with(libdev_root))
}

fn local_pax_workspace_root() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?;
    let root = root.canonicalize().ok()?;

    let required_members = [
        "pax-cli",
        "pax-compiler",
        "pax-runtime",
        "pax-std",
        "pax-chassis-web",
    ];
    if !root.join("Cargo.toml").is_file()
        || !required_members
            .iter()
            .all(|member| root.join(member).is_dir())
    {
        return None;
    }

    Some(root)
}

fn absolute_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };

    if let Ok(canonical) = absolute.canonicalize() {
        return canonical;
    }

    let Some(parent) = absolute.parent() else {
        return absolute;
    };
    let Some(file_name) = absolute.file_name() else {
        return absolute;
    };
    parent
        .canonicalize()
        .map(|parent| parent.join(file_name))
        .unwrap_or(absolute)
}

fn perform_cleanup(
    new_version_info: Arc<Mutex<Option<String>>>,
    process_child_ids: Arc<Mutex<Vec<u64>>>,
    is_libdev_mode: bool,
) {
    //1. kill any running child processes
    if let Ok(process_child_ids_lock) = process_child_ids.lock() {
        process_child_ids_lock.iter().for_each(|child_id| {
            kill_process(*child_id as u32)
                .expect(&format!("Failed to kill process with ID: {}", child_id));
        });
    }

    //2. print update message if appropriate
    if let Ok(new_version_lock) = new_version_info.lock() {
        if !is_libdev_mode {
            if let Some(new_version) = new_version_lock.as_ref() {
                if new_version != "" {
                    //Print our banner if we have a concrete value stored in the new version mutex
                    const TOTAL_LENGTH: usize = 60;
                    let stars_line: ColoredString =
                        "*".repeat(TOTAL_LENGTH).bright_white().on_bright_black();
                    let empty_line: ColoredString =
                        " ".repeat(TOTAL_LENGTH).bright_white().on_bright_black();

                    let new_version_static = "  A new version of the Pax CLI is available: ";
                    let new_version_formatted = format!("{}{}", new_version_static, new_version);
                    let new_version_line: ColoredString =
                        format!("{: <width$}", new_version_formatted, width = TOTAL_LENGTH)
                            .bright_white()
                            .on_bright_black()
                            .bold();

                    let current_version = env!("CARGO_PKG_VERSION");
                    let current_version_static = "  Currently installed version: ";
                    let current_version_formatted =
                        format!("{}{}", current_version_static, current_version);
                    let current_version_line = format!(
                        "{: <width$}",
                        current_version_formatted,
                        width = TOTAL_LENGTH
                    )
                    .bright_white()
                    .on_bright_black();

                    let update_instructions_static = "To update, run: ";
                    let lpad = (TOTAL_LENGTH - update_instructions_static.len()) / 2;
                    let lpad_spaces = " ".repeat(lpad);
                    let update_formatted = format!("{}{}", lpad_spaces, update_instructions_static);
                    let update_instructions_line =
                        format!("{: <width$}", update_formatted, width = TOTAL_LENGTH)
                            .bright_white()
                            .on_bright_black()
                            .bold();

                    let install_command_static = "cargo install --force pax-cli";
                    let lpad = (TOTAL_LENGTH - install_command_static.len()) / 2;
                    let lpad_spaces = " ".repeat(lpad);
                    let update_line_2_formatted =
                        format!("{}{}", lpad_spaces, install_command_static);
                    let update_line_2 =
                        format!("{: <width$}", update_line_2_formatted, width = TOTAL_LENGTH)
                            .bright_black()
                            .on_bright_white()
                            .bold();

                    eprintln!();
                    eprintln!("{}", &stars_line);
                    eprintln!("{}", new_version_line);
                    eprintln!("{}", current_version_line);
                    eprintln!("{}", &empty_line);
                    eprintln!("{}", update_instructions_line);
                    eprintln!("{}", update_line_2);
                    eprintln!("{}", &stars_line);
                    eprintln!();
                }
            }
        }
    }
}

#[cfg(unix)]
fn kill_process(pid: u32) -> Result<(), std::io::Error> {
    use nix::errno::Errno;
    use nix::sys::signal::{kill, killpg, Signal};
    use nix::unistd::Pid;

    // Zero and negative IDs have broadcast semantics. Do not encode group IDs
    // as `kill` command options: procps can reinterpret a negative operand.
    let raw = i32::try_from(pid)
        .ok()
        .filter(|pid| *pid > 1)
        .ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid child PID")
        })?;
    let pid = Pid::from_raw(raw);
    match killpg(pid, Signal::SIGKILL) {
        Ok(()) => Ok(()),
        Err(nix::Error::Sys(Errno::ESRCH)) => {
            // Some platform launchers do not own a process group. An already
            // reaped child is also a successful, idempotent cleanup.
            match kill(pid, Signal::SIGKILL) {
                Ok(()) | Err(nix::Error::Sys(Errno::ESRCH)) => Ok(()),
                Err(error) => Err(std::io::Error::new(std::io::ErrorKind::Other, error)),
            }
        }
        Err(error) => Err(std::io::Error::new(std::io::ErrorKind::Other, error)),
    }
}

#[cfg(windows)]
fn kill_process(pid: u32) -> Result<(), std::io::Error> {
    use std::process::Command;

    let output = Command::new("taskkill")
        .arg("/F") // forcefully kill the process
        .arg("/T") // include native SDK build and host descendants
        .arg("/PID")
        .arg(pid.to_string())
        .output()?;

    if output.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Failed to kill process",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    struct CleanupChild(std::process::Child);

    #[cfg(unix)]
    impl Drop for CleanupChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn foreground_and_background_aliases_are_mutually_exclusive() {
        for (flag, name) in [
            ("--fg", "foreground"),
            ("--foreground", "foreground"),
            ("--bg", "background"),
            ("--background", "background"),
        ] {
            let matches = cli()
                .get_matches_from_safe(vec!["pax-cli", "run", flag])
                .unwrap();
            assert!(matches.subcommand_matches("run").unwrap().is_present(name));
        }
        for conflict in ["--fg", "--foreground", "--project-server", "--release"] {
            assert!(cli()
                .get_matches_from_safe(vec!["pax-cli", "run", "--bg", conflict])
                .is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_limits_signals_to_the_owned_group() {
        use std::os::unix::process::{CommandExt, ExitStatusExt};
        let mut leader = CleanupChild(
            std::process::Command::new("sleep")
                .arg("30")
                .process_group(0)
                .spawn()
                .unwrap(),
        );
        let mut member = CleanupChild(
            std::process::Command::new("sleep")
                .arg("30")
                .process_group(leader.0.id() as i32)
                .spawn()
                .unwrap(),
        );
        let mut sentinel = CleanupChild(
            std::process::Command::new("sleep")
                .arg("30")
                .process_group(0)
                .spawn()
                .unwrap(),
        );
        kill_process(leader.0.id()).unwrap();
        assert_eq!(leader.0.wait().unwrap().signal(), Some(9));
        assert_eq!(member.0.wait().unwrap().signal(), Some(9));
        assert!(sentinel.0.try_wait().unwrap().is_none());
        kill_process(leader.0.id()).unwrap();
        assert!(sentinel.0.try_wait().unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_supports_ungrouped_children_and_rejects_broadcast_ids() {
        use std::os::unix::process::ExitStatusExt;
        let mut child = CleanupChild(
            std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap(),
        );
        for pid in [0, 1, u32::MAX] {
            assert_eq!(
                kill_process(pid).unwrap_err().kind(),
                std::io::ErrorKind::InvalidInput
            );
        }
        kill_process(child.0.id()).unwrap();
        assert_eq!(child.0.wait().unwrap().signal(), Some(9));
        kill_process(child.0.id()).unwrap();
    }

    #[test]
    fn explicit_port_is_only_accepted_for_web() {
        for (target, port, valid) in [
            ("web", "8123", true),
            ("web", "65536", false),
            ("ios", "8123", false),
        ] {
            let matches = cli()
                .get_matches_from_safe(vec!["pax-cli", "run", "--target", target, "--port", port])
                .unwrap();
            let result = run_context(matches.subcommand_matches("run").unwrap(), Arc::default());
            assert_eq!(result.is_ok(), valid);
            if let Ok(context) = result {
                assert_eq!(context.port, Some(8123));
            }
        }
    }

    #[test]
    fn mobile_release_run_disables_designtime_and_hot_reload() {
        for target in ["ios", "ipados", "ipad", "android"] {
            let matches = cli()
                .get_matches_from_safe(vec![
                    "pax-cli",
                    "run",
                    "--target",
                    target,
                    "--release",
                    "--hot-reload",
                    "all",
                    "--libdev-mode",
                    "false",
                    "--ios-device",
                    "device:test-udid",
                    "--ios-development-team",
                    "TESTTEAM",
                ])
                .unwrap();
            let ctx =
                run_context(matches.subcommand_matches("run").unwrap(), Arc::default()).unwrap();
            assert!(ctx.is_release && ctx.should_also_run);
            assert!(!ctx.should_run_designtime);
            assert_eq!(ctx.hot_reload, Some(HotReloadMode::Off));
            assert_eq!(ctx.ios_device.as_deref(), Some("device:test-udid"));
            assert_eq!(ctx.ios_development_team.as_deref(), Some("TESTTEAM"));
            assert_eq!(matches!(ctx.target, RunTarget::iOS), target == "ios");
        }
    }

    #[test]
    fn debug_run_retains_designtime_and_reload_policy() {
        for lane in [None, Some("all"), Some("off")] {
            let mut argv = vec![
                "pax-cli",
                "run",
                "--target",
                "ipados",
                "--libdev-mode",
                "false",
            ];
            if let Some(lane) = lane {
                argv.extend(["--hot-reload", lane]);
            }
            let matches = cli().get_matches_from_safe(argv).unwrap();
            let ctx =
                run_context(matches.subcommand_matches("run").unwrap(), Arc::default()).unwrap();
            assert!(!ctx.is_release);
            assert!(ctx.should_run_designtime && ctx.should_also_run);
            assert_eq!(ctx.hot_reload, lane.map(|lane| lane.parse().unwrap()));
        }
    }

    #[test]
    fn release_run_does_not_enable_unvalidated_desktop_paths() {
        for target in ["web", "macos"] {
            let matches = cli()
                .get_matches_from_safe(vec!["pax-cli", "run", "--release", "--target", target])
                .unwrap();
            let error = run_context(matches.subcommand_matches("run").unwrap(), Arc::default())
                .err()
                .unwrap();
            assert!(error.to_string().contains("use build --release"));
        }
    }

    #[test]
    fn normalize_libdev_accepts_bare_flag() {
        let normalized =
            normalize_cli_args(vec!["pax-cli".into(), "build".into(), "--libdev".into()])
                .expect("bare libdev should normalize");

        assert_eq!(normalized, vec!["pax-cli", "build", "--libdev"]);
    }

    #[test]
    fn normalize_libdev_accepts_explicit_value() {
        let normalized = normalize_cli_args(vec![
            "pax-cli".into(),
            "build".into(),
            "--libdev=false".into(),
        ])
        .expect("explicit libdev should normalize");

        assert_eq!(normalized, vec!["pax-cli", "build", "--libdev-mode=false"]);
    }

    #[test]
    fn normalize_libdev_preserves_following_positional_path() {
        let normalized = normalize_cli_args(vec![
            "pax-cli".into(),
            "create".into(),
            "--libdev".into(),
            "my-project".into(),
        ])
        .expect("libdev should not consume non-mode positional values");

        assert_eq!(
            normalized,
            vec!["pax-cli", "create", "--libdev", "my-project"]
        );
    }

    #[test]
    fn format_defaults_to_current_directory() {
        let matches = cli()
            .get_matches_from_safe(vec!["pax-cli", "format"])
            .unwrap();
        let args = matches.subcommand_matches("format").unwrap();
        assert_eq!(args.value_of("format-path"), Some("."));
    }

    #[test]
    fn auto_libdev_detects_workspace_examples_and_tests_only() {
        let workspace_root = local_pax_workspace_root().expect("test should run in Pax workspace");

        assert!(auto_libdev_mode_for_project(
            &workspace_root.join("examples/fixtures/increment")
        ));
        assert!(auto_libdev_mode_for_project(
            &workspace_root.join("examples/fixtures/starter-project")
        ));
        assert!(auto_libdev_mode_for_project(
            &workspace_root.join("tests").join("src").join("path-test")
        ));
        assert!(!auto_libdev_mode_for_project(
            &workspace_root.join("pax-cli")
        ));
        assert!(!auto_libdev_mode_for_project(&std::env::temp_dir()));
    }
}
