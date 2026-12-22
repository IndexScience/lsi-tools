//! Entirely invented; the private corpus and its replay logs are not fixtures.
use flate2::{write::ZlibEncoder, Compression};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, process::Command};
use tantivy::{
    doc,
    schema::{Schema, INDEXED, STORED, STRING, TEXT},
    Index,
};

const DOC: &str = "corpus-0589831746ea-d0";
const OTHER: &str = "corpus-0589831746ea-d1";
// A legal hex node starting with 'c' contains the passage delimiter "-c".
const NODE: &str = "n-c234567890abcdef";
const TEXTS: [&str; 2] = [
    "Étoile. See α. Fig A. Mango orange.",
    "Plum and orange. See β.",
];
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn zip(v: Value) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(v.to_string().as_bytes()).unwrap();
    enc.finish().unwrap()
}
fn run(root: &Path, args: &[&str], expect: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_lsi"))
        .env_clear()
        .env("HOME", root)
        .arg("--root")
        .arg(root)
        .args(["-f", "json"])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.success(),
        expect,
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    if expect {
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["data"].take()
    } else {
        Value::Null
    }
}
fn call(root: &Path, args: &[&str]) -> Value {
    run(root, args, true)
}

fn part(path: &Path, part: &str, xml: &str) {
    let dir = path.join(part);
    fs::create_dir_all(&dir).unwrap();
    let id = format!(
        "{DOC}#{}/{NODE}",
        if part == "figures" { "fig" } else { "table" }
    );
    let payload = b"\x89PNG\r\n\x1a\nmock file for transport";
    let sha = hash(payload);
    let db = Connection::open(dir.join("tmp")).unwrap();
    db.execute_batch("CREATE TABLE blocks(sha,seq,data)")
        .unwrap();
    for (i, b) in payload.chunks(10).enumerate() {
        db.execute("INSERT INTO blocks VALUES(?,?,?)", params![sha, i, b])
            .unwrap();
    }
    drop(db);
    let pin = hash(&fs::read(dir.join("tmp")).unwrap());
    fs::rename(dir.join("tmp"), dir.join(format!("{pin}.lsipack"))).unwrap();
    let cat = Connection::open(dir.join("catalogue.sqlite")).unwrap();
    cat.execute_batch(
        "CREATE TABLE installed(id,xml,locator,href,sha,mime,size,credit,pin,version)",
    )
    .unwrap();
    let credit = json!({"reading_sha256":sha,"source_asset_sha256":hash(b"original")}).to_string();
    cat.execute(
        "INSERT INTO installed VALUES(?,?,'/graphic','a.png',?,'image/png',?,?,?,2)",
        params![id, xml, sha, payload.len(), credit, pin],
    )
    .unwrap();
}
fn make(root: &Path) -> String {
    let data = root.join("core/data");
    let search = root.join("core/search/chunks");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&search).unwrap();
    let sql = |file: &str, sql: &str| {
        let db = Connection::open(data.join(file)).unwrap();
        db.execute_batch(sql).unwrap();
        db
    };
    let docs = sql(
        "occurrences.sqlite",
        "CREATE TABLE documents(ordinal,corpus,name,doi,xml_sha,projection_sha,metadata_json);
        CREATE TABLE blocks(document,chunk_index,start,end,payload_hash,source_chunk_id);",
    );
    let cat = sql(
        "catalogue.sqlite",
        "CREATE TABLE editions(d,xml_sha,projection_sha,details)",
    );
    let meta = sql(
        "metadata.sqlite",
        "PRAGMA user_version=1; CREATE TABLE provenance(name,value);
        CREATE TABLE edition_meta(d,xml,projection,details); CREATE TABLE aliases(doi,d);",
    );
    let cites = sql(
        "references.sqlite",
        "PRAGMA user_version=1; CREATE TABLE provenance(name,value);
        CREATE TABLE entries(doi,d,n); INSERT INTO entries VALUES('10.test/b',0,0);",
    );
    let mut builder = Schema::builder();
    let body = builder.add_text_field("text", TEXT);
    let d = builder.add_i64_field("document", STORED | INDEXED);
    let k = builder.add_i64_field("chunk", STORED | INDEXED);
    let coll = builder.add_text_field("collection", STRING);
    let index = Index::create_in_dir(&search, builder.build()).unwrap();
    let mut writer = index.writer_with_num_threads(1, 20_000_000).unwrap();
    let mut frames = vec![];
    let mut raw = vec![];
    for (i, t) in TEXTS.iter().enumerate() {
        let xml = hash(&[i as u8]);
        let checksum = hash(t.as_bytes());
        let doi = ["10.test/a", "10.test/b"][i];
        let title = json!({"title":format!("Example {i}")}).to_string();
        docs.execute(
            "INSERT INTO documents VALUES(?,'demo','example',?,?,?,?)",
            params![i, doi, xml, checksum, title],
        )
        .unwrap();
        let g = json!([{"locator":"/graphic","href":"a.png"}]);
        let detail = if i == 0 {
            json!({"mentions":[[12,13,"bibr","ref1"]],"references":[{"id":"ref1","text":"Example citation","dois":["10.test/b"]}],
            "figures":[{"key":NODE,"xml_id":"f","labels":[[15,20]],"captions":[[15,20],[22,27]],"graphics":g}]})
        } else {
            json!({})
        };
        cat.execute(
            "INSERT INTO editions VALUES(?,?,?,?)",
            params![i, xml, checksum, zip(detail)],
        )
        .unwrap();
        let extra = if i == 0 {
            json!({"tables":[{"key":NODE,"range":[0,6],"cells_present":true,"graphics":g}]})
        } else {
            json!({})
        };
        meta.execute(
            "INSERT INTO edition_meta VALUES(?,?,?,?)",
            params![i, xml, checksum, zip(extra)],
        )
        .unwrap();
        meta.execute("INSERT INTO aliases VALUES('10.test/shared',?)", [i])
            .unwrap();
        let z = zstd::bulk::compress(t.as_bytes(), 1).unwrap();
        frames.extend((raw.len() as u64).to_le_bytes());
        frames.extend((z.len() as u32).to_le_bytes());
        frames.extend((t.len() as u32).to_le_bytes());
        raw.extend(z);
        let mut start = 0;
        for (j, segment) in t.split_inclusive(". ").enumerate() {
            let end = start + segment.chars().count();
            docs.execute(
                "INSERT INTO blocks VALUES(?,?,?,?,?,'source')",
                params![i, j, start, end, hash(segment.as_bytes())],
            )
            .unwrap();
            writer
                .add_document(doc!(d=>i as i64,k=>j as i64,coll=>"demo",body=>segment))
                .unwrap();
            start = end;
        }
    }
    writer.commit().unwrap();
    writer.wait_merging_threads().unwrap();
    drop((index, docs, cat, meta, cites));
    fs::write(data.join("frames.bin"), frames).unwrap();
    fs::write(data.join("papers.zst"), raw).unwrap();
    fs::write(root.join("core/manifest.json"), "{}").unwrap();
    part(root, "figures", &hash(&[0]));
    part(root, "tables", &hash(&[0]));
    manifest(root, "v1")
}

fn manifest(root: &Path, tag: &str) -> String {
    let mut m = json!({"modules":{},"schema":"lsi-modular-1","editions":2,"passages":6,"tag":tag});
    for (part, dir) in [
        ("text", "core"),
        ("text", "core/data"),
        ("search", "core/search/chunks"),
        ("figures", "figures"),
        ("tables", "tables"),
    ] {
        for entry in fs::read_dir(root.join(dir)).unwrap() {
            let p = entry.unwrap().path();
            if !p.is_file() || p.to_str().unwrap().ends_with(".lock") {
                continue;
            }
            let data = fs::read(&p).unwrap();
            let key = p.strip_prefix(root).unwrap().to_str().unwrap();
            m["modules"][part]["files"][key] = json!({"bytes":data.len(),"sha256":hash(&data)});
        }
    }
    let json = m.to_string();
    fs::write(root.join("release.json"), &json).unwrap();
    hash(json.as_bytes())
}
#[test]
fn query_read_and_follow() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    make(root);
    let r = call(root, &["search", "orange"]);
    assert_eq!(r["results"].as_array().unwrap().len(), 2);
    let r = call(root, &["search", "orange", "--document", OTHER]);
    assert_eq!(r["results"][0]["document"]["id"], OTHER);
    assert_eq!(
        call(
            root,
            &["search", "Étoile. See", "--find", "--document", DOC]
        )["results"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let r = call(
        root,
        &[
            "fetch",
            DOC,
            "--offset",
            "1",
            "--limit",
            "5",
            "--context",
            "1",
        ],
    );
    assert_eq!(r["results"][0]["text"], "toile");
    assert_eq!(r["results"][0]["next_offset"], 6);
    let chunk = format!("{DOC}-c1");
    let r = call(root, &["fetch", &chunk]);
    assert_eq!(
        r["results"][0]["references"][0]["targets"][0]["document_id"],
        OTHER
    );
    let r = call(root, &["relations", "10.test/b", "--kind", "cited-by"]);
    assert_eq!(r["results"][0]["id"], DOC);
    for (n, expect) in [("-1", vec![-1]), ("+1", vec![1]), ("1", vec![-1, 1])] {
        let r = call(root, &["relations", &chunk, "--kind", "adjacent", "-n", n]);
        let got: Vec<_> = r["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["distance"].as_i64().unwrap())
            .collect();
        assert_eq!(got, expect);
    }
    assert_eq!(
        call(root, &["resolve", "https://doi.org/10.TEST/shared"])["ambiguous"],
        true
    );
    assert_eq!(
        call(root, &["resolve", "10.test/b.2"])["matches"],
        json!([])
    );
    run(root, &["fetch", DOC, "--offset", "99999"], false);
    run(root, &["fetch", "../unsafe"], false);
}

#[test]
fn modular_install_and_update() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let home = tmp.path().join("home");
    let p = make(&source);
    let from = source.to_str().unwrap();
    let install = |part: &str, pin: &str, ok| {
        run(
            &home,
            &["install", part, "--from", from, "--sha256", pin],
            ok,
        )
    };
    install("core", &hash(b"wrong"), false);
    install("core", &p, true);
    let index = home
        .join("snapshots")
        .join(&p)
        .join("core/search/chunks/meta.json");
    let stamp = fs::metadata(&index).unwrap().modified().unwrap();
    for (part, tag) in [("tables", "table"), ("figures", "fig")] {
        let id = format!("{DOC}#{tag}/{NODE}");
        let get = || call(&home, &["fetch", &id, "--image"]);
        assert_eq!(get()["results"][0]["image_status"], "not_installed");
        install(part, &p, true);
        assert_eq!(get()["results"][0]["image_status"], "available");
        assert_eq!(get()["results"][0]["images"][0]["rendition"], "reading");
        let r = call(&home, &["fetch", &id, "--image", "--original"]);
        assert_eq!(r["results"][0]["image_status"], "original_not_installed");
        if tag == "fig" {
            assert_eq!(get()["results"][0]["text"], "Fig A");
            assert_eq!(get()["results"][0]["next_offset"], 5);
            assert_eq!(
                call(&home, &["fetch", &id, "--offset", "5"])["results"][0]["text"],
                "Mango"
            );
        }
    }
    assert_eq!(stamp, fs::metadata(&index).unwrap().modified().unwrap());
    call(&home, &["verify", "full"]);
    let path = source.join("core/manifest.json");
    fs::write(&path, br#"{"revision":2}"#).unwrap();
    let next = manifest(&source, "v2");
    install("core", &next, false);
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, vec![0; bytes.len()]).unwrap();
    let update = |ok| run(&home, &["update", "--from", from, "--sha256", &next], ok);
    update(false);
    assert_eq!(call(&home, &["verify", "full"])["sha256"], p);
    fs::write(path, &bytes).unwrap();
    assert_eq!(update(true)["transferred_bytes"], bytes.len());
    assert_eq!(call(&home, &["verify", "full"])["sha256"], next);
    assert!(index.exists());
}
