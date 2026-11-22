mod benchmark;
mod evaluation;

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(about = "Measure RouteGuard fixture accuracy and scan performance")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Compare fixture diagnostics with annotated ground truth.
    Evaluate {
        #[arg(long, default_value = "tests/fixtures")]
        fixtures: PathBuf,
        #[arg(long, default_value = "evaluations/ground_truth/astro.json")]
        truth: PathBuf,
    },
    /// Scan generated Astro projects and report median timings.
    Benchmark {
        /// Test only this fixture size.
        #[arg(long, value_parser = clap::value_parser!(u32).range(2..=10000))]
        routes: Option<u32>,
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=100))]
        iterations: u32,
    },
}

fn main() -> anyhow::Result<()> {
    match Args::parse().command {
        Command::Evaluate { fixtures, truth } => evaluation::run(&fixtures, &truth),
        Command::Benchmark { routes, iterations } => benchmark::run(routes, iterations),
    }
}
