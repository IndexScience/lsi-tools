//! Offline interface to a versioned Life Science Index.
mod cli;
mod corpus;
mod fetch;
mod media;
mod relations;
mod release;
mod search;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Command};
use corpus::Reader;
use serde_json::json;

fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = cli.data_root()?;
    match &cli.command {
        Command::Install(options) => cli.output(
            release::install(&root, options, false, cli.sha256.as_deref())?,
            None,
        ),
        Command::Update(options) => cli.output(
            release::install(&root, options, true, cli.sha256.as_deref())?,
            None,
        ),
        Command::Verify { part } => {
            cli.output(release::verify(&root, *part, cli.sha256.as_deref())?, None)
        }
        cmd => {
            let release = release::Release::open(&root, cli.sha256.as_deref())?;
            let reader = Reader::open(&release)?;
            let result = match cmd {
                Command::Search(args) => reader.search(args)?,
                Command::Fetch(args) => reader.fetch(args)?,
                Command::Resolve { identifier } => reader.resolve(identifier)?,
                Command::Relations(args) => reader.relations(args)?,
                Command::Inspect => json!({
                    "editions":release.manifest.editions,"passages":release.manifest.passages,
                    "levels":["chunk"],"routes":["bm25"],"relations":["adjacent","references","cited-by","figures","tables"],
                    "figures":release.has("figures"),"tables":release.has("tables"),
                    "vectors":false,"model_calls":0,
                }),
                _ => unreachable!(),
            };
            cli.output(result, Some(&release.pin))
        }
    }
}
