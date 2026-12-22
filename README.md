# Life Science Index (LSI)

`lsi` lets you and your AI agent search scientific papers, read exact passages,
and follow citations. It searches a local index without sending queries to a server.

## Install the reader

Homebrew builds `lsi` from source and includes two excerpts from *eLife*.
The full index is distributed separately.

```sh
brew tap indexscience/lsi-tools https://github.com/IndexScience/lsi-tools.git
brew install indexscience/lsi-tools/lsi
```

[Other installation options](INSTALL.md) · [Standalone demo](examples/sleep/README.md)

## Try it with your AI agent

Paste this into an agent with terminal access on the same machine:

```text
A fruit fly is inactive for 30 seconds. Would that count as sleep
in Murphy et al.’s study of adults? What about Szuperak et al.’s
study of larvae?

Use only the local LSI demo. Start with these commands:

demo="$(brew --prefix indexscience/lsi-tools/lsi)/share/lsi/demo"
lsi --root "$demo" -f json search sleep

Replace ID1 and ID2 with the two passage IDs from data.results[].id:

lsi --root "$demo" -f json fetch ID1 ID2

For each study, give the DOI, quote the exact sentence defining
sleep, and explain whether 30 seconds meets that definition.
```

[Check the answer](examples/sleep/README.md#give-this-question-to-an-agent) · [Use the full index](INSTALL.md#use-an-existing-bundle) · [CLI reference](READER.md)

No public software license has been granted. See [third-party notices](THIRD_PARTY.md).
