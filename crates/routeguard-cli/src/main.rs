mod output;

use clap::{Parser, Subcommand, ValueEnum};
use routeguard_core::{
    ScanOptions, Workspace,
    config::FrameworkSelection,
    models::{Severity, Status},
    scan,
};
use std::{io::IsTerminal, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    name = "routeguard",
    version,
    about = "Check Astro routes, navigation, and local sitemaps"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Scan an Astro project and print diagnostics.
    Scan {
        /// Astro project directory.
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Diagnostic output format.
        #[arg(long, value_enum, default_value_t = output::Format::Text)]
        format: output::Format,
        /// Exit with code 1 if a confirmed finding meets this severity.
        #[arg(long, value_enum, default_value_t = Threshold::None)]
        fail_on: Threshold,
        /// Override the configured framework selection.
        #[arg(long, value_enum)]
        framework: Option<FrameworkArg>,
        /// Compare this local sitemap, relative to the effective project root.
        #[arg(long, conflicts_with = "no_sitemap")]
        sitemap: Option<PathBuf>,
        /// Skip the configured sitemap comparison.
        #[arg(long)]
        no_sitemap: bool,
        /// Omit potential graph findings.
        #[arg(long)]
        no_potential: bool,
    },
    /// Serve read-only RouteGuard tools over stdio.
    Mcp {
        /// Trusted workspace directory. Requests must stay beneath this root.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum FrameworkArg {
    Auto,
    Astro,
}

#[derive(Clone, Copy, ValueEnum)]
enum Threshold {
    None,
    Info,
    Warning,
    Error,
}

impl Threshold {
    fn crossed(self, severity: Severity) -> bool {
        match self {
            Self::None => false,
            Self::Info => true,
            Self::Warning => severity >= Severity::Warning,
            Self::Error => severity >= Severity::Error,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .try_init();
    match run(cli.command) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("routeguard: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(command: Command) -> anyhow::Result<u8> {
    match command {
        Command::Scan {
            project,
            format,
            fail_on,
            framework,
            sitemap,
            no_sitemap,
            no_potential,
        } => {
            let workspace = Workspace::new(project)?;
            let options = ScanOptions {
                framework: framework.map(|framework| match framework {
                    FrameworkArg::Auto => FrameworkSelection::Auto,
                    FrameworkArg::Astro => FrameworkSelection::Astro,
                }),
                include_sitemap: if no_sitemap {
                    Some(false)
                } else {
                    sitemap.as_ref().map(|_| true)
                },
                sitemap_path: sitemap,
                include_potential: no_potential.then_some(false),
            };
            let report = scan(&workspace, ".", &options)?;
            output::write(&report, format, std::io::stdout().lock())?;
            Ok(u8::from(report.diagnostics.iter().any(|finding| {
                finding.status == Status::Confirmed && fail_on.crossed(finding.severity)
            })))
        }
        Command::Mcp { root } => {
            let workspace = Workspace::new(root)?;
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(routeguard_mcp::serve(workspace))
                .map_err(anyhow::Error::msg)?;
            Ok(0)
        }
    }
}
