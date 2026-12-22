# Would a 30-second pause count as sleep?

Compare the definitions used for **adult fruit flies** in Murphy et al. and
**larvae** in Szuperak et al. This is a reading exercise using two selected
sentences, not a test of discovery over the full index.

## Try it

With [the reader installed](../../README.md#install-the-reader), use an
empty directory. This standalone [6.3 KiB example](https://github.com/IndexScience/lsi-tools/releases/download/v0.1.0/lsi-sleep-demo-v1.tar.gz)
requires no account, inference provider or access to the full corpus.

```sh
curl -fLO https://github.com/IndexScience/lsi-tools/releases/download/v0.1.0/lsi-sleep-demo-v1.tar.gz
echo '602d6089eb4265ffcc1065be5fcaa2ff8e4b18694d15dd1eec85743f80fd83f4  lsi-sleep-demo-v1.tar.gz' | shasum -a 256 -c -
```

After the checksum reports `OK` (on Linux, `sha256sum -c -` also works):

```sh
tar -xzf lsi-sleep-demo-v1.tar.gz
demo="$PWD/lsi-sleep-demo"
```

If using the Homebrew formula, the example is included. Instead of downloading
it again, set `demo="$(brew --prefix indexscience/lsi-tools/lsi)/share/lsi/demo"`.

These commands work offline:

```sh
lsi --root "$demo" verify core
lsi --root "$demo" search sleep
lsi --root "$demo" fetch corpus-0589831746ea-d0-c0 corpus-0589831746ea-d1-c0
lsi --root "$demo" -f json resolve 10.7554/eLife.33220
```

Use the explicit demo root on every call. If you already pin another release
with `LSI_SHA256`, pass the demo hash with `--sha256`. IDs and character ranges
are scoped to this demo, not the full corpus. The published manifest pin is
`de0285ff24d71c496f7f4238bf21901a24c3c7d5bc92d35709bb2e53973ce380`.

## Give this question to an agent

> Use only this example and the LSI CLI. A fruit fly is inactive for exactly
> 30 seconds. Would that meet the sleep-duration criterion in Murphy et al.'s
> adult study? What about Szuperak et al.'s larval study? Search first,
> fetch both passages, and give each DOI and the exact sentence supporting
> your answer. Distinguish the studies' definitions from a biological claim.

<details>
<summary>Check the answer</summary>

**Adult: no. Larva: yes.** Thirty seconds is below the adult study's
strictly greater than five minutes and above the larval study's six-second
minimum. This comparison concerns the authors' scoring rules. It does not
establish that any particular motionless animal was asleep.

</details>

## Evidence and reuse

* [Murphy et al., eLife 5:e19334 (2016)](https://doi.org/10.7554/eLife.19334),
  Results, first paragraph. [Edition XML](https://raw.githubusercontent.com/elifesciences/elife-article-xml/1ab91f97a6f9f83316ababf37ceba9c9945849ba/articles/elife-19334-v1.xml).
  © 2016 Murphy et al., [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
* [Szuperak et al., eLife 7:e33220 (2018)](https://doi.org/10.7554/eLife.33220),
  Discussion, second paragraph. [Edition XML](https://raw.githubusercontent.com/elifesciences/elife-article-xml/1ab91f97a6f9f83316ababf37ceba9c9945849ba/articles/elife-33220-v2.xml).
  © 2018 Szuperak et al., [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

Each excerpt is one sentence extracted from the linked eLife XML with XML
entities decoded. No images, complete papers or citation graph are included.
The article licenses apply to the excerpts, not the software. Full author
lists, XML SHA-256 hashes, section IDs and dates are in
[excerpts.json](excerpts.json) and in `core/data/sources.json` in the archive.

## Rebuild locally

From a checkout of the main branch, choose a destination that doesn't already
exist. No paper downloads or model calls are needed.

```sh
cargo run --release --locked --example sleep -- ./sleep-local
cargo test --release --locked --test sleep
```

Tantivy generates new segment IDs when building an index. For a local build
use its printed release hash. The test checks the recovered text and source
identity, not byte equality of different builds.
