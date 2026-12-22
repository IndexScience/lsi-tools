//! Only a fixture writer for the two published excerpts, not a production indexer.
use anyhow::{ensure, Result};
use flate2::{write::ZlibEncoder, Compression};
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};
use tantivy::{
    doc,
    schema::{Schema, INDEXED, STORED, STRING, TEXT},
    Index,
};

#[derive(Deserialize)]
struct Record {
    title: String,
    doi: String,
    authors: Vec<String>,
    publication_date: String,
    version: String,
    source: String,
    xml_sha256: String,
    rights: String,
    license: String,
    section: String,
    section_id: String,
    paragraph: usize,
    excerpt: String,
}

fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn compressed(v: Value) -> Result<Vec<u8>> {
    let mut writer = ZlibEncoder::new(Vec::new(), Compression::default());
    serde_json::to_writer(&mut writer, &v)?;
    Ok(writer.finish()?)
}

struct Catalogues {
    docs: Connection,
    cat: Connection,
    meta: Connection,
}

impl Catalogues {
    fn new(dir: &Path) -> Result<Self> {
        let docs = Connection::open(dir.join("occurrences.sqlite"))?;
        docs.execute_batch("CREATE TABLE documents(ordinal INTEGER PRIMARY KEY,corpus,name,doi,xml_sha,projection_sha,metadata_json);
            CREATE TABLE blocks(document,chunk_index,start,end,payload_hash,source_chunk_id,PRIMARY KEY(document,chunk_index));")?;
        let cat = Connection::open(dir.join("catalogue.sqlite"))?;
        cat.execute_batch(
            "CREATE TABLE editions(d INTEGER PRIMARY KEY,xml_sha,projection_sha,details)",
        )?;
        let meta = Connection::open(dir.join("metadata.sqlite"))?;
        meta.execute_batch(
            "PRAGMA user_version=1; CREATE TABLE provenance(name,value);
            CREATE TABLE edition_meta(d INTEGER PRIMARY KEY,xml,projection,details);
            CREATE TABLE aliases(doi,d);",
        )?;
        let refs = Connection::open(dir.join("references.sqlite"))?;
        // Do not manufacture a citation between the articles.
        refs.execute_batch(
            "PRAGMA user_version=1; CREATE TABLE provenance(name,value);
            CREATE TABLE entries(doi,d,n);",
        )?;
        Ok(Self { docs, cat, meta })
    }
    fn add(&self, d: usize, r: &Record) -> Result<()> {
        let checksum = sha(r.excerpt.as_bytes());
        let length = r.excerpt.chars().count();
        let locator = format!(
            "/article/body/sec[@id='{}']/p[{}]",
            r.section_id, r.paragraph
        );
        let md = json!({"title":r.title,"version":format!("{} · excerpt",r.version)});
        self.docs.execute(
            "INSERT INTO documents VALUES(?,'elife',?,?,?,?,?)",
            params![
                d,
                r.version,
                r.doi.to_lowercase(),
                r.xml_sha256,
                checksum,
                md.to_string()
            ],
        )?;
        self.docs.execute(
            "INSERT INTO blocks VALUES(?,0,0,?,?,?)",
            params![d, length, checksum, locator],
        )?;
        let detail = json!({
            "authors":r.authors,"references":[],"mentions":[],"figures":[],
            "license_evidence":[{"copyright":r.rights,"license":r.license,
                "source":r.source,"locator":locator,"scope":"one verbatim sentence"}]
        });
        self.cat.execute(
            "INSERT INTO editions VALUES(?,?,?,?)",
            params![d, r.xml_sha256, checksum, compressed(detail)?],
        )?;
        let extra = json!({"tables":[],"sections":[[0,length,r.section]],
            "article_type":"excerpt","source_year":r.publication_date[..4].parse::<u16>()?,
            "source_publication_dates":[r.publication_date],
            "citation_label":format!("{} · {} (excerpt)",r.rights,r.section)});
        self.meta.execute(
            "INSERT INTO edition_meta VALUES(?,?,?,?)",
            params![d, r.xml_sha256, checksum, compressed(extra)?],
        )?;
        Ok(())
    }
}

fn inventory(dir: &Path, prefix: &str) -> Result<Value> {
    let mut files = json!({});
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        let name = p.file_name().unwrap().to_string_lossy();
        if !p.is_file() || name.ends_with(".lock") {
            continue;
        }
        let bytes = fs::read(&p)?;
        files[format!("{prefix}/{name}")] = json!({"bytes":bytes.len(),"sha256":sha(&bytes)});
    }
    Ok(files)
}

pub fn build(dest: &Path) -> Result<String> {
    let source = include_bytes!("excerpts.json");
    let records: Vec<Record> = serde_json::from_slice(source)?;
    ensure!(records.len() == 2, "expected two papers");
    fs::create_dir(dest)?;
    let core = dest.join("core");
    let data = core.join("data");
    let search = core.join("search/chunks");
    fs::create_dir_all(&data)?;
    fs::create_dir_all(&search)?;
    let catalogues = Catalogues::new(&data)?;
    let mut schema = Schema::builder();
    let text = schema.add_text_field("text", TEXT);
    let doc = schema.add_i64_field("document", STORED | INDEXED);
    let chunk = schema.add_i64_field("chunk", STORED | INDEXED);
    let collection = schema.add_text_field("collection", STRING);
    let temp = tempfile::tempdir()?;
    let index = Index::create_in_dir(temp.path(), schema.build())?;
    let mut writer = index.writer_with_num_threads(1, 20_000_000)?;
    let mut frames = fs::File::create(data.join("frames.bin"))?;
    let mut raw = vec![];
    for (d, r) in records.iter().enumerate() {
        catalogues.add(d, r)?;
        let bytes = zstd::bulk::compress(r.excerpt.as_bytes(), 1)?;
        frames.write_all(&(raw.len() as u64).to_le_bytes())?;
        frames.write_all(&(bytes.len() as u32).to_le_bytes())?;
        frames.write_all(&(r.excerpt.len() as u32).to_le_bytes())?;
        raw.extend(bytes);
        writer.add_document(
            doc!(doc=>d as i64,chunk=>0_i64,collection=>"elife",text=>r.excerpt.as_str()),
        )?;
    }
    drop((catalogues, frames));
    writer.commit()?;
    writer.wait_merging_threads()?;
    drop(index);
    for entry in fs::read_dir(temp.path())? {
        let file = entry?;
        if file.file_type()?.is_file() && !file.file_name().to_string_lossy().ends_with(".lock") {
            fs::copy(file.path(), search.join(file.file_name()))?;
        }
    }
    fs::write(data.join("papers.zst"), raw)?;
    fs::write(data.join("sources.json"), source)?;
    let manifest = json!({"scope":"Two eLife excerpts; ranges refer to the excerpts, not entire articles.",
        "editions":2,"passages":2,"files":inventory(&data,"data")?});
    fs::write(
        core.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    let mut files = inventory(&data, "core/data")?;
    files["core/manifest.json"] = inventory(&core, "core")?["core/manifest.json"].take();
    let release = json!({"schema":"lsi-modular-1","editions":2,"passages":2,"scope":"sleep-excerpts-v1",
        "modules":{"text":{"files":files},"search":{"files":inventory(&search,"core/search/chunks")?},
                   "figures":{"files":{}},"tables":{"files":{}}}});
    let bytes = serde_json::to_vec_pretty(&release)?;
    fs::write(dest.join("release.json"), &bytes)?;
    Ok(sha(&bytes))
}
