# Fuzz targets

Two targets feed arbitrary UTF-8 to the HTML renderer and to `Document::parse` under the default, GFM and CommonMark options: `markdown_libfuzz` for [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) and `markdown_honggfuzz` for [honggfuzz-rs](https://github.com/rust-fuzz/honggfuzz-rs). A panic is a crash, and so is an error from `Document::parse`, as parsing any string succeeds.

`Document::parse` trusts the spans and values the parser gives as its own output in release builds and checks them against the source only with debug assertions (#212). Both tools build with debug assertions by default, so they keep that check: cargo-fuzz adds `-Cdebug-assertions` unless it is given `-O` (`--release`), and `cargo hfuzz` always adds `-C debug-assertions=y`. Do not pass cargo-fuzz `-O`, which would let a parser that gives an invalid span or value go unseen. From this directory:

```sh
# cargo-fuzz, on nightly; without `-O`, which turns debug assertions off.
cargo +nightly fuzz run markdown_libfuzz

# honggfuzz.
cargo hfuzz run markdown_honggfuzz
```

The round-trip fuzz harness, `tests/roundtrip_fuzz.rs`, is separate: see `context/roundtrip-fuzz.md`.
