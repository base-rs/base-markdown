// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The workloads of the instruction gate, which `bench:workloads` writes: the twelve of the
//! performance history and `extensions`, each checked against the SHA-256 recorded for it, so that
//! they are the same on every machine.
//!
//! The twelve are made as the history study made them
//! (`benches/comparison/measurements/2026-12-20-performance-history`): the generated documents as
//! the comparison harness's `prepare.py` writes them, `light` and `stara` as the 2026-12-19
//! study's `attention.py` does, and the six real documents of
//! `benches/comparison/real-documents.json` at their pinned revisions, downloaded once into
//! `benches/comparison/data/real-documents`, which CI caches. `extensions` uses what only the
//! default preset reads.

use std::collections::BTreeMap;
use std::path::Path;

/// Each of the twelve: its name, its profile in the comparison harness, and, for each generated
/// one, the SHA-256 that the history study recorded for it, as `real-documents.json` records
/// each real one's.
#[rustfmt::skip]
const HISTORY: [(&str, &str, Option<&str>); 12] = [
    ("readme", "cm", Some("e9fcb242b7ba8f45fd18b1a97b7e021755babea8825d6f3cb86bb6f89dcd2e14")),
    ("mixed-100k", "cm", Some("a9b31b8c20db1c4469a87e788ae77c98155cb4371738d291826abc94cfb12021")),
    ("mixed-1m", "cm", Some("ebe0fa370f6749adb3769e17dbd17517f10cccec0a8d98abf2e42e2d35f46356")),
    ("gfm-100k", "gfm", Some("6c7091f969014c4396cbb98e6c3358d3d6d2c64e4dd6b7f35af273c15cb11c5d")),
    ("rust-readme", "gfm", None),
    ("clap-readme", "gfm", None),
    ("tokio-changelog", "gfm", None),
    ("rust-nll-rfc", "gfm", None),
    ("awesome-rust-readme", "gfm", None),
    ("commonmark-spec", "cm", None),
    ("light", "cm", Some("ea2f82f595d6205f80044254c34fce10d14949ea5ae9d7f747d99d54bd13f76f")),
    ("stara", "cm", Some("a70baed6b48ef9c00b18a01dede435736b7f169635510464843ab987c5446af6")),
];

/// The SHA-256 of `extensions`, which a change to `extensions()` changes, and with it the gate's
/// counts.
const EXTENSIONS_SHA256: &str = "7beb54e46c95636f781cd2bc582c698c37ca3834c13dfd5738c6f98dc23766aa";

/// Write each workload to `out` as `NAME.md`, and return each one's dialect: `cm` or `gfm`, its
/// profile in the comparison harness, or `default`, for `extensions`, which the gate runs under
/// the default preset alone.
pub fn write(root: &Path, out: &Path) -> bake::Result<BTreeMap<String, String>> {
    let harness = root.join("benches/comparison");
    let mut documents: BTreeMap<String, Vec<u8>> = generated()
        .map(|(name, document)| (name.to_owned(), document.into_bytes()))
        .into_iter()
        .chain(real_documents(&harness)?)
        .collect();
    let readme = std::fs::read(harness.join("fixtures/readme.md"))?;
    documents.insert("readme".to_owned(), readme);
    std::fs::create_dir_all(out)?;
    let mut dialects = BTreeMap::new();
    for (name, profile, sha256) in HISTORY {
        let data = documents
            .remove(name)
            .ok_or_else(|| bake::Error::new(format!("missing workload {name}")))?;
        if let Some(sha256) = sha256 {
            check(name, &data, sha256)?;
        }
        std::fs::write(out.join(format!("{name}.md")), data)?;
        dialects.insert(name.to_owned(), profile.to_owned());
    }
    let data = extensions(500).into_bytes();
    check("extensions", &data, EXTENSIONS_SHA256)?;
    std::fs::write(out.join("extensions.md"), data)?;
    dialects.insert("extensions".to_owned(), "default".to_owned());
    Ok(dialects)
}

/// The SHA-256 of `data`, in hexadecimal.
fn sha256(data: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, data)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn check(name: &str, data: &[u8], expected: &str) -> bake::Result<()> {
    let digest = sha256(data);
    if digest == expected {
        Ok(())
    } else {
        Err(bake::Error::new(format!(
            "{name}: SHA-256 {digest} differs from the recorded {expected}"
        )))
    }
}

/// A block of the comparison harness's mixed documents (`prepare.py`).
fn block(index: usize) -> String {
    format!(
        "## Section {index}\n\n\
         Markdown parsing includes **strong emphasis**, *emphasis*, `inline code`, \
         [links](https://example.com/docs?q=x&n=2), escaped \\*stars\\*, Unicode 世界, \
         and &amp; entities.\nSoft line breaks remain part of the paragraph.\n\
         \n> A block quote with **bold** text.\n>\n> Another paragraph.\n\n\
         1. First item\n   - Nested item\n2. Second item\n\n\
         ```rust\nfn main() {{ println!(\"hello\"); }}\n```\n\n"
    )
}

/// What the harness's GFM document adds to each block (`prepare.py`).
const GFM: &str = "| Feature | Status |\n| :--- | ---: |\n| ~~old~~ | **new** |\n\
                   | link | https://example.com |\n\n- [x] Complete\n- [ ] Pending\n\n\
                   Visit www.example.com or email user@example.com.\n\n";

/// The generated workloads but `readme`, a file of the harness's: the harness's mixed documents
/// (`prepare.py`), and `light` and `stara`, as the 2026-12-19 study's `attention.py` made them.
fn generated() -> [(&'static str, String); 5] {
    [
        ("mixed-100k", mixed(100_000, "")),
        ("mixed-1m", mixed(1_000_000, "")),
        ("gfm-100k", mixed(100_000, GFM)),
        (
            "light",
            "Some *emphasis* and **strong** text with `code` and a [link](u).\n\n".repeat(2000),
        ),
        ("stara", "*a* ".repeat(10_000)),
    ]
}

/// The harness's mixed document of at least `minimum` bytes, each block followed by `extension`
/// (`prepare.py`'s `document`).
fn mixed(minimum: usize, extension: &str) -> String {
    let mut document = String::new();
    let mut index = 0;
    while document.len() < minimum {
        document.push_str(&block(index));
        document.push_str(extension);
        index += 1;
    }
    document
}

/// About 300 KB of sections that each use the default preset's extensions, the same on every
/// machine.
fn extensions(sections: usize) -> String {
    let languages = ["rust", "py", "js", "go", "c", "sh"];
    let mut document = String::from(
        "---\ntitle: Extensions\ntags: [footnotes, tables, tasks]\nversion: 1\n---\n\n\
         # Extensions\n\n",
    );
    for i in 0..sections {
        let (a, b) = (languages[i % 6], languages[(i * 5 + 1) % 6]);
        document.push_str(&format!(
            "## Section {i}\n\n\
             A paragraph with a call[^n{i}] and {a}:`let x{i} = {};`, then {b}:`f({i})`, \
             ~~struck {i}~~ text, *emphasis*, **strong** and [a link](https://example.com/{i}). \
             It calls an earlier note[^n{}] again,\nacross a line, with `plain {i}` code and \
             <svg:tspan>inline {i}</svg:tspan> HTML.\n\n\
             | Name | Value | Note |\n| --- | ---: | :---: |\n\
             | a{i} | {} | {b}:`g({i})` |\n\
             | b{i} | {} | ~~old~~ new[^m{i}] |\n\n\
             - [x] done {i}\n- [ ] todo {i} with {a}:`h({i})`\n  - [ ] nested {i}\n\n\
             <div class=\"note\">\n<p>before a blank line {i}</p>\n\n\
             <svg:g id=\"s{i}\"></svg:g>\n</div>\n\n\
             [^n{i}]: Note {i}, with {a}:`int x = {i};` in it.\n\n\
             \x20   And a second paragraph of note {i}.\n\n\
             [^m{i}]: Short note {i}.\n\n",
            i * 7 % 1000,
            i / 2,
            i * 13 % 1000,
            i * 17 % 1000,
        ));
    }
    document
}

/// The real documents of `real-documents.json`, each read from the cache in `data/real-documents`
/// where its bytes are the pinned ones, and otherwise downloaded and checked before it is kept.
fn real_documents(harness: &Path) -> bake::Result<Vec<(String, Vec<u8>)>> {
    let sources: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
        harness.join("real-documents.json"),
    )?)
    .map_err(|error| bake::Error::new(format!("real-documents.json: {error}")))?;
    let cache = harness.join("data/real-documents");
    std::fs::create_dir_all(&cache)?;
    let mut documents = Vec::new();
    for source in sources.as_array().into_iter().flatten() {
        let field = |key: &str| {
            source[key]
                .as_str()
                .ok_or_else(|| bake::Error::new(format!("real-documents.json: no {key}")))
        };
        let (name, url, sha256) = (field("name")?, field("url")?, field("sha256")?);
        let path = cache.join(format!("{name}.md"));
        let kept = std::fs::read(&path)
            .ok()
            .filter(|data| self::sha256(data) == sha256);
        let data = match kept {
            Some(data) => data,
            None => {
                let partial = cache.join(format!("{name}.md.partial"));
                let downloaded = download(url, &partial).and_then(|()| {
                    let data = std::fs::read(&partial)?;
                    check(name, &data, sha256)?;
                    std::fs::rename(&partial, &path)?;
                    Ok(data)
                });
                if downloaded.is_err() {
                    let _ = std::fs::remove_file(&partial);
                }
                downloaded?
            }
        };
        documents.push((name.to_owned(), data));
    }
    Ok(documents)
}

/// The pauses, in seconds, before each attempt after the first that `download` makes at each
/// document: growing, so that its four attempts span an outage of about 100 s, as of
/// `raw.githubusercontent.com` answering 503 for a while.
const DOWNLOAD_PAUSES: [u64; 3] = [10, 30, 60];

/// Download `url` to `path` with `curl`, over HTTPS alone, redirects included, in up to four
/// attempts of at most a minute each, `DOWNLOAD_PAUSES` apart, so that a flaky network is tried
/// again and a document that cannot be had fails within six minutes. A final response that is a
/// client error, as a 404 for a document that is gone, or a redirect that curl does not follow,
/// as one to plain HTTP or a loop, fails at once, since trying again gives the same answer; a
/// server error, 408, 429, or a failure with no response or a cut-off body, as a timeout or a
/// lost connection, is tried again, as is any other failure of curl's. The caller checks the
/// SHA-256 after, once: a document whose bytes are not the pinned ones fails without another
/// attempt.
fn download(url: &str, path: &Path) -> bake::Result<()> {
    let attempts = DOWNLOAD_PAUSES.len() + 1;
    let mut pauses = DOWNLOAD_PAUSES.iter();
    let mut attempt = 1;
    loop {
        let output = std::process::Command::new("curl")
            .args(["--fail", "--silent", "--show-error", "--location"])
            .args(["--proto", "=https", "--proto-redir", "=https"])
            .args(["--connect-timeout", "20", "--max-time", "60"])
            .args(["--write-out", "%{response_code}", "--output"])
            .arg(path)
            .args(["--url", url])
            .stderr(std::process::Stdio::inherit())
            .output()
            .map_err(|error| bake::Error::new(format!("cannot run curl: {error}")))?;
        if output.status.success() {
            return Ok(());
        }
        // `--write-out` gives the last response's status, 000 where none came, and a 200 where
        // the body was cut off, which the status alone reports.
        let code = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let failure = match code.as_bytes().first() {
            Some(b'3'..=b'5') => format!("HTTP {code}, curl's {}", output.status),
            _ => format!("curl's {}", output.status),
        };
        // A 3xx is the last response after a redirect too, so it is final only where curl says
        // that it did not follow it: 1, to a protocol it refuses, or 47, in a loop.
        let unfollowed = code.starts_with('3') && matches!(output.status.code(), Some(1 | 47));
        if unfollowed || (code.starts_with('4') && code != "408" && code != "429") {
            return Err(bake::Error::new(format!(
                "downloading {url} failed with {failure}, which trying again would not change: \
                 check the document's url in benches/comparison/real-documents.json"
            )));
        }
        let Some(&pause) = pauses.next() else {
            return Err(bake::Error::new(format!(
                "downloading {url} failed {attempts} times, the last with {failure}"
            )));
        };
        eprintln!(
            "downloading {url} failed with {failure}; \
             trying again in {pause} s, attempt {} of {attempts}",
            attempt + 1
        );
        std::thread::sleep(std::time::Duration::from_secs(pause));
        attempt += 1;
    }
}

#[test]
fn the_generated_workloads_are_the_recorded_ones() {
    for (name, document) in generated() {
        let recorded = HISTORY.iter().find(|(each, ..)| *each == name).unwrap().2;
        assert_eq!(
            Some(sha256(document.as_bytes())).as_deref(),
            recorded,
            "{name}"
        );
    }
    assert_eq!(sha256(extensions(500).as_bytes()), EXTENSIONS_SHA256);
}
