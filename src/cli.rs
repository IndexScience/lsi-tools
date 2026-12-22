use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{json, Value};
use std::{
    env,
    io::{self, Write},
    path::PathBuf,
};

#[derive(Parser)]
#[command(
    name = "lsi",
    version,
    about = "Search and read a local Life Science Index. No model, Python or server required."
)]
pub struct Cli {
    /// Bundle directory or managed installation (default: ~/.local/share/lsi).
    #[arg(long, env = "LSI_ROOT", hide_env_values = true, global = true)]
    root: Option<PathBuf>,
    /// Expected SHA-256 of release.json from the provider.
    #[arg(long, env = "LSI_SHA256", hide_env_values = true, global = true)]
    pub sha256: Option<String>,
    #[arg(short = 'f', long, global = true, value_enum, default_value = "text")]
    format: Format,
    /// Include all source metadata in JSON and print JSON instead of compact text.
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    pub command: Command,
}
#[derive(ValueEnum, Clone, Copy)]
enum Format {
    Text,
    Json,
}

#[derive(Subcommand)]
pub enum Command {
    /// Copy verified modules from a release directory or HTTPS mirror.
    Install(Install),
    /// Switch all installed modules to a new pinned release. Retains the old snapshot.
    Update(Install),
    /// Rehash installed files without making any changes.
    Verify {
        #[arg(value_enum, default_value = "core")]
        part: Part,
    },
    /// Show the release, number of editions and enabled modules.
    Inspect,
    /// Search passages using BM25, or find literal matches within an edition.
    Search(Search),
    /// Read exact text by ID; add --image for figure or table files.
    Fetch(Fetch),
    /// List all editions for an exact DOI, version DOI or edition ID.
    Resolve { identifier: String },
    /// Follow citations, figures, tables and neighboring passages.
    Relations(Relations),
}

#[derive(ValueEnum, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Core,
    Figures,
    Tables,
    Full,
}
impl Part {
    pub fn modules(self) -> &'static [&'static str] {
        match self {
            Self::Core => &["text", "search"],
            Self::Figures => &["figures"],
            Self::Tables => &["tables"],
            Self::Full => &["text", "search", "figures", "tables"],
        }
    }
}

#[derive(Args)]
pub struct Install {
    #[arg(value_enum, default_value = "core")]
    pub part: Part,
    /// Directory or HTTPS base URL containing release.json.
    #[arg(long, env = "LSI_SOURCE", hide_env_values = true)]
    pub from: Option<String>,
}

#[derive(Args)]
pub struct Search {
    /// Keywords (any term by default). Quote a multiword query in your shell.
    pub query: String,
    #[arg(long,default_value="chunk",value_parser=["chunk","passage"])]
    pub level: String,
    /// Limit results to one edition. Disables per-paper grouping.
    #[arg(long)]
    pub document: Option<String>,
    #[arg(long)]
    pub collection: Option<String>,
    /// Find a literal substring across passage boundaries, ignoring case.
    #[arg(long,requires="document",conflicts_with_all=["collection","all_terms"])]
    pub find: bool,
    #[arg(long)]
    pub all_terms: bool,
    #[arg(long, default_value_t = 10)]
    pub limit: usize,
    /// Number of top hits to consider before grouping (maximum 100).
    #[arg(long, default_value_t = 100)]
    pub candidates: usize,
    /// Maximum per group (0 means unlimited).
    #[arg(long, default_value_t = 1)]
    pub per_paper: usize,
    #[arg(long,default_value="version",value_parser=["version","work"])]
    pub group_by: String,
}

#[derive(Args)]
pub struct Fetch {
    #[arg(required=true,num_args=1..=20)]
    pub ids: Vec<String>,
    /// Unicode characters from the start of this object, not bytes.
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
    #[arg(long, default_value_t = 6000)]
    pub limit: usize,
    #[arg(long, default_value_t = 0)]
    pub context: usize,
    #[arg(long)]
    pub image: bool,
    /// Return only files identical to the original asset.
    #[arg(long, requires = "image")]
    pub original: bool,
    /// Destination for verified images (default: user cache).
    #[arg(long, requires = "image")]
    pub output_dir: Option<PathBuf>,
}

#[derive(Args)]
pub struct Relations {
    pub id: String,
    #[arg(long,default_value="references",value_parser=["references","cited-by","figures","tables","adjacent"])]
    pub kind: String,
    /// Adjacent only: -2 before, +2 after, 2 on each side.
    #[arg(short = 'n', allow_hyphen_values = true)]
    pub window: Option<String>,
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
}
impl Cli {
    pub fn data_root(&self) -> Result<PathBuf> {
        if let Some(r) = &self.root {
            return Ok(r.clone());
        }
        Ok(match env::var_os("XDG_DATA_HOME") {
            Some(p) => PathBuf::from(p),
            None => {
                PathBuf::from(env::var_os("HOME").context("specify --root")?).join(".local/share")
            }
        }
        .join("lsi"))
    }
    pub fn output(&self, data: Value, pin: Option<&str>) -> Result<()> {
        let mut out = io::stdout().lock();
        let pin = pin.or_else(|| data["sha256"].as_str());
        if self.verbose || matches!(self.format, Format::Json) {
            serde_json::to_writer(
                &mut out,
                &json!({"schema":"lsi-reader-1","release":pin,"data":data}),
            )?;
            writeln!(out)?;
        } else if let Some(rows) = data["results"]
            .as_array()
            .or_else(|| data["matches"].as_array())
        {
            if rows.is_empty() {
                writeln!(out, "No matches.")?;
            }
            for row in rows {
                let doc = if row["document"].is_object() {
                    &row["document"]
                } else {
                    row
                };
                writeln!(
                    out,
                    "{}  {}  {}",
                    row["id"].as_str().unwrap_or_default(),
                    doc["doi"].as_str().unwrap_or_default(),
                    doc["title"].as_str().unwrap_or_default()
                )?;
                if let Some(t) = row["text"].as_str() {
                    writeln!(out, "{t}")?;
                }
                if let Some(id) = doc["id"].as_str().filter(|s| row["id"] != *s) {
                    writeln!(out, "Paper: {id}")?;
                }
                if let Some(label) = doc["edition_label"]
                    .as_str()
                    .filter(|_| data["ambiguous"] == true)
                {
                    writeln!(out, "Edition: {label}")?;
                }
                if row["truncated"] == true {
                    writeln!(out, "[Preview; fetch the passage ID for full text.]")?;
                }
                if let Some(context) = row["context"][0]["text"].as_str() {
                    writeln!(out, "With context: {context}")?;
                }
                if let Some(assets) = row["images"].as_array() {
                    writeln!(
                        out,
                        "Image: {}",
                        row["image_status"].as_str().unwrap_or_default()
                    )?;
                    for asset in assets {
                        writeln!(out, "{}", asset["path"].as_str().unwrap_or_default())?;
                    }
                }
                if let Some(offset) = row["next_offset"].as_u64() {
                    writeln!(out, "Next: --offset {offset}")?;
                }
                if let Some(ts) = row["targets"].as_array() {
                    for t in ts {
                        writeln!(
                            out,
                            "  -> {}",
                            t["document_id"].as_str().unwrap_or_default()
                        )?;
                    }
                }
            }
            if let Some(offset) = data["next_offset"].as_u64() {
                writeln!(out, "Next: --offset {offset}")?;
            }
        } else {
            if data.is_null() {
                bail!("missing result")
            }
            writeln!(
                out,
                "{}",
                serde_json::to_string_pretty(&json!({"release":pin,"data":data}))?
            )?;
        }
        Ok(())
    }
}
