//! Repository tooling, run as `cargo xtask <command>`.
//!
//! A host tool with its own workspace: the root workspace builds for i686,
//! and nothing here belongs in a plugin.

mod abi;
mod dist;
mod omp;
mod roundtrip;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "rust-samp repository tooling")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate `crates/samp-sdk/src/omp/generated/` from the open.mp SDK headers.
    GenOmp {
        /// Fail if the committed files differ from what would be generated.
        #[arg(long)]
        check: bool,
        /// The open.mp SDK checkout (default: `$OPENMP_SDK`, then the usual spots).
        #[arg(long)]
        sdk: Option<PathBuf>,
        /// The Windows headers cargo-xwin downloads (default: `$XWIN_CACHE`).
        #[arg(long)]
        xwin: Option<PathBuf>,
    },
    /// Check the SDK's vtable slots against the official server binaries.
    CheckAbi {
        /// The unpacked Linux server (default: `$OPENMP_LINUX_SERVER`, then the usual spots).
        #[arg(long)]
        linux: Option<PathBuf>,
        /// The unpacked Windows server (default: `$OPENMP_WIN_SERVER`, then the usual spots).
        #[arg(long)]
        win: Option<PathBuf>,
        /// Also check every slot in `crates/samp-sdk/src/omp/generated/`.
        #[arg(long)]
        generated: bool,
        /// The servers' release (e.g. `1.5.8`), to check an older one: methods
        /// it predates are skipped, moved ones checked at their old slot.
        #[arg(long)]
        release: Option<String>,
    },
    /// Print the vtable slots of one open.mp interface, for both ABIs.
    Vtable {
        /// The interface, e.g. `IPlayerPool`.
        class: String,
        /// The SDK header declaring it.
        #[arg(long, default_value = "player.hpp")]
        header: String,
        /// Print `slots!` entries instead of the table.
        #[arg(long)]
        rust: bool,
        /// Only methods whose signature contains this text.
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        sdk: Option<PathBuf>,
        #[arg(long)]
        xwin: Option<PathBuf>,
    },
    /// Build a plugin for Linux and Windows and copy both binaries into `dist/`.
    Dist {
        /// The workspace package to build, e.g. `counter`.
        #[arg(short, long)]
        package: String,
        /// SA-MP only: enables the plugin's `samp-only` feature and builds the
        /// `.dll` with MinGW instead of MSVC.
        #[arg(long)]
        samp_only: bool,
        /// The cargo profile.
        #[arg(long, default_value = "release")]
        profile: String,
    },
    /// Generate the showcase's set/get round trips from the generated wrappers.
    Roundtrip {
        /// Fail if the committed file differs from what would be generated.
        #[arg(long)]
        check: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::GenOmp { check, sdk, xwin } => omp::run(&omp::Options { check, sdk, xwin }),
        Command::CheckAbi {
            linux,
            win,
            generated,
            release,
        } => abi::run(&abi::Options {
            linux,
            win,
            generated,
            release,
        }),
        Command::Roundtrip { check } => roundtrip::run(check),
        Command::Dist {
            package,
            samp_only,
            profile,
        } => dist::run(&dist::Options {
            package,
            samp_only,
            profile,
        }),
        Command::Vtable {
            class,
            header,
            rust,
            filter,
            sdk,
            xwin,
        } => omp::inspect::run(&omp::inspect::Options {
            class,
            header,
            rust,
            filter,
            sdk,
            xwin,
        }),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
