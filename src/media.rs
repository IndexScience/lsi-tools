//! Extract only the edition-bound asset requested, streaming verified blocks.
use crate::{
    cli::Fetch,
    corpus::{items, ro, Reader},
    release::{checked, valid_pin, FileInfo},
};
use anyhow::{ensure, Context, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

fn main_graphic(loc: &str) -> bool {
    ![
        "/inline-formula",
        "/disp-formula",
        "/inline-graphic",
        "/caption",
    ]
    .iter()
    .any(|x| loc.contains(x))
}
fn detect(b: &[u8]) -> (&'static str, &'static str) {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", "png")
    } else if b.starts_with(b"\xff\xd8\xff") {
        ("image/jpeg", "jpg")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        ("image/gif", "gif")
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        ("image/webp", "webp")
    } else if [b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"]
        .iter()
        .any(|p| b.starts_with(*p))
    {
        ("image/tiff", "tif")
    } else if b.starts_with(b"%PDF-") {
        ("application/pdf", "pdf")
    } else {
        ("application/octet-stream", "bin")
    }
}
fn export(db: &Connection, dir: &Path, sha: &str, size: u64, mime: &str) -> Result<PathBuf> {
    let mut tmp = NamedTempFile::new_in(dir)?;
    let mut h = Sha256::new();
    let mut q = db.prepare("SELECT seq,data FROM blocks WHERE sha=? ORDER BY seq")?;
    let mut rows = q.query([sha])?;
    let (mut seq, mut bytes) = (0, 0u64);
    let mut prefix = vec![];
    while let Some(row) = rows.next()? {
        ensure!(row.get::<_, usize>(0)? == seq, "missing asset block");
        let b = row.get_ref(1)?.as_blob()?;
        prefix.extend(b.iter().take(12 - prefix.len()).copied());
        bytes += b.len() as u64;
        ensure!(bytes <= size, "oversized asset");
        tmp.write_all(b)?;
        h.update(b);
        seq += 1;
    }
    let (actual, ext) = detect(&prefix);
    ensure!(
        actual == mime && bytes > 0 && bytes == size && format!("{:x}", h.finalize()) == sha,
        "asset verification failed"
    );
    let path = dir.join(format!("{sha}.{ext}"));
    if path.try_exists()? {
        ensure!(path.symlink_metadata()?.is_file(), "not a regular file");
        checked(
            File::open(&path)?,
            std::io::sink(),
            &FileInfo {
                bytes: size,
                sha256: sha.to_string(),
            },
        )?;
    } else {
        tmp.persist_noclobber(&path)?;
    }
    Ok(path)
}

impl Reader<'_> {
    pub fn assets(&self, out: &mut Value, obj: &Value, fig: bool, c: &Fetch) -> Result<()> {
        let graphics = items(&obj["graphics"]);
        let part = if fig { "figures" } else { "tables" };
        let main = graphics
            .iter()
            .filter(|v| v["locator"].as_str().is_some_and(main_graphic))
            .count();
        let mut found = 0;
        let mut images = vec![];
        if c.image && !graphics.is_empty() && self.release.has(part) {
            let db = ro(&self.release.file(&format!("{part}/catalogue.sqlite"))?)?;
            let mut q=db.prepare("SELECT xml,locator,href,sha,mime,size,credit,pin,version FROM installed WHERE id=? ORDER BY locator")?;
            let mut rows = q.query([out["id"].as_str().context("missing ID")?])?;
            while let Some(row) = rows.next()? {
                let string = |i: usize| row.get::<_, String>(i);
                let (xml, loc, href, sha, mime, pin) = (
                    string(0)?,
                    string(1)?,
                    string(2)?,
                    string(3)?,
                    string(4)?,
                    string(7)?,
                );
                let size: u64 = row.get(5)?;
                let credit: Value = serde_json::from_str(&string(6)?)?;
                ensure!(
                    row.get::<_, usize>(8)? == 2 && valid_pin(&sha) && valid_pin(&pin),
                    "unsupported shard"
                );
                ensure!(
                    out["document"]["source_sha256"] == xml
                        && graphics
                            .iter()
                            .any(|g| g["locator"] == loc && g["href"] == href),
                    "asset/edition mismatch"
                );
                let source = credit["source_asset_sha256"]
                    .as_str()
                    .context("missing source digest")?;
                ensure!(
                    valid_pin(source)
                        && credit["reading_sha256"] == sha
                        && credit.get("source_sha256").is_none_or(|v| *v == xml),
                    "invalid credit"
                );
                if c.original && source != sha {
                    continue;
                }

                let key = format!("{part}/{pin}.lsipack");
                let path = self.release.file(&key)?;
                ensure!(
                    self.release.manifest.modules[part].files[&key].sha256 == pin,
                    "unregistered shard"
                );
                let shard = ro(&path)?;
                let dest = match &c.output_dir {
                    Some(dir) => dir.clone(),
                    None => PathBuf::from(env::var_os("HOME").context("specify --output-dir")?)
                        .join(".cache/lsi/images"),
                };
                let mut ancestor = dest.as_path();
                while !ancestor.exists() {
                    ancestor = ancestor
                        .parent()
                        .filter(|s| !s.as_os_str().is_empty())
                        .unwrap_or(Path::new("."));
                }
                ensure!(
                    !ancestor.canonicalize()?.starts_with(&self.release.root),
                    "choose a directory outside the read-only bundle"
                );
                fs::create_dir_all(&dest)?;
                let file = export(&shard, &dest.canonicalize()?, &sha, size, &mime)?;
                if main_graphic(&loc) {
                    found += 1;
                }
                images.push(json!({"path":file,"sha256":sha,"mime_type":mime,"bytes":size,"locator":loc,
                    "role":if main_graphic(&loc){out["kind"].as_str().unwrap_or_default()}else{"attachment"},
                    "href":href,"credit":credit,"rendition":if source==sha{"original"}else{"reading"}}));
            }
        }
        let status = if main == 0 {
            "no_source_link"
        } else if !c.image {
            "not_requested"
        } else if found == 0 {
            if c.original {
                "original_not_installed"
            } else {
                "not_installed"
            }
        } else if found < main {
            "partial"
        } else {
            "available"
        };
        out["expected_graphics"] = json!(graphics.len());
        out["expected_main_graphics"] = json!(main);
        out["installed_main_graphics"] = json!(c.image.then_some(found));
        out["images"] = json!(images);
        out["main_graphic_status"] = json!(status);
        out["image_status"] = json!(if c.image { status } else { "not_requested" });
        Ok(())
    }
}
