//! Rebuild the tiny example without a corpus, network access or model.
mod bundle;

use anyhow::{Context, Result};
use std::{env, path::PathBuf};

fn main() -> Result<()> {
    let dest = PathBuf::from(
        env::args_os()
            .nth(1)
            .context("usage: cargo run --example sleep -- NEW_DIRECTORY")?,
    );
    let digest = bundle::build(&dest)?;
    println!("{}  release.json", digest);
    Ok(())
}
