# Life Science Index · lsi

Search a collection of papers by passage, read an entire manuscript, follow
references and retrieve figures and tables. The reader is one native executable.
It doesn't need Python, an API key, embeddings, a server or a network connection
to use a local bundle.

**Try it without the corpus:** [Would 30 seconds of inactivity count as sleep?](examples/sleep/README.md)
Search two short, attributed eLife excerpts and check the answer against each
author's words. The [standalone demo](https://github.com/IndexScience/lsi-tools/releases/download/v0.1.0/lsi-sleep-demo-v1.tar.gz)
is 6.3 KiB. It is separate from the full collection.

**To search the full index**, ask
the data provider for a modular bundle or approved mirror and the SHA-256
of its `release.json`. If you already have a bundle, [open it in place](#use-an-existing-bundle).
To test the reader without any papers, [run the synthetic tests](#build-from-source).

The reader is publicly visible. No public license has been granted for this
project. Access to manuscripts and image packs is separate.

## Install the reader

### Homebrew (source build)

With current developer tools, tap this repository and install the reader
and the example together. The first build may take a few minutes and requires
Rust and CMake. The reader does not need them at runtime.

```sh
brew tap indexscience/lsi-tools https://github.com/IndexScience/lsi-tools.git
brew install indexscience/lsi-tools/lsi
demo="$(brew --prefix indexscience/lsi-tools/lsi)/share/lsi/demo"
lsi --root "$demo" search sleep
```

See the [two-paper walkthrough](examples/sleep/README.md) for the agent prompt,
the follow-up fetch and the sources.

### Prebuilt binaries

Download one archive and `SHA256SUMS` from the [releases page](https://github.com/IndexScience/lsi-tools/releases)
or use the commands below in an empty directory. No GitHub account is required.
The macOS archive works on Apple silicon and Intel. The Linux archive is for
x86-64 with glibc 2.34 or newer and libgcc.

```sh
# macOS
asset=lsi-v0.1.0-macos-universal.tar.gz
base=https://github.com/IndexScience/lsi-tools/releases/download/v0.1.0
curl -fLO "$base/$asset"
curl -fLO "$base/SHA256SUMS"
grep -F "$asset" SHA256SUMS | shasum -a 256 -c -
```

```sh
# Linux x86-64
asset=lsi-v0.1.0-linux-x86_64.tar.gz
base=https://github.com/IndexScience/lsi-tools/releases/download/v0.1.0
curl -fLO "$base/$asset"
curl -fLO "$base/SHA256SUMS"
grep -F "$asset" SHA256SUMS | sha256sum -c -
```

After verification reports `OK`, use `./lsi` from the archive or install it
in a directory on your PATH. Check for an existing `lsi` before replacing it.

```sh
tar -xzf "$asset"
./lsi --version
mkdir -p "$HOME/.local/bin"
install -m 755 ./lsi "$HOME/.local/bin/lsi"
export PATH="$HOME/.local/bin:$PATH"
```

The Mac binary is ad-hoc signed, not Developer ID signed or notarized. If
macOS blocks it, use the source formula above or [build from source](#build-from-source).

## Use an existing bundle

Set `LSI_ROOT` to the directory containing `release.json`, not its `core` folder.
A read-only mount works. Nothing is copied or reindexed. A writable temporary
directory is needed for private search locks.

```sh
export LSI_ROOT=/path/to/bundle
lsi inspect
lsi search "animal locomotion" --limit 3
lsi -f json search "animal locomotion" --limit 3
```

A result includes the passage ID and the paper's edition ID. Copy them into
the examples below. Quote IDs containing `#`. Use `-f json` on any command for
machine-readable output.

```sh
lsi fetch "$passage"
lsi relations "$passage" --kind adjacent -n +2
lsi search "sample size" --document "$edition" --find
lsi fetch "$edition" --offset 0 --limit 6000
lsi relations "$edition" --kind references
lsi resolve "$doi"
lsi relations "$doi" --kind cited-by
lsi relations "$edition" --kind figures
lsi relations "$edition" --kind tables
lsi fetch "$figure" --image --output-dir ./images
```

For a container or agent host, install the matching binary in the image and
mount the bundle read-only at runtime. Set `LSI_ROOT` inside the container.
Use a separate writable location for image exports. Do not bake the corpus
into the image. The reader makes no model calls; the host decides what returned
content is sent to a model.

## Make a separate, managed copy

Skip this step for an existing mount. Choose a destination **outside** the
source. Default destination: `$XDG_DATA_HOME/lsi` or `~/.local/share/lsi`.

```sh
export LSI_ROOT=/path/to/new-install
export LSI_SOURCE=/path/to/approved/bundle
export LSI_SHA256=replace_with_provider_sha256_of_release_json
lsi install core
lsi verify core
lsi install figures    # optional
lsi install tables     # optional, either order
```

`core` includes full manuscript text, metadata, captions, available projected
table text and the passage BM25 index. The other two modules contain image
catalogues and data shards. `lsi install full` requests all three. Check free
space before adding images. A local source can also be replaced with an HTTPS
base URL that serves the exact release tree, without credentials in the URL.
Only `install` and `update` contact a mirror, and only when given an HTTPS URL.

To upgrade a managed copy, supply the new source **and the new trusted hash**:

```sh
lsi update --from "$new_source" --sha256 "$new_release_sha"
export LSI_SHA256="$new_release_sha"
lsi inspect
```

Updates retain the installed module set. Files are verified by length and
SHA-256. Unchanged verified files can be hard-linked between immutable local
snapshots. Only a completed snapshot becomes active. A retry rechecks finished
files, restarting any interrupted file. Keep old snapshots read-only. After
a failed update, keep using the previous source hash. `lsi verify full` reads
all installed core and image files, which can take a long time.

## Build from source

With Git, Rust/Cargo (tested with 1.93 and 1.96), a C/C++ toolchain and CMake,
install directly:

```sh
cargo install --locked --git https://github.com/IndexScience/lsi-tools --tag v0.1.0 lsi-tools
```

Or clone the source to run the tests first:

```sh
git clone https://github.com/IndexScience/lsi-tools.git
cd lsi-tools
cargo test --locked --release
cargo install --locked --path .
```

The tests use two artificial documents with mock image payloads and a
separate two-excerpt demo. They don't use the private corpus.
The command interface, receipt fields and module layout are documented in
[READER.md](READER.md). See [THIRD_PARTY.md](THIRD_PARTY.md) for dependencies.
