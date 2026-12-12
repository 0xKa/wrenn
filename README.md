# Wrenn

A lightweight desktop music player for your local music library. Fast, minimal and keyboard
friendly, with playlists you can export and import.

Wrenn is in early development. It is written in Rust with the [Rune](https://github.com/anomalyco/rune)
UI framework and targets Linux first, with macOS and Windows later.

## Building

You need the latest stable Rust and [`rune-cli`](https://github.com/anomalyco/rune/tree/dev/crates/rune-cli),
installed at the Rune revision in `.rune-pin.json`:

```sh
cargo install --locked --git https://github.com/anomalyco/rune --rev "$(jq -r .rev .rune-pin.json)" rune-cli
cargo run -p wrenn
```

`rune dev -p wrenn` runs Wrenn and reloads it as you edit.
