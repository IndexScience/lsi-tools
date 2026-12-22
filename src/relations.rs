//! Edition-scoped links. Only explicit local DOI matches become targets.
use crate::{
    cli::Relations,
    corpus::{items, normalize, parse_id, Object, Paper, Reader, PREFIX},
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

pub fn range(v: &Value) -> Option<(usize, usize)> {
    let (a, b) = (v[0].as_u64()? as usize, v[1].as_u64()? as usize);
    (a < b).then_some((a, b))
}
pub fn spans(obj: &Value, fig: bool) -> Vec<(usize, usize)> {
    if fig {
        items(&obj["captions"]).iter().filter_map(range).collect()
    } else {
        range(&obj["range"]).into_iter().collect()
    }
}
impl Paper {
    pub fn objects(&self, fig: bool) -> &[Value] {
        if fig {
            items(&self.details["figures"])
        } else {
            items(&self.extra["tables"])
        }
    }
    pub fn card(&self, obj: &Value, fig: bool) -> Result<Value> {
        let tag = if fig { "fig" } else { "table" };
        let mut labels = Vec::new();
        for (s, e) in items(&obj["labels"]).iter().filter_map(range) {
            labels.push(self.slice(s, e)?);
        }
        let label = if labels.is_empty() {
            obj["xml_id"].as_str().unwrap_or(tag).to_owned()
        } else {
            labels.join(" ")
        };
        let key = obj["key"].as_str().context("missing node key")?;
        let mut v = json!({"id":format!("{PREFIX}{}#{tag}/{key}",self.d),"xml_id":obj["xml_id"],"label":label,
            "image_links":items(&obj["graphics"]).len()});
        if !fig {
            v["table_status"] = json!(if obj["range"].is_null() {
                "no_projected_text"
            } else if obj["cells_present"] == true {
                "projected_table_text"
            } else if items(&obj["graphics"]).is_empty() {
                "no_identified_cell_text"
            } else {
                "graphic_without_cell_text"
            });
        }
        Ok(v)
    }
}

impl Reader<'_> {
    fn reference(&self, refs: &[Value], i: usize) -> Result<Value> {
        let r = &refs[i];
        let id = r["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("ref-{}", i + 1));
        let mut targets = vec![];
        let mut warnings = vec![];
        let dois = items(&r["dois"]);
        for raw in dois.iter().filter_map(Value::as_str) {
            let doi = normalize(raw);
            let ids = self.doi_ids(&doi)?;
            if ids.is_empty() {
                if let Some(label) = refs.get(i + 1).and_then(|v| v["label"].as_str()) {
                    let n = label.trim().trim_matches(['.', '(', ')', '[', ']']);
                    if n.parse::<u32>().is_ok() && doi.ends_with(&format!(".{n}")) {
                        warnings.push("possible next label appended to DOI; not repaired");
                    }
                }
            }
            for d in ids {
                let doc = self.document(d)?;
                targets.push(json!({"document_id":doc["id"],"doi":doi,"match":"exact","edition_label":doc["edition_label"],
                    "basis":if doc["doi"]==doi{"article_doi"}else{"declared_version_doi"}}));
            }
        }
        let resolution = match targets.len() {
            0 if dois.is_empty() => "no_doi",
            0 => "no_local_exact_match",
            1 => "local_text_available",
            _ => "multiple_editions",
        };
        Ok(json!({
            "id":id, "reference_id":id, "label":r["label"], "text":r["text"],
            "dois":dois, "targets":targets, "identifier_warnings":warnings,
            "resolution":resolution
        }))
    }
    pub fn links(&self, out: &mut Value, p: &Paper, s: usize, e: usize) -> Result<()> {
        let mut markers = std::collections::HashMap::<_, Vec<Value>>::new();
        for m in items(&p.details["mentions"]) {
            if let Some((a, b)) = range(m) {
                if s <= a && b <= e {
                    for id in m[3].as_str().unwrap_or_default().split_whitespace() {
                        markers
                            .entry((m[2].as_str().unwrap_or_default(), id))
                            .or_default()
                            .push(json!({"relation":"mention","source_range":[a,b]}));
                    }
                }
            }
        }
        let refs = items(&p.details["references"]);
        let mut citations = vec![];
        for (i, r) in refs.iter().enumerate() {
            if let Some(hits) = markers.get(&("bibr", r["id"].as_str().unwrap_or_default())) {
                let mut v = self.reference(refs, i)?;
                v["markers"] = json!(hits);
                citations.push(v);
            }
        }
        out["references"] = json!(citations);
        for (fig, tag, kind) in [(true, "fig", "figures"), (false, "table", "tables")] {
            let mut rows = vec![];
            for obj in p.objects(fig) {
                let mut hits = markers
                    .get(&(tag, obj["xml_id"].as_str().unwrap_or_default()))
                    .cloned()
                    .unwrap_or_default();
                for (a, b) in spans(obj, fig) {
                    if a < e && b > s {
                        hits.push(json!({"relation":if fig{"caption"}else{"table"},"source_range":[a.max(s),b.min(e)]}));
                    }
                }
                if !hits.is_empty() {
                    let mut row = p.card(obj, fig)?;
                    row["markers"] = json!(hits);
                    rows.push(row);
                }
            }
            out[kind] = json!(rows);
        }
        let mut sections = vec![];
        for sec in items(&p.extra["sections"]) {
            if let Some((a, b)) = range(sec) {
                if a < e && b > s {
                    sections.push(json!({"kind":sec[2],"source_range":[a.max(s),b.min(e)]}));
                }
            }
        }
        out["source_sections"] = json!(sections);
        Ok(())
    }

    fn cited_by(&self, c: &Relations) -> Result<Value> {
        let doi = if c.id.starts_with(PREFIX) {
            let doc = self.document(crate::corpus::edition(&c.id)?)?;
            doc["doi"].as_str().context("missing DOI")?.to_owned()
        } else {
            normalize(&c.id)
        };
        let mut q = self
            .cites
            .prepare("SELECT d,n FROM entries WHERE doi=? ORDER BY rowid LIMIT ? OFFSET ?")?;
        let mut rows = q.query(rusqlite::params![doi, c.limit + 1, c.offset])?;
        let mut results = vec![];
        let mut next = None;
        while let Some(row) = rows.next()? {
            if results.len() == c.limit {
                next = Some(c.offset + c.limit);
                break;
            }
            let p = self.paper(row.get(0)?)?;
            let r = &p.details["references"][row.get::<_, usize>(1)?];
            ensure!(
                items(&r["dois"]).iter().any(|v| *v == doi),
                "reverse citation mismatch"
            );
            results.push(
                json!({"document":p.doc,"id":p.doc["id"],"text":r["text"],"reference_id":r["id"]}),
            );
        }
        Ok(
            json!({"scope":"exact bibliography DOI, not a claim about cited edition","doi":doi,"results":results,"next_offset":next}),
        )
    }
    pub fn relations(&self, c: &Relations) -> Result<Value> {
        ensure!(
            (1..=100).contains(&c.limit) && c.offset <= i64::MAX as usize,
            "invalid relation page"
        );
        ensure!(
            c.window.is_none() || c.kind == "adjacent",
            "-n applies only to adjacent"
        );
        if c.kind == "cited-by" {
            return self.cited_by(c);
        }
        let (d, id) = parse_id(&c.id)?;
        let p = self.paper(d)?;
        let mut scope = json!({});
        if c.kind == "adjacent" {
            let Object::Chunk(k) = id else {
                anyhow::bail!("adjacent requires a passage ID")
            };
            let w = c.window.as_deref().unwrap_or("1");
            let n = w.strip_prefix(['+', '-']).unwrap_or(w).parse::<usize>()?;
            ensure!(
                (1..=50).contains(&n) && c.offset == 0,
                "use -n from 1 to 50, without offset"
            );
            let before = if w.starts_with('+') { 0 } else { n };
            let after = if w.starts_with('-') { 0 } else { n };
            let ranges = self.ranges(d)?;
            let center = ranges
                .iter()
                .position(|r| r.0 == k)
                .context("unknown passage")?;
            let mut rows = vec![];
            for (i, r) in ranges
                .iter()
                .enumerate()
                .take(center + 1 + after)
                .skip(center.saturating_sub(before))
            {
                if i != center {
                    let mut row = self.preview(&p, r.0, None)?;
                    row["distance"] = json!(i as isize - center as isize);
                    rows.push(row);
                }
            }
            return Ok(json!({"results":rows,"before":before,"after":after}));
        }
        let mut rows = Vec::new();
        let total;
        if let Object::Chunk(k) = id {
            let b = self.block(d, k)?;
            p.block(&b)?;
            self.links(&mut scope, &p, b.start, b.end)?;
            let all = items(&scope[&c.kind]);
            total = all.len();
            rows.extend(all.iter().skip(c.offset).take(c.limit).cloned());
        } else if id != Object::Paper {
            anyhow::bail!("expected an edition or passage")
        } else if c.kind == "references" {
            let refs = items(&p.details["references"]);
            total = refs.len();
            for i in (0..total).skip(c.offset).take(c.limit) {
                rows.push(self.reference(refs, i)?);
            }
        } else {
            let fig = c.kind == "figures";
            let all = p.objects(fig);
            total = all.len();
            for obj in all.iter().skip(c.offset).take(c.limit) {
                rows.push(p.card(obj, fig)?);
            }
        }
        for row in &mut rows {
            if row["text"].is_null() {
                row["text"] = row["label"].clone();
            }
        }
        let mut out = json!({"results":rows,"total":total,"next_offset":(c.offset+c.limit<total).then_some(c.offset+c.limit)});
        if c.kind == "references" {
            out["reference_count"] = json!(total);
            out["references"] = json!(rows);
        }
        Ok(out)
    }
}
