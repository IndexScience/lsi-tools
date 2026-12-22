//! Search the existing passage index without writing even lock files into it.
use crate::{
    cli::Search,
    corpus::{edition, Paper, Reader},
    release::{hash, Release},
};
use anyhow::{ensure, Context, Result};
use regex::RegexBuilder;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    os::unix::fs::symlink,
};
use tantivy::{
    collector::TopDocs,
    query::{BooleanQuery, Occur, Query, QueryParser, TermQuery},
    schema::{IndexRecordOption, Value as _},
    Index, ReloadPolicy, TantivyDocument, Term,
};

pub fn open_index(r: &Release) -> Result<(tempfile::TempDir, Index)> {
    let view = tempfile::tempdir()?;
    for name in r.manifest.modules["search"].files.keys() {
        if let Some(short) = name.strip_prefix("core/search/chunks/") {
            if !short.contains('/') && !short.ends_with(".lock") {
                symlink(r.file(name)?, view.path().join(short))?;
            }
        }
    }
    let index = Index::open_in_dir(view.path())?;
    Ok((view, index))
}

fn expression(args: &Search) -> Result<String> {
    let mut seen = HashSet::new();
    let words: Vec<_> = args
        .query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && seen.insert(*w))
        .map(|w| format!("\"{w}\""))
        .collect();
    ensure!(
        (1..=64).contains(&words.len()),
        "expected 1..64 distinct keywords"
    );
    Ok(words.join(if args.all_terms { " AND " } else { " OR " }))
}

impl Reader<'_> {
    pub fn preview(&self, p: &Paper, k: usize, focus: Option<usize>) -> Result<Value> {
        let b = self.block(p.d, k)?;
        p.block(&b)?;
        let (s, e) = (b.start, b.end);
        let a = focus
            .map(|x| s + x.saturating_sub(s + 210).min((e - s).saturating_sub(420)))
            .unwrap_or(s);
        let stop = e.min(a + if focus.is_some() { 420 } else { 700 });
        let body = p.slice(a, stop)?;
        let mut hit = json!({"id":format!("{}-c{k}",p.doc["id"].as_str().unwrap_or_default()),
            "document":p.doc,"text":body,"truncated":a>s||stop<e,"ranges":[[s,e]],"text_sha256":b.sha,
            "preview_sha256":hash(body.as_bytes()),"preview_range":[a,stop],
            "locators":[{"kind":"source_chunk","id":b.locator}]});
        self.links(&mut hit, p, s, e)?;
        Ok(hit)
    }
    fn find(&self, c: &Search) -> Result<Value> {
        let p = self.paper(edition(
            c.document.as_deref().context("--find needs --document")?,
        )?)?;
        let text = p.slice(0, p.len())?;
        let re = RegexBuilder::new(&regex::escape(&c.query))
            .case_insensitive(true)
            .build()?;
        let mut hits = vec![];
        let mut blocks = self.ranges(p.d)?.into_iter().peekable();
        let mut cursor = 0;
        let mut count = 0;
        'matches: for m in re.find_iter(text) {
            let a = count + text[cursor..m.start()].chars().count();
            let b = a + m.as_str().chars().count();
            cursor = m.end();
            count = b;
            while let Some((k, _, e)) = blocks.next_if(|(_, s, _)| *s < b) {
                if e > a {
                    let mut hit = self.preview(&p, k, Some(a))?;
                    hit["match_range"] = json!([a, b]);
                    hits.push(hit);
                    if hits.len() == c.limit {
                        break 'matches;
                    }
                }
            }
            if blocks.peek().is_none() {
                break;
            }
        }
        Ok(json!({"results":hits,"mode":"find","level":"chunk","model_calls":0}))
    }

    pub fn search(&self, c: &Search) -> Result<Value> {
        ensure!(
            c.limit >= 1 && c.limit <= c.candidates && c.candidates <= 100 && c.per_paper <= 100,
            "require 1 <= limit <= candidates <= 100 and per-paper <= 100"
        );
        ensure!(
            !c.query.trim().is_empty() && c.query.chars().count() <= 4096,
            "invalid query length"
        );
        if c.find {
            return self.find(c);
        }
        let expr = expression(c)?;
        let (_view, index) = open_index(self.release)?;
        let schema = index.schema();
        let doc_field = schema.get_field("document")?;
        let chunk = schema.get_field("chunk")?;
        let parsed =
            QueryParser::for_index(&index, vec![schema.get_field("text")?]).parse_query(&expr)?;
        let mut clauses: Vec<(Occur, Box<dyn Query>)> = vec![(Occur::Must, parsed)];
        let mut per = c.per_paper;
        if let Some(id) = &c.document {
            let d = edition(id)?;
            ensure!(d < self.release.manifest.editions, "unknown edition");
            clauses.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_i64(doc_field, d.try_into()?),
                    IndexRecordOption::Basic,
                )),
            ));
            per = 0;
        }
        if let Some(name) = &c.collection {
            clauses.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(schema.get_field("collection")?, name),
                    IndexRecordOption::Basic,
                )),
            ));
        }
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()?;
        let searcher = reader.searcher();
        let found = searcher.search(
            &BooleanQuery::new(clauses),
            &TopDocs::with_limit(c.candidates),
        )?;
        let mut counts = HashMap::new();
        let mut hits = Vec::new();
        for (pos, (score, address)) in found.into_iter().enumerate() {
            let doc: TantivyDocument = searcher.doc(address)?;
            let number = |field| -> Result<usize> {
                Ok(doc
                    .get_first(field)
                    .and_then(|v| v.as_i64())
                    .context("expected integer passage key")?
                    .try_into()?)
            };
            let d = number(doc_field)?;
            let key = if c.group_by == "work" {
                self.document(d)?["work_id"].to_string()
            } else {
                d.to_string()
            };
            let count = counts.entry(key).or_insert(0);
            if per != 0 && *count >= per {
                continue;
            }
            *count += 1;
            let mut hit = self.preview(&self.paper(d)?, number(chunk)?, None)?;
            hit["bm25_score"] = json!(score);
            hit["route_ranks"] = json!({"bm25":pos+1});
            hits.push(hit);
            if hits.len() == c.limit {
                break;
            }
        }
        Ok(
            json!({"results":hits,"mode":"bm25","level":"chunk","model_calls":0,"shortfall":c.limit-hits.len()}),
        )
    }
}
