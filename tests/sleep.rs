//! Check the example with the same CLI a collaborator downloads.
#[path = "../examples/sleep/bundle.rs"]
mod bundle;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::process::Command;

#[test]
fn sleep_demo() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("example");
    let pin = bundle::build(&dest).unwrap();
    assert!(
        bundle::build(&dest).is_err(),
        "do not overwrite existing data"
    );
    let cli = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_lsi"))
            .env_clear()
            .arg("--root")
            .arg(&dest)
            .args(["--sha256", &pin, "-f", "json"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["data"].take()
    };
    assert_eq!(cli(&["verify", "core"])["sha256"], pin);
    let results = cli(&["search", "sleep"]);
    let hits = results["results"].as_array().unwrap();
    assert_eq!(hits.len(), 2);
    let source: Value =
        serde_json::from_str(include_str!("../examples/sleep/excerpts.json")).unwrap();
    for record in source.as_array().unwrap() {
        let doi = record["doi"].as_str().unwrap();
        let row = hits
            .iter()
            .find(|v| v["document"]["doi"] == doi.to_lowercase())
            .unwrap();
        let resolved = cli(&["resolve", &format!("https://doi.org/{doi}")]);
        assert_eq!(resolved["matches"][0]["id"], row["document"]["id"]);
        let fetched = cli(&["fetch", row["id"].as_str().unwrap()]);
        let passage = &fetched["results"][0];
        assert_eq!(passage["text"], record["excerpt"]);
        assert_eq!(passage["document"]["source_sha256"], record["xml_sha256"]);
        assert_eq!(
            passage["text_sha256"],
            format!(
                "{:x}",
                Sha256::digest(record["excerpt"].as_str().unwrap().as_bytes())
            )
        );
    }
}
