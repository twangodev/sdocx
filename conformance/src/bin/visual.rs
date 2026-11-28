use std::path::{Path, PathBuf};

use clap::Parser;
use sdocx_conformance::image::MetricsOptions;
use sdocx_conformance::visual::{VisualConfig, read_fixtures, run_visual};

#[derive(Debug, Parser)]
#[command(about = "Compare SDK PNG/PDF output with locked Samsung exports")]
struct Args {
    #[arg(long, env = "SDOCX_CORPUS_DIR", default_value = "hf")]
    corpus_dir: PathBuf,
    #[arg(long, default_value = "conformance/corpus.json")]
    manifest: PathBuf,
    #[arg(long = "fixture")]
    fixtures: Vec<String>,
    #[arg(long, default_value = "target/debug/sdocx-cli")]
    cli: PathBuf,
    #[arg(long, default_value="png", value_parser=["png", "pdf"])]
    format: String,
    #[arg(long = "font")]
    fonts: Vec<PathBuf>,
    #[arg(long)]
    output: PathBuf,
    #[arg(long, default_value_t=16, value_parser=clap::value_parser!(u8).range(0..=254))]
    channel_threshold: u8,
    #[arg(long, default_value_t=32, value_parser=clap::value_parser!(u8).range(0..=254))]
    ink_threshold: u8,
    #[arg(long, default_value_t=1, value_parser=clap::value_parser!(u8).range(0..=5))]
    tolerance: u8,
    #[arg(long, env = "SDOCX_PDF_PYTHON", default_value = "python3")]
    pdf_python: PathBuf,
}

fn main() {
    if let Err(error) = execute(Args::parse()) {
        eprintln!("Visual comparison failed: {error}");
        std::process::exit(1);
    }
}
fn execute(args: Args) -> sdocx_conformance::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("no workspace root")?;
    let workspace_path = |path: PathBuf| {
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    };
    let fixtures = read_fixtures(
        &workspace_path(args.manifest),
        &workspace_path(args.corpus_dir),
        &args.fixtures,
    )?;
    run_visual(
        &fixtures,
        &VisualConfig {
            cli: workspace_path(args.cli),
            output: workspace_path(args.output),
            format: args.format,
            fonts: args.fonts.into_iter().map(workspace_path).collect(),
            options: MetricsOptions {
                channel_threshold: args.channel_threshold,
                ink_threshold: args.ink_threshold,
                tolerance: args.tolerance,
            },
            python: args.pdf_python,
        },
        root,
    )?;
    Ok(())
}
