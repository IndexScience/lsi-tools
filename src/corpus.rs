//! Canonical text lives in independent Zstandard frames. Offsets in the
//! catalogue count Unicode scalar values, not UTF-8 bytes.
use crate::release::{hash, Release};
use anyhow::{bail, ensure, Context, Result};
use flate2::read::ZlibDecoder;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::Read,
    os::unix::fs::FileExt,
    path::Path,
};

pub const PREFIX: &str = "corpus-0589831746ea-d";
#[derive(Debug, PartialEq, Eq)]
pub enum Object<'a> {
    Paper,
    Chunk(usize),
    Figure(&'a str),
    Table(&'a str),
}

fn number(s: &str) -> Result<usize> {
    ensure!(
        s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0')),
        "invalid ID"
    );
    Ok(s.parse()?)
}
pub fn parse_id(id: &str) -> Result<(usize, Object<'_>)> {
    let tail = id
        .strip_prefix(PREFIX)
        .context("use an exact ID returned by this release")?;
    // Parse fragments first: a node key such as n-c123 also contains "-c".
    if let Some((d, object)) = tail.split_once('#') {
        let (tag, key) = object.split_once('/').context("bad object ID")?;
        let hex = key.strip_prefix("n-").context("bad node ID")?;
        ensure!(
            !hex.is_empty()
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "invalid node ID"
        );
        return Ok((
            number(d)?,
            match tag {
                "fig" => Object::Figure(key),
                "table" => Object::Table(key),
                _ => bail!("unknown object"),
            },
        ));
    }
    if let Some((d, k)) = tail.split_once("-c") {
        return Ok((number(d)?, Object::Chunk(number(k)?)));
    }
    Ok((number(tail)?, Object::Paper))
}
pub fn edition(id: &str) -> Result<usize> {
    let (d, k) = parse_id(id)?;
    ensure!(k == Object::Paper, "use an edition ID");
    Ok(d)
}
pub fn items(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn decode(blob: &[u8]) -> Result<Value> {
    let mut decoded = Vec::new();
    ZlibDecoder::new(blob)
        .take(128 << 20)
        .read_to_end(&mut decoded)?;
    Ok(serde_json::from_slice(&decoded)?)
}
pub fn ro(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    Ok(db)
}

pub struct Reader<'a> {
    pub release: &'a Release,
    pub db: Connection,
    pub cat: Connection,
    pub meta: Connection,
    pub cites: Connection,
    frames: File,
    blob: File,
}
pub struct Block {
    pub start: usize,
    pub end: usize,
    pub sha: String,
    pub locator: Value,
}
pub struct Paper {
    pub d: usize,
    pub doc: Value,
    pub details: Value,
    pub extra: Value,
    text: String,
    bytes: Vec<usize>,
}
impl Paper {
    pub fn len(&self) -> usize {
        self.bytes.len() - 1
    }
    pub fn slice(&self, a: usize, b: usize) -> Result<&str> {
        ensure!(a <= b && b <= self.len(), "invalid source range {a}..{b}");
        Ok(&self.text[self.bytes[a]..self.bytes[b]])
    }
    pub fn block(&self, b: &Block) -> Result<&str> {
        let t = self.slice(b.start, b.end)?;
        ensure!(hash(t.as_bytes()) == b.sha, "passage digest mismatch");
        Ok(t)
    }
}

impl<'a> Reader<'a> {
    pub fn open(release: &'a Release) -> Result<Self> {
        let path = |s: &str| release.file(&format!("core/data/{s}"));
        let raw = fs::read(release.file("core/manifest.json")?)?;
        ensure!(
            hash(&raw) == release.manifest.modules["text"].files["core/manifest.json"].sha256,
            "wrong core manifest"
        );
        let core: Value = serde_json::from_slice(&raw)?;
        let db = ro(&path("occurrences.sqlite")?)?;
        let cat = ro(&path("catalogue.sqlite")?)?;
        let meta = ro(&path("metadata.sqlite")?)?;
        let cites = ro(&path("references.sqlite")?)?;
        for conn in [&meta, &cites] {
            ensure!(
                conn.query_row("PRAGMA user_version", [], |r| r.get::<_, usize>(0))? == 1,
                "unknown catalogue version"
            );
            let mut q =
                conn.prepare("SELECT name,value FROM provenance WHERE name LIKE 'data/%'")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let key: String = r.get(0)?;
                ensure!(
                    core["files"][&key]["sha256"] == r.get::<_, String>(1)?,
                    "catalogue mismatch for {key}"
                );
            }
        }
        let frames = File::open(path("frames.bin")?)?;
        ensure!(
            frames.metadata()?.len() == release.manifest.editions as u64 * 16,
            "inconsistent edition count"
        );
        Ok(Self {
            release,
            db,
            cat,
            meta,
            cites,
            frames,
            blob: File::open(path("papers.zst")?)?,
        })
    }

    pub fn ranges(&self, d: usize) -> Result<Vec<(usize, usize, usize)>> {
        let mut q = self.db.prepare_cached(
            "SELECT chunk_index,start,end FROM blocks WHERE document=? ORDER BY chunk_index",
        )?;
        let rows = q.query_map([d], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn block(&self, d: usize, k: usize) -> Result<Block> {
        let sql = "SELECT start,end,payload_hash,CAST(source_chunk_id AS TEXT)
                 FROM blocks WHERE document=? AND chunk_index=?";
        self.db
            .prepare_cached(sql)?
            .query_row([d, k], |r| {
                Ok(Block {
                    start: r.get(0)?,
                    end: r.get(1)?,
                    sha: r.get(2)?,
                    locator: json!(r.get::<_, Option<String>>(3)?),
                })
            })
            .context("unknown passage")
    }

    pub fn document(&self, d: usize) -> Result<Value> {
        let sql = "SELECT corpus,name,doi,xml_sha,projection_sha,CAST(metadata_json AS TEXT)
                 FROM documents WHERE ordinal=?";
        let (corpus, name, doi, xml, projection, raw): (
            String,
            String,
            Option<String>,
            String,
            String,
            String,
        ) = self
            .db
            .prepare_cached(sql)?
            .query_row([d], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .context("unknown edition")?;
        let m: Value = serde_json::from_str(&raw)?;
        let mut q = self
            .meta
            .prepare_cached("SELECT doi FROM aliases WHERE d=? ORDER BY doi")?;
        let aliases = q
            .query_map([d], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let id = format!("{PREFIX}{d}");
        let alias = (aliases.len() == 1).then(|| &aliases[0]);
        let work = doi
            .as_ref()
            .filter(|v| !v.is_empty())
            .map(|v| format!("doi:{v}"))
            .unwrap_or_else(|| id.clone());
        let mut version = m
            .get("version")
            .filter(|v| !v.is_null())
            .unwrap_or(&m["article_version"])
            .clone();
        if version.is_null() {
            if let (Some(a), Some(base)) = (alias, &doi) {
                if let Some(s) = a
                    .strip_prefix(&format!("{base}."))
                    .filter(|s| s.parse::<u64>().is_ok())
                {
                    version = json!(format!("v{s}"));
                }
            }
        }
        let label = if !version.is_null() {
            version
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| version.to_string())
        } else if let Some(a) = alias {
            a.clone()
        } else {
            name.rsplit('/').next().unwrap_or(&name).to_owned()
        };
        Ok(
            json!({"id":id,"work_id":work,"collection":corpus,"title":m["title"].as_str().unwrap_or(&name),
        "doi":doi,"version":version,"edition_label":format!("{corpus} · {label} · d{d}"),"edition_aliases":aliases,
        "version_doi":alias,"source_sha256":xml,"projection_sha256":projection,"text_available":true}),
        )
    }
    fn metadata(&self, d: usize, doc: &Value) -> Result<(Value, Value)> {
        let read = |db: &Connection, sql: &str| -> Result<Value> {
            let (xml, projection, raw): (String, String, Vec<u8>) = db
                .prepare_cached(sql)?
                .query_row([d], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            ensure!(
                doc["source_sha256"] == xml && doc["projection_sha256"] == projection,
                "wrong edition metadata"
            );
            decode(&raw)
        };
        Ok((
            read(
                &self.cat,
                "SELECT xml_sha,projection_sha,details FROM editions WHERE d=?",
            )?,
            read(
                &self.meta,
                "SELECT xml,projection,details FROM edition_meta WHERE d=?",
            )?,
        ))
    }
    pub fn paper(&self, d: usize) -> Result<Paper> {
        ensure!(d < self.release.manifest.editions, "unknown edition");
        let mut doc = self.document(d)?;
        let (details, extra) = self.metadata(d, &doc)?;
        for key in ["citation_label", "source_year"] {
            doc[key] = extra[key].clone();
        }
        let mut frame = [0; 16];
        self.frames.read_exact_at(&mut frame, d as u64 * 16)?;
        let off = u64::from_le_bytes(frame[..8].try_into()?);
        let size = u32::from_le_bytes(frame[8..12].try_into()?) as usize;
        let expected = u32::from_le_bytes(frame[12..].try_into()?) as usize;
        ensure!(
            size <= 256 << 20 && expected <= 256 << 20,
            "oversized frame"
        );
        let mut data = vec![0; size];
        self.blob.read_exact_at(&mut data, off)?;
        let raw = zstd::bulk::decompress(&data, expected)?;
        ensure!(
            raw.len() == expected && doc["projection_sha256"] == hash(&raw),
            "edition text checksum mismatch"
        );
        let text = String::from_utf8(raw)?;
        let bytes = text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        Ok(Paper {
            d,
            doc,
            details,
            extra,
            text,
            bytes,
        })
    }

    pub fn doi_ids(&self, doi: &str) -> Result<Vec<usize>> {
        if doi.is_empty() {
            return Ok(Vec::new());
        }
        let mut ids = std::collections::BTreeSet::new();
        for (db, sql) in [
            (&self.db, "SELECT ordinal FROM documents WHERE doi=?"),
            (&self.meta, "SELECT d FROM aliases WHERE doi=?"),
        ] {
            let mut q = db.prepare_cached(sql)?;
            for id in q.query_map([doi], |r| r.get::<_, usize>(0))? {
                ids.insert(id?);
            }
        }
        Ok(ids.into_iter().collect())
    }
    pub fn resolve(&self, id: &str) -> Result<Value> {
        let ids = if id.starts_with(PREFIX) {
            vec![edition(id)?]
        } else {
            self.doi_ids(&normalize(id))?
        };
        let mut matches = Vec::new();
        for d in ids {
            let mut doc = self.document(d)?;
            let (info, extra) = self.metadata(d, &doc)?;
            for key in ["authors", "license_evidence"] {
                doc[key] = info[key].clone();
            }
            doc["publication_dates"] = extra["source_publication_dates"].clone();
            doc["article_type"] = extra["article_type"].clone();
            matches.push(doc);
        }
        Ok(
            json!({"ambiguous":matches.len()>1,"matches":matches,"identity_policy":"Exact DOI or edition ID. Order is not recency."}),
        )
    }
}

pub fn normalize(s: &str) -> String {
    let s = s.trim().to_lowercase();
    for p in [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ] {
        if let Some(v) = s.strip_prefix(p) {
            return v.trim().into();
        }
    }
    s
}
