mod build;
mod deps;
mod source;

use dopamine_launcher_core::config::find_workspace_root;
use dopamine_launcher_core::updater::{fetch_latest_release, update_repo, CRATE_VERSION};
use std::io::{self, Write};
use std::path::PathBuf;

#[derive(Debug, Clone)]
struct CliOpts {
    root: Option<PathBuf>,
    launcher_bin: Option<PathBuf>,
    tag: Option<String>,
    repo: String,
    skip_deps: bool,
    skip_pull: bool,
    skip_build: bool,
    rebuild_client: bool,
    game_dir: Option<PathBuf>,
    allow_dirty: bool,
    restart: bool,
    check_deps: bool,
    help: bool,
}

impl Default for CliOpts {
    fn default() -> Self {
        Self {
            root: None,
            launcher_bin: None,
            tag: None,
            repo: update_repo(),
            skip_deps: false,
            skip_pull: false,
            skip_build: false,
            rebuild_client: false,
            game_dir: None,
            allow_dirty: false,
            restart: false,
            check_deps: false,
            help: false,
        }
    }
}

fn parse_cli(args: &[String]) -> Result<CliOpts, String> {
    let mut opts = CliOpts::default();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => opts.help = true,
            "--skip-deps" => opts.skip_deps = true,
            "--skip-pull" => opts.skip_pull = true,
            "--skip-build" => opts.skip_build = true,
            "--rebuild-client" => opts.rebuild_client = true,
            "--allow-dirty" => opts.allow_dirty = true,
            "--restart" => opts.restart = true,
            "--check-deps" => opts.check_deps = true,
            "--root" => {
                i += 1;
                if i >= args.len() {
                    return Err("--root requires a directory path".to_string());
                }
                opts.root = Some(PathBuf::from(&args[i]));
            }
            "--launcher-bin" => {
                i += 1;
                if i >= args.len() {
                    return Err("--launcher-bin requires an executable path".to_string());
                }
                opts.launcher_bin = Some(PathBuf::from(&args[i]));
            }
            "--tag" => {
                i += 1;
                if i >= args.len() {
                    return Err("--tag requires a release tag (e.g. v0.3.0)".to_string());
                }
                opts.tag = Some(args[i].clone());
            }
            "--repo" => {
                i += 1;
                if i >= args.len() {
                    return Err("--repo requires an owner/repo string".to_string());
                }
                opts.repo = args[i].clone();
            }
            "--game" => {
                i += 1;
                if i >= args.len() {
                    return Err("--game requires a Brawlhalla directory path".to_string());
                }
                opts.game_dir = Some(PathBuf::from(&args[i]));
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }
    Ok(opts)
}

fn print_help() {
    println!("DopamineBH Studio Updater v{CRATE_VERSION}");
    println!("Usage: DopamineBH-Updater [OPTIONS]");
    println!("  --root <path>         DopamineBH workspace/install directory (auto-detected if omitted)");
    println!("  --launcher-bin <path> Active DopamineBH Studio binary to replace after rebuilding");
    println!("  --tag <tag>           Target GitHub release tag (defaults to latest release)");
    println!("  --repo <owner/repo>   GitHub repository (default: Dopamine-Apostols/Dopamine)");
    println!("  --skip-deps           Skip checking/installing system, Rust, and .tools/ dependencies");
    println!("  --skip-pull           Skip pulling git/release source modifications");
    println!("  --skip-build          Skip rebuilding DopamineBH Studio launcher");
    println!("  --rebuild-client      Also rebuild native Brawlhalla client (`dopamine.py build`)");
    println!("  --game <path>         Steam Brawlhalla path (used with --rebuild-client)");
    println!("  --allow-dirty         Allow updating when git tree has uncommitted local changes (skips git pull)");
    println!("  --restart             Relaunch DopamineBH Studio after a successful update");
    println!("  --check-deps          Inspect required dependencies and print JSON summary");
    println!("  -h, --help            Show this help message");
}

fn emit_step(cur: u32, total: u32, label: &str) {
    println!("step {cur}/{total}: {label}");
    let _ = io::stdout().flush();
}

fn run_update(opts: CliOpts) -> Result<(), String> {
    if opts.check_deps {
        let status = deps::probe_dependencies();
        let report = serde_json::json!({
            "version": CRATE_VERSION,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "ready": status.all_ready(),
            "python": status.python.as_ref().map(|p| p.to_string_lossy().to_string()),
            "compiler": status.compiler.as_ref().map(|p| p.to_string_lossy().to_string()),
            "cargo": status.cargo.as_ref().map(|p| p.to_string_lossy().to_string()),
            "missingSystem": status.missing_system,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| report.to_string())
        );
        return Ok(());
    }

    let explicit_root = opts.root.is_some();
    let root = opts.root.unwrap_or_else(find_workspace_root);
    if !root.join("dopamine.py").is_file() {
        if explicit_root {
            return Err(format!(
                "Workspace root {} does not contain dopamine.py. Pass --root <path>.",
                root.display()
            ));
        }
        let cwd_str = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| ".".to_string());
        return Err(format!(
            "Could not locate an installed DopamineBH directory (checked current directory '{cwd_str}', executable directory, and default install paths). Run from your DopamineBH directory or pass --root <path>."
        ));
    }

    let total_steps = if opts.rebuild_client { 5 } else { 4 };

    // Step 1: Check / update system build deps + Rust/cargo
    let dep_status = if opts.skip_deps {
        emit_step(1, total_steps, "Skipping dependency checks (--skip-deps)");
        deps::probe_dependencies()
    } else {
        emit_step(1, total_steps, "Checking and updating system & Rust dependencies");
        deps::ensure_system_and_rust_deps()?
    };

    // Step 2: Pull latest modifications (git pull or GitHub release source tarball)
    let resolved_tag = if opts.skip_pull {
        emit_step(2, total_steps, "Skipping source pull (--skip-pull)");
        opts.tag.clone().unwrap_or_default()
    } else {
        let tag = match opts.tag.clone() {
            Some(t) if !t.trim().is_empty() => t,
            _ => {
                println!("Resolving latest release from {}...", opts.repo);
                fetch_latest_release(&opts.repo)?.tag_name
            }
        };
        emit_step(2, total_steps, &format!("Pulling modifications ({tag})"));
        let stamp = source::pull_modifications(&root, &opts.repo, &tag, opts.allow_dirty)?;
        println!(
            "Source synchronized to {} via {} {}",
            stamp.tag,
            stamp.source,
            if stamp.commit.is_empty() {
                String::new()
            } else {
                format!("({})", stamp.commit)
            }
        );
        tag
    };

    // Step 3: Sync portable .tools/ toolchain using the newly updated dopamine.py
    if opts.skip_deps {
        emit_step(3, total_steps, "Skipping portable toolchain sync (--skip-deps)");
    } else {
        emit_step(3, total_steps, "Updating portable toolchain (.tools/)");
        let py = dep_status
            .python
            .as_deref()
            .ok_or_else(|| "Python 3.11+ not found for `dopamine.py setup`.".to_string())?;
        deps::sync_portable_toolchain(&root, py)?;
    }

    // Step 4: Rebuild and install DopamineBH Studio launcher
    let installed_launcher = if opts.skip_build {
        emit_step(4, total_steps, "Skipping launcher rebuild (--skip-build)");
        build::resolve_target_launcher_bin(&root, opts.launcher_bin.as_deref())
    } else {
        emit_step(4, total_steps, "Rebuilding DopamineBH Studio launcher");
        build::rebuild_and_install_launcher(
            &root,
            opts.launcher_bin.as_deref(),
            &resolved_tag,
            dep_status.python.as_deref(),
        )?
    };

    // Step 5 (optional): Rebuild native Brawlhalla game client
    if opts.rebuild_client {
        emit_step(5, total_steps, "Rebuilding native Brawlhalla client");
        let py = dep_status
            .python
            .as_deref()
            .ok_or_else(|| "Python 3.11+ not found for `dopamine.py build`.".to_string())?;
        build::rebuild_native_client(&root, py, opts.game_dir.as_deref())?;
    }

    println!(
        "Update complete! Launcher ready at {}",
        installed_launcher.display()
    );
    if opts.restart && installed_launcher.is_file() {
        println!("Relaunching DopamineBH Studio...");
        build::launch_studio(&root, &installed_launcher)?;
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opts = match parse_cli(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            print_help();
            std::process::exit(2);
        }
    };

    if opts.help {
        print_help();
        return;
    }

    if let Err(e) = run_update(opts) {
        eprintln!("UPDATE FAILED: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_and_rejects_unknown() {
        let args: Vec<String> = [
            "DopamineBH-Updater",
            "--root",
            "/tmp/dbh",
            "--launcher-bin",
            "/tmp/dbh/dopamine-studio-linux",
            "--tag",
            "v0.3.0",
            "--repo",
            "Dopamine-Apostols/Dopamine",
            "--skip-deps",
            "--rebuild-client",
            "--game",
            "/tmp/brawlhalla",
            "--allow-dirty",
            "--restart",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let o = parse_cli(&args).expect("parse ok");
        assert_eq!(o.root, Some(PathBuf::from("/tmp/dbh")));
        assert_eq!(
            o.launcher_bin,
            Some(PathBuf::from("/tmp/dbh/dopamine-studio-linux"))
        );
        assert_eq!(o.tag.as_deref(), Some("v0.3.0"));
        assert_eq!(o.repo, "Dopamine-Apostols/Dopamine");
        assert!(o.skip_deps);
        assert!(o.rebuild_client);
        assert_eq!(o.game_dir, Some(PathBuf::from("/tmp/brawlhalla")));
        assert!(o.allow_dirty);
        assert!(o.restart);

        assert!(parse_cli(&["bin".into(), "--bogus".into()]).is_err());
        assert!(parse_cli(&["bin".into(), "--root".into()]).is_err());
    }
}
