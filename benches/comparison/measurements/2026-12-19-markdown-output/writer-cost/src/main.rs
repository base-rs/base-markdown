// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// The writer's cost alone: `writer-cost WORKLOAD WRITES` parses and normalizes the workload's
// documents once, then writes each `WRITES` times with `to_markdown`. Count instructions for some
// writes and for none, and divide the difference by the writes and the bytes written
// (`measure.sh`). With a `-plain` suffix, attention is removed from each document first, which
// gives the same text without attention markers.
//
// Workloads: `light` (emphasis-dense prose), `stara` (`*a* ` repeated), `docs` (the Markdown
// files of the repository at `DOCS`, its `context` and `design` directories and its root), and
// `real` (every document in the NUL-separated file at `REAL`).

use base_markdown::stream::{EventKind, Tag, TagKind};
use base_markdown::{to_markdown, AstBuilder, Document, ParseOptions};
use std::hint::black_box;

fn markdown_files(directory: &str) -> Vec<String> {
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| std::fs::read_to_string(path).unwrap())
        .collect()
}

fn sources(name: &str) -> Vec<String> {
    match name {
        "light" => vec![
            "Some *emphasis* and **strong** text with `code` and a [link](u).\n\n".repeat(2000),
        ],
        "stara" => vec!["*a* ".repeat(10_000)],
        "docs" => {
            let root = std::env::var("DOCS").expect("DOCS names a repository checkout");
            let mut documents = markdown_files(&format!("{root}/context"));
            documents.extend(markdown_files(&format!("{root}/design")));
            documents.extend(markdown_files(&root));
            documents
        }
        "real" => {
            let path = std::env::var("REAL").expect("REAL names a NUL-separated corpus");
            std::fs::read_to_string(path)
                .unwrap()
                .split('\0')
                .filter(|document| !document.is_empty())
                .map(String::from)
                .collect()
        }
        _ => panic!("unknown workload {name}"),
    }
}

// The document without its attention: emphasis, strong and strikethrough are dropped from its
// events, leaving their children, and the result is normalized.
fn plain(document: &Document<String>, source: &str) -> Document<String> {
    let mut events = document.events().filter(|event| {
        !matches!(
            event.as_ref().unwrap().kind,
            EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)
                | EventKind::End(TagKind::Emphasis | TagKind::Strong | TagKind::Delete)
        )
    });
    let mut builder = AstBuilder::with_options(document.parse_options().clone());
    builder.consume(&mut events, usize::MAX).unwrap();
    let mut plain = builder.finish(source.to_owned()).unwrap();
    plain.normalize();
    plain
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let (name, without_attention) = match arguments[1].strip_suffix("-plain") {
        Some(name) => (name, true),
        None => (arguments[1].as_str(), false),
    };
    let writes: usize = arguments[2].parse().unwrap();
    let options = ParseOptions::default();
    let mut documents = Vec::new();
    let mut bytes = 0;
    for source in sources(name) {
        let mut document = Document::parse(source.clone(), &options).unwrap();
        document.normalize();
        let document = if without_attention {
            plain(&document, &source)
        } else {
            document
        };
        // A document the writer refuses is left out of both counts.
        if let Ok(output) = to_markdown(&document) {
            bytes += output.len();
            documents.push(document);
        }
    }
    for _ in 0..writes {
        for document in &documents {
            black_box(to_markdown(document).ok());
        }
    }
    eprintln!("BYTES {bytes} DOCUMENTS {}", documents.len());
}
