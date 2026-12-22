<p align="center">
  <img src="assets/lsi.svg" width="560" alt="Life Science Index (LSI)">
</p>

<h3 align="center">Local literature search for scientists and AI agents</h3>

<p align="center">
  Search papers by keyword, read the original passages, and follow citations across studies.<br>
  The <code>lsi</code> command runs offline on your laptop or lab server.
</p>

<p align="center">
  <a href="READER.md#search-and-navigation"><img src="assets/search.svg" alt="Offline search"></a>
  <a href="READER.md#fetch"><img src="assets/quotes.svg" alt="Exact quotes"></a>
  <a href="READER.md#search-and-navigation"><img src="assets/citations.svg" alt="Citation links"></a>
  <a href="INSTALL.md#make-a-separate-managed-copy"><img src="assets/figures.svg" alt="Figures and tables"></a>
  <a href="READER.md#an-agents-first-lookup"><img src="assets/json.svg" alt="JSON output"></a>
</p>

<p align="center">
  <a href="https://doi.org/10.7554/eLife.19334"><img src="assets/adult.svg" width="402" alt="Adult fruit flies. Murphy et al., eLife (2016): more than 5 minutes of inactivity."></a>
  <a href="https://doi.org/10.7554/eLife.33220"><img src="assets/larva.svg" width="402" alt="Fruit fly larvae. Szuperak et al., eLife (2018): at least 6 seconds of behavioral quiescence."></a>
</p>

<p align="center">
  Would 30 seconds of inactivity count as sleep? · <a href="#try-it-with-your-ai-agent">Try the demo</a> · <a href="examples/sleep/README.md#evidence-and-reuse">Sources</a>
</p>

## Install the reader

### Homebrew

```sh
brew tap indexscience/lsi-tools https://github.com/IndexScience/lsi-tools.git
brew install indexscience/lsi-tools/lsi
```

### From GitHub without Homebrew

You'll need [Rust and Cargo](https://rustup.rs/), Git, CMake, and a C/C++ compiler.

```sh
cargo install --locked --git https://github.com/IndexScience/lsi-tools --tag v0.1.0 lsi-tools
lsi --version
```

[Prebuilt binaries](INSTALL.md#prebuilt-binaries) · [Build guide](INSTALL.md#build-from-source) · [Use the full index](INSTALL.md#use-an-existing-bundle)

## Try it with your AI agent

Homebrew includes the two *eLife* excerpts above. For other installs,
[unpack the demo](examples/sleep/README.md#try-it) in your agent's working directory.
The full index is distributed separately.

Paste this into an agent with terminal access:

```text
A fruit fly is inactive for 30 seconds. Would that count as sleep
in Murphy et al.’s study of adults? What about Szuperak et al.’s
study of larvae?

Use only the local LSI demo. Start with these commands:

demo=./lsi-sleep-demo
if [ ! -f "$demo/release.json" ] && command -v brew >/dev/null; then
  demo="$(brew --prefix indexscience/lsi-tools/lsi)/share/lsi/demo"
fi
lsi --root "$demo" -f json search sleep

Replace ID1 and ID2 with the two passage IDs from data.results[].id:

lsi --root "$demo" -f json fetch ID1 ID2

For each study, give the DOI, quote the exact sentence defining
sleep, and explain whether 30 seconds meets that definition.
```

[Check the answer](examples/sleep/README.md#give-this-question-to-an-agent) · [CLI reference](READER.md)

No public software license has been granted. See [third-party notices](THIRD_PARTY.md).
