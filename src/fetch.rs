//! Return an exact, contiguous source interval with optional context separately.
use crate::{
    cli::Fetch,
    corpus::{parse_id, Object, Reader},
    relations::spans,
    release::hash,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

impl Reader<'_> {
    pub fn fetch(&self, c: &Fetch) -> Result<Value> {
        ensure!(
            (1..=20000).contains(&c.limit) && c.context <= 1000,
            "invalid page: limit 1..20000, context 0..1000"
        );
        let mut rows = vec![];
        for id in &c.ids {
            rows.push(self.page(id, c)?);
        }
        Ok(json!({"results":rows,"model_calls":0}))
    }
    fn page(&self, id: &str, c: &Fetch) -> Result<Value> {
        let (d, key) = parse_id(id)?;
        let fig = matches!(key, Object::Figure(_));
        ensure!(
            !c.image || fig || matches!(key, Object::Table(_)),
            "--image requires a figure or table ID"
        );
        let p = self.paper(d)?;
        let mut out = json!({"id":id,"document":p.doc});
        let ranges = match key {
            Object::Paper => {
                out["kind"] = json!("document");
                vec![(0, p.len())]
            }
            Object::Chunk(k) => {
                let b = self.block(d, k)?;
                p.block(&b)?;
                out["kind"] = json!("passage");
                out["block_text_sha256"] = json!(b.sha);
                out["locators"] = json!([{"kind":"source_chunk","id":b.locator}]);
                vec![(b.start, b.end)]
            }
            Object::Figure(node) | Object::Table(node) => {
                let obj = p
                    .objects(fig)
                    .iter()
                    .find(|x| x["key"] == node)
                    .context("unknown object for this edition")?;
                let card = p.card(obj, fig)?;
                ensure!(card["id"] == id, "object mismatch");
                out.as_object_mut()
                    .context("invalid output")?
                    .extend(card.as_object().context("invalid object card")?.clone());
                out["kind"] = json!(if fig { "figure" } else { "table" });
                self.assets(&mut out, obj, fig, c)?;
                spans(obj, fig)
            }
        };
        // A caption can have multiple noncontiguous spans. Do not concatenate them.
        let mut total = 0;
        let mut interval = None;
        for (start, end) in ranges {
            p.slice(start, end)?;
            let length = end - start;
            if interval.is_none() && c.offset < total + length {
                let a = start + (c.offset - total);
                interval = Some((a, end.min(a + c.limit)));
            }
            total += length;
        }
        ensure!(c.offset <= total, "offset beyond source");
        let Some((a, b)) = interval else {
            out["text"] = json!("");
            out["text_sha256"] = json!(hash(b""));
            out["spans"] = json!([]);
            out["ranges"] = json!([]);
            out["next_offset"] = Value::Null;
            return Ok(out);
        };
        let text = p.slice(a, b)?;
        let stop = c.offset + b - a;
        out["text"] = json!(text);
        out["text_sha256"] = json!(hash(text.as_bytes()));
        out["ranges"] = json!([[a, b]]);
        out["spans"] = json!([{"ref":format!("@{}:{a}-{b}",p.doc["id"].as_str().context("missing ID")?),"range":[a,b]}]);
        out["next_offset"] = json!((stop < total).then_some(stop));
        if c.context > 0 {
            let (s, e) = (a.saturating_sub(c.context), p.len().min(b + c.context));
            out["context"] = json!([{"range":[s,e],"text":p.slice(s,e)?}]);
        }
        if fig {
            out["caption"] = json!(text);
        }
        if key == Object::Paper {
            let mut chunks = vec![];
            for (k, i, j) in self.ranges(d)? {
                if i < b && j > a && i < j {
                    chunks.push(json!({"id":format!("{id}-c{k}"),"range":[i.max(a)-a,j.min(b)-a]}));
                }
            }
            out["chunks"] = json!(chunks);
        }
        self.links(&mut out, &p, a, b)?;
        Ok(out)
    }
}
