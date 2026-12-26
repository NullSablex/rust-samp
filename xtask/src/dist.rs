//! `cargo xtask dist`: builds a plugin of this workspace for both servers'
//! platforms and copies the two binaries into `dist/`.
//!
//! The Linux `.so` (`i686-unknown-linux-gnu`) and the Windows `.dll` — MSVC
//! (`i686-pc-windows-msvc`) by default, the only Windows ABI with native
//! open.mp support, or MinGW (`i686-pc-windows-gnu`) with `--samp-only`. From
//! a Linux host the `.dll` goes through `cargo xwin`; from a Windows host the
//! `.so` goes through `cross` (Docker).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

pub struct Options {
    /// The workspace package to build, e.g. `counter`.
    pub package: String,
    /// SA-MP only: the plugin's `samp-only` feature, MinGW on Windows.
    pub samp_only: bool,
    /// The cargo profile (`release` by default).
    pub profile: String,
}

const LINUX: &str = "i686-unknown-linux-gnu";
const MSVC: &str = "i686-pc-windows-msvc";
const MINGW: &str = "i686-pc-windows-gnu";

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    target_directory: PathBuf,
    workspace_root: PathBuf,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    crate_types: Vec<String>,
}

pub fn run(options: &Options) -> Result<bool> {
    let metadata = metadata()?;
    let package = metadata
        .packages
        .iter()
        .find(|p| p.name == options.package)
        .with_context(|| format!("no package `{}` in the workspace", options.package))?;
    let lib = package
        .targets
        .iter()
        .find(|t| t.crate_types.iter().any(|c| c == "cdylib"))
        .with_context(|| {
            format!(
                "`{}` builds no cdylib, so there is no plugin to ship",
                package.name
            )
        })?
        .name
        .replace('-', "_");

    let dist = metadata.workspace_root.join("dist");
    std::fs::create_dir_all(&dist).with_context(|| format!("creating {}", dist.display()))?;
    let windows = if options.samp_only { MINGW } else { MSVC };
    let host_is_windows = cfg!(windows);

    for (target, tool, file) in [
        (
            LINUX,
            if host_is_windows {
                Tool::Cross
            } else {
                Tool::Cargo
            },
            format!("lib{lib}.so"),
        ),
        (
            windows,
            if host_is_windows || options.samp_only {
                Tool::Cargo
            } else {
                Tool::Xwin
            },
            format!("{lib}.dll"),
        ),
    ] {
        println!("building {} for {target}", package.name);
        build(&metadata.workspace_root, options, target, tool)?;
        // `dev` writes to `debug/`; every other profile to its own name.
        let dir = if options.profile == "dev" {
            "debug"
        } else {
            options.profile.as_str()
        };
        let built = metadata.target_directory.join(target).join(dir).join(&file);
        let shipped = dist.join(file.trim_start_matches("lib"));
        std::fs::copy(&built, &shipped)
            .with_context(|| format!("copying {} — did the build produce it?", built.display()))?;
        println!("  -> {}", shipped.display());
    }
    Ok(true)
}

#[derive(Clone, Copy)]
enum Tool {
    Cargo,
    Xwin,
    Cross,
}

fn build(root: &Path, options: &Options, target: &str, tool: Tool) -> Result<()> {
    // `cross` brings its own toolchain; the other two build with the one
    // `rust-toolchain.toml` pins, which may lack the target. A no-op when
    // it is already installed.
    if !matches!(tool, Tool::Cross) {
        let status = Command::new("rustup")
            .current_dir(root)
            .args(["target", "add", target])
            .status()
            .context("running rustup to add the target")?;
        if !status.success() {
            bail!("rustup could not add {target}");
        }
    }
    let mut command = match tool {
        Tool::Cargo => cargo(["build"]),
        Tool::Xwin => cargo(["xwin", "build", "--xwin-arch", "x86"]),
        Tool::Cross => {
            let mut c = Command::new("cross");
            c.arg("build");
            c
        }
    };
    command.current_dir(root).args([
        "-p",
        &options.package,
        "--profile",
        &options.profile,
        "--target",
        target,
    ]);
    if options.samp_only {
        command.args(["--features", "samp-only"]);
    }
    let status = command.status().with_context(|| match tool {
        Tool::Cargo => "running cargo".to_owned(),
        Tool::Xwin => "running cargo xwin — install it with `cargo install cargo-xwin`".to_owned(),
        Tool::Cross => {
            "running cross — install it with `cargo install cross` (needs Docker)".to_owned()
        }
    })?;
    if !status.success() {
        bail!("the build for {target} failed");
    }
    Ok(())
}

fn cargo<const N: usize>(args: [&str; N]) -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.args(args);
    command
}

/// The root workspace, as `cargo metadata` describes it.
fn metadata() -> Result<Metadata> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask has no parent directory")?;
    let output = cargo(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root)
        .output()
        .context("running cargo metadata")?;
    if !output.status.success() {
        bail!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    serde_json::from_slice(&output.stdout).context("reading cargo metadata")
}
