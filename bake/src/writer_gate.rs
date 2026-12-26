// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The writer gate, `test:writer-gate` (`context/roundtrip-fuzz.md`): what a change does to the
//! Markdown the writer gives, over a corpus that the driver (`writer-gate/`) makes from the
//! repository's own generators, test inputs and documents, compared input by input with the
//! base revision.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::io::{BufRead as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

/// The inputs per generator that the corpus holds by default.
const DEFAULT_SIZE: usize = 30_000;

/// The changed inputs of each verdict whose whole writes `changed-full.jsonl` holds by default.
const DEFAULT_FULL: usize = 3;

/// The seconds the driver may take over one input, all of its writes, by default.
const DEFAULT_TIMEOUT: u64 = 120;

/// The bytes an excerpt holds before the first byte at which two writes differ, and after it.
const EXCERPT_BEFORE: usize = 40;
const EXCERPT_AFTER: usize = 80;

/// The longest source that `changed.jsonl` holds; a longer one is found by its ID in `corpus/`.
const SOURCE_LIMIT: usize = 1_000;

/// The driver's source, relative to a tree.
const DRIVER: &str = "writer-gate/src/main.rs";

/// The file that marks a directory as the task's output, which it may then clear.
const MARKER: &str = ".writer-gate";

/// What the driver writes for an input that panicked as a whole, and what the task writes for
/// one that the driver crashed on, or took longer than `--timeout` over. Each stands for every
/// cell of the input, as its write and its class.
const WHOLE: [&str; 3] = ["panicked", "crashed", "timeout"];

/// Build the driver at `--base` and at the working tree, write the corpus through each, and
/// report the writes that differ, by how they read back, by tree, by option set, by preset and
/// by corpus, in `--output`, by default `target/writer-gate`: `summary.md`; `changed.txt`, one
/// line per changed input; `changed.jsonl`, for each changed input, its changed writes grouped
/// by verdict and read-back class, with an excerpt of both writes around the first byte at
/// which they differ; `changed-full.jsonl`, the whole writes of the first `--full` changed
/// inputs of each verdict; and `read-otherwise.txt`, the inputs whose writes are the same but
/// read back otherwise. It fails where the working tree panics, crashes or times out on an input
/// that the base does not, after writing the reports. With `--base-driver true`, the base's side is
/// built from the base's own driver rather than the working tree's, for a change to the public API
/// that the driver uses.
#[bake::task(name = "test:writer-gate")]
#[allow(clippy::too_many_arguments)]
fn writer_gate(
    context: &mut bake::Context,
    #[bake(
        named,
        help = "The revision compared with the working tree, such as origin/main."
    )]
    base: String,
    #[bake(
        help = "The output directory, relative to the repository root; defaults to target/writer-gate."
    )]
    output: Option<PathBuf>,
    #[bake(help = "Inputs per generator in the corpus; defaults to 30000.")] size: Option<usize>,
    #[bake(
        help = "A directory of NUL-separated chunks (NAME.nul), relative to the repository root, to run instead of the corpus."
    )]
    corpus: Option<PathBuf>,
    #[bake(
        help = "Changed inputs of each verdict whose whole writes changed-full.jsonl holds; defaults to 3."
    )]
    full: Option<usize>,
    #[bake(help = "Processes to run at once; defaults to the available parallelism.")] jobs: Option<
        usize,
    >,
    #[bake(help = "Seconds the driver may take over one input; defaults to 120.")] timeout: Option<
        u64,
    >,
    #[bake(
        named,
        default = false,
        help = "Build the base's side from the base's own driver, for a change to the public API that the driver uses."
    )]
    base_driver: bool,
) -> bake::Result<String> {
    let root = context.root().to_path_buf();
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let out = output.map_or_else(|| target.join("writer-gate"), |output| root.join(output));
    claim(&out)?;
    let out = std::fs::canonicalize(&out)?;
    let sha = git(
        &root,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{base}^{{commit}}"),
        ],
    )?;
    let head = git(&root, &["rev-parse", "--verify", "HEAD"]).unwrap_or_default();
    let dirty = git(&root, &["status", "--porcelain"]).is_ok_and(|status| !status.is_empty());

    // The base's tree, unpacked once and kept for the next run; any other base's is removed.
    let trees = out.join("trees");
    std::fs::create_dir_all(&trees)?;
    for entry in std::fs::read_dir(&trees)? {
        let path = entry?.path();
        if path.file_name().is_some_and(|name| name != sha.as_str()) {
            remove(&path)?;
        }
    }
    let base_tree = trees.join(&sha);
    if !base_tree.join(".complete").exists() {
        archive(&root, &sha, &base_tree)?;
    }
    // The base's side is built from the working tree's driver, so that both make the same
    // writes, or, where the change is to the public API the driver uses, from the base's own.
    let (base_source, drivers, hint) = if base_driver {
        if !base_tree.join(DRIVER).exists() {
            return Err(bake::Error::new(format!(
                "the base {sha} has no driver, {DRIVER}; compare against a later base"
            )));
        }
        (
            &base_tree,
            "each side's own driver",
            "the base's driver may need a dependency that the working tree's manifest lacks",
        )
    } else {
        (
            &root,
            "the working tree's driver",
            "the driver uses only public API, which the base may not have; for a change to that API, give --base-driver true",
        )
    };
    eprintln!("writer-gate: building {drivers} at {sha} and at the working tree");
    let base_driver = build(context, &root, base_source, &base_tree, &out, "base", hint)?;
    let head_driver = build(
        context,
        &root,
        &root,
        &root,
        &out,
        "head",
        "the working tree's driver must build against its own library",
    )?;
    // Each side's lines are read by the working tree's labels, so drivers that label their writes
    // otherwise cannot be compared.
    let labels = driver_labels(&head_driver, "head")?;
    if labels != driver_labels(&base_driver, "base")? {
        return Err(bake::Error::new(
            "the base's driver labels its writes otherwise than the working tree's, so they cannot be compared; keep the labels where the driver changes",
        ));
    }

    let (chunks_directory, corpus_name) = match corpus {
        Some(corpus) => (root.join(&corpus), corpus.display().to_string()),
        None => {
            let directory = out.join("corpus");
            remove(&directory)?;
            let files = out.join("files.txt");
            let listed = git(&root, &["ls-files", "--", "*.rs", "*.md"])?;
            let paths: String = listed
                .lines()
                .filter(|path| !path.starts_with("writer-gate/"))
                .map(|path| format!("{}\n", root.join(path).display()))
                .collect();
            std::fs::write(&files, paths)?;
            let report = Command::new(&head_driver)
                .arg("corpus")
                .arg(&files)
                .arg(&directory)
                .arg(size.unwrap_or(DEFAULT_SIZE).to_string())
                .stderr(Stdio::inherit())
                .output()?;
            if !report.status.success() {
                return Err(bake::Error::new(format!(
                    "writing the corpus failed: {}",
                    report.status
                )));
            }
            std::fs::write(out.join("corpus.txt"), &report.stdout)?;
            (directory, "corpus/".to_owned())
        }
    };
    let mut chunks: Vec<PathBuf> = std::fs::read_dir(&chunks_directory)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "nul"))
        .collect();
    chunks.sort();
    if chunks.is_empty() {
        return Err(bake::Error::new(format!(
            "no chunks (NAME.nul) in {}",
            chunks_directory.display()
        )));
    }

    let jobs = jobs
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from))
        .max(1);
    let timeout = Duration::from_secs(timeout.unwrap_or(DEFAULT_TIMEOUT));
    if timeout.is_zero() {
        return Err(bake::Error::new("--timeout must be at least 1 second"));
    }
    eprintln!(
        "writer-gate: writing {} chunks through both drivers, {jobs} at a time",
        chunks.len()
    );
    for side in ["base", "head"] {
        let directory = out.join(side);
        remove(&directory)?;
        std::fs::create_dir_all(&directory)?;
    }
    let work: Vec<(&Path, &Path, PathBuf)> = chunks
        .iter()
        .flat_map(|chunk| {
            [("base", &base_driver), ("head", &head_driver)].map(|(side, driver)| {
                (
                    driver.as_path(),
                    chunk.as_path(),
                    out.join(side).join(format!("{}.txt", stem(chunk))),
                )
            })
        })
        .collect();
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                while let Some((driver, chunk, lines)) =
                    work.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    if let Err(error) = run_chunk(driver, chunk, lines, timeout) {
                        failures
                            .lock()
                            .unwrap()
                            .push(format!("{}: {error}", lines.display()));
                    }
                }
            });
        }
    });
    if let Some(failure) = failures.into_inner().unwrap().first() {
        return Err(bake::Error::new(format!(
            "running the driver failed: {failure}"
        )));
    }

    let mut comparison = Comparison::new(labels);
    for chunk in &chunks {
        let stem = stem(chunk);
        let base_lines = std::fs::read_to_string(out.join("base").join(format!("{stem}.txt")))?;
        let head_lines = std::fs::read_to_string(out.join("head").join(format!("{stem}.txt")))?;
        comparison.add(&stem, &base_lines, &head_lines)?;
    }

    let (excerpts, whole) = details(
        &comparison,
        &chunks_directory,
        [&base_driver, &head_driver],
        full.unwrap_or(DEFAULT_FULL),
        jobs,
    );
    std::fs::write(out.join("changed.jsonl"), excerpts)?;
    std::fs::write(out.join("changed-full.jsonl"), whole)?;
    std::fs::write(
        out.join("changed.txt"),
        comparison.list(&comparison.changed),
    )?;
    std::fs::write(
        out.join("read-otherwise.txt"),
        comparison.list(&comparison.read_otherwise_inputs),
    )?;
    let head_name = if dirty {
        format!("{head} with changes")
    } else {
        head
    };
    let summary = comparison.summary(&sha, &head_name, &corpus_name, drivers);
    std::fs::write(out.join("summary.md"), &summary)?;
    eprintln!("{summary}");
    let message = format!(
        "{} of {} inputs changed, in {} writes; reports in {}",
        comparison.changed.len(),
        comparison.inputs,
        comparison.writes_changed,
        out.display()
    );
    if comparison.new_failures > 0 {
        return Err(bake::Error::new(format!(
            "the working tree panics, crashes or times out on {} inputs that the base does not; {message}",
            comparison.new_failures
        )));
    }
    Ok(message)
}

/// The labels of `driver`'s writes, one for each cell of its lines, at `side`.
fn driver_labels(driver: &Path, side: &str) -> bake::Result<Vec<String>> {
    let labels = Command::new(driver).arg("labels").output()?;
    if !labels.status.success() {
        return Err(bake::Error::new(format!(
            "the {side} driver's labels failed: {}",
            labels.status
        )));
    }
    Ok(String::from_utf8_lossy(&labels.stdout)
        .lines()
        .map(str::to_owned)
        .collect())
}

/// The name of a chunk, its file name without `.nul`.
fn stem(chunk: &Path) -> String {
    chunk
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Make `out` the task's output directory, which it may clear: one that is new or empty, or that
/// an earlier run marked.
fn claim(out: &Path) -> bake::Result<()> {
    if out.exists() && !out.join(MARKER).exists() && std::fs::read_dir(out)?.next().is_some() {
        return Err(bake::Error::new(format!(
            "{} is neither empty nor an output of test:writer-gate; choose another --output",
            out.display()
        )));
    }
    std::fs::create_dir_all(out)?;
    std::fs::write(out.join(MARKER), "")?;
    Ok(())
}

/// Remove `path`, a directory or a file under the task's output, such as a `.tar` that an
/// interrupted run left, if it is there.
fn remove(path: &Path) -> bake::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn git(root: &Path, arguments: &[&str]) -> bake::Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(arguments)
        .output()?;
    if !output.status.success() {
        return Err(bake::Error::new(format!(
            "git {} failed: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Unpack the tree of `sha` into `directory`, which then holds `.complete`.
fn archive(root: &Path, sha: &str, directory: &Path) -> bake::Result<()> {
    if directory.exists() {
        std::fs::remove_dir_all(directory)?;
    }
    std::fs::create_dir_all(directory)?;
    let tar = directory.with_extension("tar");
    git(
        root,
        &[
            "archive",
            "--output",
            &tar.to_string_lossy(),
            "--end-of-options",
            sha,
        ],
    )?;
    let status = Command::new("tar")
        .arg("-xf")
        .arg(&tar)
        .arg("-C")
        .arg(directory)
        .status()?;
    std::fs::remove_file(&tar)?;
    if !status.success() {
        return Err(bake::Error::new(format!(
            "unpacking {sha} failed: {status}"
        )));
    }
    std::fs::write(directory.join(".complete"), sha)?;
    Ok(())
}

/// Build the driver at `source`, its `writer-gate/src/main.rs`, against the library at `tree`, as
/// a package of its own in `out/driver-SIDE`, with the lockfile of the working tree at `root`, so
/// that both sides build the same dependencies, and debug assertions on, so that the library
/// checks its own values as the tests do. Returns the executable, or an error that ends in `hint`.
fn build(
    context: &mut bake::Context,
    root: &Path,
    source: &Path,
    tree: &Path,
    out: &Path,
    side: &str,
    hint: &str,
) -> bake::Result<PathBuf> {
    let package = out.join(format!("driver-{side}"));
    std::fs::create_dir_all(&package)?;
    let manifest = format!(
        "[package]\nname = \"base-markdown-writer-gate\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\nautobins = false\n\n\
         [[bin]]\nname = \"writer-gate\"\npath = {main:?}\n\n\
         [dependencies]\nbase-markdown = {{ path = {tree:?} }}\nregex = \"1\"\nserde_json = \"1\"\n\n\
         [lints.rust]\nunexpected_cfgs = {{ level = \"warn\", check-cfg = [\"cfg(linear_time)\"] }}\n\n\
         [profile.release]\ndebug-assertions = true\noverflow-checks = true\n\n[workspace]\n",
        main = source.join(DRIVER).display().to_string(),
        tree = tree.display().to_string(),
    );
    std::fs::write(package.join("Cargo.toml"), manifest)?;
    std::fs::copy(root.join("Cargo.lock"), package.join("Cargo.lock"))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let target = out.join(format!("target-{side}"));
    let status = context
        .command(cargo)
        .args(["build", "--quiet", "--release", "--manifest-path"])
        .arg(package.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .status()?;
    if !status.success() {
        return Err(bake::Error::new(format!(
            "building the driver at {} against {} failed: {status}; {hint}",
            source.display(),
            tree.display()
        )));
    }
    Ok(target.join("release").join("writer-gate"))
}

/// Run `driver` over `chunk` into `lines`, one line per input, each read as it comes.
///
/// - A run that the system ends, as a stack overflow does, is resumed after the input it was
///   writing, which is recorded as `crashed`.
/// - An input that takes longer than `timeout` is recorded as `timeout`; the run is killed and
///   resumed after it.
/// - A run that exits with a status before the end, as a panic outside an input does, such as a
///   chunk that is not UTF-8, is an error, with what the driver wrote to stderr.
fn run_chunk(driver: &Path, chunk: &Path, lines: &Path, timeout: Duration) -> bake::Result<()> {
    let inputs = std::fs::read(chunk)?
        .split(|&byte| byte == 0)
        .filter(|source| !source.is_empty())
        .count();
    let stem = stem(chunk);
    let mut text = String::new();
    let mut from = 0;
    while from < inputs {
        let mut child = Command::new(driver)
            .arg("run")
            .arg(chunk)
            .arg(from.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().expect("the driver's stdout is piped");
        let mut stderr = child.stderr.take().expect("the driver's stderr is piped");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut stdout = std::io::BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match stdout.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let errors = std::thread::spawn(move || {
            let mut errors = String::new();
            let _ = stderr.read_to_string(&mut errors);
            errors
        });
        let mut timed_out = false;
        loop {
            match receiver.recv_timeout(timeout) {
                // Only whole lines count; a crash can cut the last one short.
                Ok(line) if line.ends_with('\n') => {
                    let id = format!("{stem}:{from}\t");
                    if !line.starts_with(&id) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(bake::Error::new(format!(
                            "the driver wrote {:?} where {id:?} was due",
                            line.trim_end()
                        )));
                    }
                    text.push_str(&line);
                    from += 1;
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let _ = child.kill();
                    timed_out = true;
                    break;
                }
            }
        }
        let status = child.wait()?;
        let _ = reader.join();
        let errors = errors.join().unwrap_or_default();
        if timed_out {
            writeln!(text, "{stem}:{from}\ttimeout").expect("writing to a String cannot fail");
            from += 1;
        } else if from < inputs && status.code().is_none() {
            writeln!(text, "{stem}:{from}\tcrashed").expect("writing to a String cannot fail");
            from += 1;
        } else if from < inputs || !status.success() {
            return Err(bake::Error::new(format!(
                "the driver stopped after {from} of {inputs} inputs: {status}: {}",
                errors.trim()
            )));
        }
    }
    std::fs::write(lines, text)?;
    Ok(())
}

/// Whether a cell's class is a failure: a panic, in writing or in reading back, or an input that
/// panicked, crashed or timed out as a whole.
fn failed(class: &str) -> bool {
    class == "panic" || WHOLE.contains(&class)
}

/// What one changed cell did, first by failures, then by refusals, then by HTML:
///
/// - `panic`, the working tree fails where the base does not; `fixed`, the other way round; or
///   `panic-changed`, both fail, otherwise;
/// - `refused`, the working tree refuses where the base does not; `unrefused`, the other way
///   round; or `refusal-changed`, both refuse, by another rule;
/// - `same-html` or `html-changed`, both writes read back, as the same HTML or not.
fn verdict(base: &[&str; 3], head: &[&str; 3]) -> &'static str {
    let refused = |cell: &[&str; 3]| cell[1] == "refused";
    match (failed(base[1]), failed(head[1])) {
        (false, true) => "panic",
        (true, false) => "fixed",
        (true, true) => "panic-changed",
        (false, false) => match (refused(base), refused(head)) {
            (false, false) if base[2] == head[2] => "same-html",
            (false, false) => "html-changed",
            (false, true) => "refused",
            (true, false) => "unrefused",
            (true, true) => "refusal-changed",
        },
    }
}

/// The verdicts, in the order the summary gives them.
const VERDICTS: [&str; 8] = [
    "same-html",
    "html-changed",
    "refused",
    "unrefused",
    "refusal-changed",
    "panic",
    "fixed",
    "panic-changed",
];

/// A changed cell: its index among the labels, its verdict, and its class at each side.
#[derive(Debug, PartialEq)]
struct ChangedCell {
    index: usize,
    verdict: &'static str,
    classes: [String; 2],
}

struct Changed {
    id: String,
    cells: Vec<ChangedCell>,
    /// At each side, whether the input crashed or timed out as a whole, so that the driver's
    /// `detail` cannot give its writes.
    unavailable: [bool; 2],
}

/// The counts of a group of writes: of the inputs that have one, and of the writes, by verdict.
#[derive(Default)]
struct Counts {
    inputs: usize,
    writes: BTreeMap<&'static str, usize>,
}

struct Comparison {
    labels: Vec<String>,
    inputs: usize,
    writes: usize,
    writes_changed: usize,
    changed: Vec<Changed>,
    by_corpus: BTreeMap<String, (usize, usize)>,
    by_part: [BTreeMap<String, Counts>; 3],
    classes: BTreeMap<(String, String), usize>,
    /// Writes that are the same, but read back otherwise: a change to the parser or renderer.
    read_otherwise: BTreeMap<(String, String), usize>,
    read_otherwise_inputs: Vec<Changed>,
    /// At each side, the inputs that panicked, crashed or timed out as a whole, by which.
    whole: [BTreeMap<String, usize>; 2],
    /// At each side, the writes that failed ([`failed`]).
    failed_writes: [usize; 2],
    /// The inputs with a write that fails at the working tree and not at the base.
    new_failures: usize,
}

impl Comparison {
    fn new(labels: Vec<String>) -> Self {
        Self {
            labels,
            inputs: 0,
            writes: 0,
            writes_changed: 0,
            changed: Vec::new(),
            by_corpus: BTreeMap::new(),
            by_part: Default::default(),
            classes: BTreeMap::new(),
            read_otherwise: BTreeMap::new(),
            read_otherwise_inputs: Vec::new(),
            whole: Default::default(),
            failed_writes: [0; 2],
            new_failures: 0,
        }
    }

    /// The cells of a driver's line, each `[WRITE, CLASS, HTML]`; an input that failed as a whole
    /// is that word, as each cell's write and class.
    fn cells<'a>(&self, id: &str, cells: &'a str) -> bake::Result<Vec<[&'a str; 3]>> {
        if WHOLE.contains(&cells) {
            return Ok(vec![[cells, cells, "-"]; self.labels.len()]);
        }
        let cells: Vec<[&str; 3]> = cells
            .split(' ')
            .map(|cell| {
                let mut parts = cell.splitn(3, ':');
                [(); 3].map(|()| parts.next().unwrap_or_default())
            })
            .collect();
        if cells.len() != self.labels.len() {
            return Err(bake::Error::new(format!(
                "{id}: {} cells, where the labels are {}",
                cells.len(),
                self.labels.len()
            )));
        }
        Ok(cells)
    }

    fn add(&mut self, stem: &str, base: &str, head: &str) -> bake::Result<()> {
        let corpus = stem.split('~').next().unwrap_or(stem).to_owned();
        let (base, head): (Vec<&str>, Vec<&str>) = (base.lines().collect(), head.lines().collect());
        if base.len() != head.len() {
            return Err(bake::Error::new(format!(
                "{stem}: {} lines at the base, {} at the working tree",
                base.len(),
                head.len()
            )));
        }
        for (base_line, head_line) in base.iter().zip(&head) {
            let (id, base_line) = base_line.split_once('\t').unwrap_or((base_line, ""));
            let (head_id, head_line) = head_line.split_once('\t').unwrap_or((head_line, ""));
            if id != head_id {
                return Err(bake::Error::new(format!(
                    "{stem}: {id} at the base where the working tree has {head_id}"
                )));
            }
            self.inputs += 1;
            self.writes += self.labels.len();
            self.by_corpus.entry(corpus.clone()).or_default().0 += 1;
            let sides = [base_line, head_line];
            let cells = [self.cells(id, base_line)?, self.cells(id, head_line)?];
            for side in 0..2 {
                if WHOLE.contains(&sides[side]) {
                    *self.whole[side].entry(sides[side].to_owned()).or_default() += 1;
                }
                self.failed_writes[side] +=
                    cells[side].iter().filter(|cell| failed(cell[1])).count();
            }
            if base_line == head_line {
                continue;
            }
            let (mut changed, mut otherwise) = (Vec::new(), Vec::new());
            let mut new_failure = false;
            for (index, (b, h)) in cells[0].iter().zip(&cells[1]).enumerate() {
                if b == h {
                    continue;
                }
                new_failure |= failed(h[1]) && !failed(b[1]);
                let cell = ChangedCell {
                    index,
                    verdict: verdict(b, h),
                    classes: [b[1].to_owned(), h[1].to_owned()],
                };
                let key = (b[1].to_owned(), h[1].to_owned());
                if b[0] == h[0] {
                    *self.read_otherwise.entry(key).or_default() += 1;
                    otherwise.push(cell);
                } else {
                    *self.classes.entry(key).or_default() += 1;
                    changed.push(cell);
                }
            }
            self.new_failures += usize::from(new_failure);
            let unavailable = sides.map(|cells| cells == "crashed" || cells == "timeout");
            if !otherwise.is_empty() {
                self.read_otherwise_inputs.push(Changed {
                    id: id.to_owned(),
                    cells: otherwise,
                    unavailable,
                });
            }
            if changed.is_empty() {
                continue;
            }
            self.by_corpus.entry(corpus.clone()).or_default().1 += 1;
            self.writes_changed += changed.len();
            let mut seen: [BTreeSet<&str>; 3] = Default::default();
            for cell in &changed {
                for (part, name) in self.labels[cell.index].split('/').enumerate().take(3) {
                    let counts = self.by_part[part].entry(name.to_owned()).or_default();
                    *counts.writes.entry(cell.verdict).or_default() += 1;
                    if seen[part].insert(name) {
                        counts.inputs += 1;
                    }
                }
            }
            self.changed.push(Changed {
                id: id.to_owned(),
                cells: changed,
                unavailable,
            });
        }
        Ok(())
    }

    /// `changed.txt`, or `read-otherwise.txt`: per input, its ID, its cells, and how many of
    /// those do not read back as the same HTML, then, for each verdict, `VERDICT=COUNT@CELLS`, its
    /// cells' count and their labels, as [`Comparison::compact`] writes them.
    fn list(&self, inputs: &[Changed]) -> String {
        let mut list = String::new();
        for input in inputs {
            let otherwise = input
                .cells
                .iter()
                .filter(|cell| cell.verdict != "same-html")
                .count();
            let mut by_verdict: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
            for cell in &input.cells {
                by_verdict.entry(cell.verdict).or_default().push(cell.index);
            }
            let verdicts: Vec<String> = by_verdict
                .iter()
                .map(|(verdict, cells)| {
                    format!("{verdict}={}@{}", cells.len(), self.compact(cells))
                })
                .collect();
            writeln!(
                list,
                "{}\t{}\t{otherwise}\t{}",
                input.id,
                input.cells.len(),
                verdicts.join(" ")
            )
            .expect("writing to a String cannot fail");
        }
        list
    }

    /// The labels of `cells`, `PRESET/TREE/OPTIONS`, compacted: a part is `*` where the cells
    /// hold every value of it, or its values joined by `,`, and where the cells are not every
    /// combination of their parts' values, they are split by preset, then by tree, and the
    /// pieces joined by `;`.
    fn compact(&self, cells: &[usize]) -> String {
        let parts: Vec<Vec<&str>> = self
            .labels
            .iter()
            .map(|label| label.split('/').collect())
            .collect();
        // Each part's values, in the order of the labels.
        let mut universe: [Vec<&str>; 3] = Default::default();
        for label in &parts {
            for (part, value) in label.iter().enumerate().take(3) {
                if !universe[part].contains(value) {
                    universe[part].push(value);
                }
            }
        }
        let tuples: Vec<[&str; 3]> = cells
            .iter()
            .map(|&cell| [parts[cell][0], parts[cell][1], parts[cell][2]])
            .collect();
        compact_parts(&tuples, &universe, 0, "")
    }

    fn summary(&self, base: &str, head: &str, corpus: &str, drivers: &str) -> String {
        let mut summary = String::new();
        let mut line =
            |text: String| writeln!(summary, "{text}").expect("writing to a String cannot fail");
        let whole = |side: usize| {
            let counts: Vec<String> = self.whole[side]
                .iter()
                .map(|(word, count)| format!("{count} {word}"))
                .collect();
            if counts.is_empty() {
                "none".to_owned()
            } else {
                counts.join(", ")
            }
        };
        line(format!("## Writer gate: {base} against {head}\n"));
        line(format!("Written by {drivers}.\n"));
        line(format!(
            "{} inputs from `{corpus}`, each written {} ways (preset/tree/options), {} writes: {} inputs changed, in {} writes.\n",
            self.inputs,
            self.labels.len(),
            self.writes,
            self.changed.len(),
            self.writes_changed,
        ));
        line(format!(
            "Inputs that failed as a whole: {} at the base, {} at the working tree. Writes that panicked, in writing or reading back, or failed with their input: {} at the base, {} at the working tree. Inputs with a write that fails at the working tree and not at the base: {}.\n",
            whole(0),
            whole(1),
            self.failed_writes[0],
            self.failed_writes[1],
            self.new_failures,
        ));
        for (part, title) in ["Preset", "Tree", "Options"].iter().enumerate() {
            line(format!(
                "| {title} | Inputs | Writes | {} |",
                VERDICTS.join(" | ")
            ));
            line(format!(
                "| --- | --- | --- |{}",
                " --- |".repeat(VERDICTS.len())
            ));
            for (name, counts) in &self.by_part[part] {
                let total: usize = counts.writes.values().sum();
                let cells: Vec<String> = VERDICTS
                    .iter()
                    .map(|verdict| counts.writes.get(verdict).copied().unwrap_or(0).to_string())
                    .collect();
                line(format!(
                    "| {name} | {} | {total} | {} |",
                    counts.inputs,
                    cells.join(" | "),
                ));
            }
            line(String::new());
        }
        line("| Corpus | Inputs | Changed |".to_owned());
        line("| --- | --- | --- |".to_owned());
        for (corpus, (inputs, changed)) in &self.by_corpus {
            line(format!("| {corpus} | {inputs} | {changed} |"));
        }
        line(String::new());
        line("| Read back, base → working tree | Changed writes |".to_owned());
        line("| --- | --- |".to_owned());
        for ((base, head), count) in &self.classes {
            line(format!("| {base} → {head} | {count} |"));
        }
        if !self.read_otherwise.is_empty() {
            line(String::new());
            line(format!(
                "Writes that are the same but read back otherwise, which a change to the parser or renderer gives, in {} inputs (`read-otherwise.txt`):\n",
                self.read_otherwise_inputs.len()
            ));
            line("| Read back, base → working tree | Writes |".to_owned());
            line("| --- | --- |".to_owned());
            for ((base, head), count) in &self.read_otherwise {
                line(format!("| {base} → {head} | {count} |"));
            }
        }
        summary
    }
}

/// The values of `part` that `tuples` hold, in the order of `universe`, as `*` where that is all
/// of them.
fn part_values(
    tuples: &[[&str; 3]],
    universe: &[Vec<&str>; 3],
    part: usize,
) -> (Vec<String>, usize) {
    let values: Vec<String> = universe[part]
        .iter()
        .filter(|value| tuples.iter().any(|tuple| tuple[part] == **value))
        .map(|value| (*value).to_owned())
        .collect();
    let count = values.len();
    if count == universe[part].len() {
        (vec!["*".to_owned()], count)
    } else {
        (values, count)
    }
}

/// `tuples` from part `from` on, after `prefix`, as [`Comparison::compact`] writes them.
fn compact_parts(
    tuples: &[[&str; 3]],
    universe: &[Vec<&str>; 3],
    from: usize,
    prefix: &str,
) -> String {
    let mut product = 1;
    let mut rendered = Vec::new();
    for part in from..3 {
        let (values, count) = part_values(tuples, universe, part);
        product *= count;
        rendered.push(values.join(","));
    }
    let mut distinct = tuples.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    if distinct.len() == product || from == 2 {
        return format!("{prefix}{}", rendered.join("/"));
    }
    universe[from]
        .iter()
        .filter_map(|value| {
            let subset: Vec<[&str; 3]> = tuples
                .iter()
                .copied()
                .filter(|tuple| tuple[from] == *value)
                .collect();
            (!subset.is_empty())
                .then(|| compact_parts(&subset, universe, from + 1, &format!("{prefix}{value}/")))
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// `changed.jsonl` and `changed-full.jsonl`, or a chunk's share of them.
type Details = (String, String);

/// A group of an input's changed writes, those with the same verdict and the same read-back
/// class at each side: their cells, the excerpts of the first ([`excerpt`]), with its offset of
/// difference and both its writes' lengths, and the distinct pairs of excerpts among them.
struct Group<'a> {
    key: (&'static str, &'a [String; 2]),
    cells: Vec<usize>,
    first: (usize, usize, usize, String, String),
    /// At each side, whether `detail` failed to give the first write, whose excerpt is then
    /// `null`.
    missing: [bool; 2],
    excerpts: HashSet<(String, String)>,
}

/// The text of a cell of the driver's `detail`: its write, or why there is none; where the input
/// is `unavailable` at that side, as it crashed or timed out, `class`, that word; or nothing, where
/// `detail` failed to give it.
fn written<'a>(cell: &'a serde_json::Value, class: &'a str, unavailable: bool) -> Option<&'a str> {
    cell["written"]["ok"]
        .as_str()
        .or_else(|| cell["written"]["err"].as_str())
        .or(unavailable.then_some(class))
}

/// The largest char boundary of `text` at or before `at`, and the smallest at or after it.
fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// The first byte at which `base` and `head` differ, and each one's excerpt around it: from
/// `EXCERPT_BEFORE` bytes before it, which both writes share, to `EXCERPT_AFTER` after it.
fn excerpt<'a>(base: &'a str, head: &'a str) -> (usize, &'a str, &'a str) {
    let at = base
        .bytes()
        .zip(head.bytes())
        .position(|(base, head)| base != head)
        .unwrap_or_else(|| base.len().min(head.len()));
    let start = floor_boundary(base, at.saturating_sub(EXCERPT_BEFORE));
    let cut = |text: &'a str| &text[start..ceil_boundary(text, at + EXCERPT_AFTER).max(start)];
    (at, cut(base), cut(head))
}

/// `changed.jsonl` and `changed-full.jsonl`, from both drivers' `detail` of every changed input,
/// a chunk at a time, `jobs` at once, each line read from both as it comes, so that no chunk's
/// writes are held whole.
///
/// A line of `changed.jsonl` holds an input's ID, its source where it is short, and its changed
/// writes in groups ([`Group`]), each of writes with the same verdict and the same read-back class
/// at each side: the group's writes as [`Comparison::compact`] writes them, how many there are,
/// how many distinct pairs of excerpts they make, and the first one's offset and excerpts, with
/// its writes' lengths. The groups' counts add up to the input's changed writes.
/// `changed-full.jsonl` holds the whole writes of each changed cell of the first `full` inputs of
/// each verdict.
///
/// The driver's `detail` is not asked for an input that crashed or timed out at that side; its
/// writes there are the word. Should `detail` fail otherwise, its writes are missing: the group
/// gives `missing`, `true` at that side, with `null` for its excerpt and length; the task warns of
/// it; and the counts, which come from `run`, stay as they are.
fn details(
    comparison: &Comparison,
    chunks: &Path,
    drivers: [&Path; 2],
    full: usize,
    jobs: usize,
) -> Details {
    // The inputs that `changed-full.jsonl` holds: an input counts toward each of its verdicts.
    let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
    let mut whole = HashSet::new();
    for input in &comparison.changed {
        let verdicts: BTreeSet<&str> = input.cells.iter().map(|cell| cell.verdict).collect();
        if verdicts
            .iter()
            .any(|verdict| taken.get(verdict).copied().unwrap_or(0) < full)
        {
            whole.insert(input.id.as_str());
            for verdict in verdicts {
                *taken.entry(verdict).or_default() += 1;
            }
        }
    }
    let mut by_chunk: Vec<(&str, Vec<&Changed>)> = Vec::new();
    for input in &comparison.changed {
        let (stem, _) = input
            .id
            .rsplit_once(':')
            .expect("an input ID is CHUNK:INDEX");
        match by_chunk.last_mut() {
            Some((last, inputs)) if *last == stem => inputs.push(input),
            _ => by_chunk.push((stem, vec![input])),
        }
    }
    let results: Vec<Mutex<Details>> = by_chunk.iter().map(|_| Mutex::default()).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                while let Some(index) = Some(next.fetch_add(1, Ordering::Relaxed))
                    .filter(|&index| index < by_chunk.len())
                {
                    let (stem, inputs) = &by_chunk[index];
                    let result = chunk_details(
                        comparison,
                        &chunks.join(format!("{stem}.nul")),
                        inputs,
                        drivers,
                        &whole,
                    );
                    *results[index].lock().unwrap() = result;
                }
            });
        }
    });
    let (mut excerpts, mut full_writes) = (String::new(), String::new());
    for result in results {
        let (chunk_excerpts, chunk_full) = result.into_inner().unwrap();
        excerpts.push_str(&chunk_excerpts);
        full_writes.push_str(&chunk_full);
    }
    (excerpts, full_writes)
}

/// The driver's `detail` of each of `inputs` that is available at its side, read in step with
/// them; a line that does not come, or is not the input's, is `Null` and ends the reading.
struct DetailReader {
    child: Option<std::process::Child>,
    reader: Option<std::io::BufReader<std::process::ChildStdout>>,
    side: &'static str,
}

impl DetailReader {
    fn new(driver: &Path, chunk: &Path, indexes: &[&str], side: &'static str) -> Self {
        let child = (!indexes.is_empty())
            .then(|| {
                Command::new(driver)
                    .arg("detail")
                    .arg(chunk)
                    .args(indexes)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                    .inspect_err(|error| {
                        eprintln!(
                            "writer-gate: warning: the {side} driver's detail of {} did not start: {error}; its writes are missing from changed.jsonl",
                            chunk.display()
                        );
                    })
                    .ok()
            })
            .flatten();
        let mut reader = Self {
            child,
            reader: None,
            side,
        };
        reader.reader = reader
            .child
            .as_mut()
            .and_then(|child| child.stdout.take())
            .map(std::io::BufReader::new);
        reader
    }

    fn next(&mut self, chunk: &Path, id: &str) -> serde_json::Value {
        let Some(reader) = &mut self.reader else {
            return serde_json::Value::Null;
        };
        let mut line = String::new();
        let value = reader
            .read_line(&mut line)
            .ok()
            .and_then(|_| serde_json::from_str::<serde_json::Value>(&line).ok())
            .filter(|value| value["input"] == id);
        value.unwrap_or_else(|| {
            eprintln!(
                "writer-gate: warning: the {} driver's detail of {} stopped at {id}; the writes from there on are missing from changed.jsonl",
                self.side,
                chunk.display()
            );
            self.reader = None;
            serde_json::Value::Null
        })
    }

    fn finish(mut self, chunk: &Path) {
        self.reader = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            match child.wait() {
                Ok(status) if status.success() || status.code().is_none() => {}
                status => eprintln!(
                    "writer-gate: warning: the {} driver's detail of {} failed: {status:?}",
                    self.side,
                    chunk.display()
                ),
            }
        }
    }
}

fn chunk_details(
    comparison: &Comparison,
    chunk: &Path,
    inputs: &[&Changed],
    drivers: [&Path; 2],
    whole: &HashSet<&str>,
) -> Details {
    let index = |input: &Changed| {
        input
            .id
            .rsplit_once(':')
            .expect("an input ID is CHUNK:INDEX")
            .1
            .to_owned()
    };
    let mut readers = [0, 1].map(|side| {
        let indexes: Vec<String> = inputs
            .iter()
            .filter(|input| !input.unavailable[side])
            .map(|input| index(input))
            .collect();
        let indexes: Vec<&str> = indexes.iter().map(String::as_str).collect();
        DetailReader::new(drivers[side], chunk, &indexes, ["base", "head"][side])
    });
    let (mut excerpts, mut full_writes) = (String::new(), String::new());
    for input in inputs {
        let values = [0, 1].map(|side| {
            if input.unavailable[side] {
                serde_json::Value::Null
            } else {
                readers[side].next(chunk, &input.id)
            }
        });
        let (base, head) = (&values[0], &values[1]);
        let mut groups: Vec<Group> = Vec::new();
        for cell in &input.cells {
            let (b, h) = (&base["cells"][cell.index], &head["cells"][cell.index]);
            let (b, h) = (
                written(b, &cell.classes[0], input.unavailable[0]),
                written(h, &cell.classes[1], input.unavailable[1]),
            );
            let missing = [b.is_none(), h.is_none()];
            let (b, h) = (b.unwrap_or_default(), h.unwrap_or_default());
            let (at, base_excerpt, head_excerpt) = excerpt(b, h);
            let key = (cell.verdict, &cell.classes);
            let pair = (base_excerpt.to_owned(), head_excerpt.to_owned());
            match groups.iter_mut().find(|group| group.key == key) {
                Some(group) => {
                    group.cells.push(cell.index);
                    group.excerpts.insert(pair);
                }
                None => groups.push(Group {
                    key,
                    cells: vec![cell.index],
                    first: (at, b.len(), h.len(), pair.0.clone(), pair.1.clone()),
                    missing,
                    excerpts: [pair].into(),
                }),
            }
        }
        let source = base["source"].as_str().or_else(|| head["source"].as_str());
        let groups: Vec<serde_json::Value> = groups
            .iter()
            .map(|group| {
                let (verdict, classes) = group.key;
                let (at, base_bytes, head_bytes, base_excerpt, head_excerpt) = &group.first;
                let [base_missing, head_missing] = group.missing;
                let mut value = serde_json::json!({
                    "cells": comparison.compact(&group.cells),
                    "count": group.cells.len(),
                    "verdict": verdict,
                    "classes": classes,
                    "excerpts": group.excerpts.len(),
                    "at": at,
                    "bytes": [
                        (!base_missing).then_some(base_bytes),
                        (!head_missing).then_some(head_bytes),
                    ],
                    "base": (!base_missing).then_some(base_excerpt),
                    "head": (!head_missing).then_some(head_excerpt),
                });
                if base_missing || head_missing {
                    value["missing"] = serde_json::json!(group.missing);
                }
                value
            })
            .collect();
        let line = serde_json::json!({
            "input": input.id,
            "source": source.filter(|source| source.len() <= SOURCE_LIMIT),
            "source_bytes": source.map(str::len),
            "writes": input.cells.len(),
            "groups": groups,
        });
        writeln!(excerpts, "{line}").expect("writing to a String cannot fail");
        if whole.contains(input.id.as_str()) {
            let cells: Vec<serde_json::Value> = input
                .cells
                .iter()
                .map(|cell| {
                    serde_json::json!({
                        "label": comparison.labels[cell.index],
                        "verdict": cell.verdict,
                        "classes": cell.classes,
                        "base": base["cells"][cell.index],
                        "head": head["cells"][cell.index],
                    })
                })
                .collect();
            let line = serde_json::json!({ "input": input.id, "source": source, "cells": cells });
            writeln!(full_writes, "{line}").expect("writing to a String cannot fail");
        }
    }
    for reader in readers {
        reader.finish(chunk);
    }
    (excerpts, full_writes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comparison() -> Comparison {
        let mut labels = Vec::new();
        for preset in ["a", "b"] {
            for tree in ["parsed", "edited"] {
                for options in ["x", "y", "z"] {
                    labels.push(format!("{preset}/{tree}/{options}"));
                }
            }
        }
        Comparison::new(labels)
    }

    const PASS: &str = "0000000000000001:pass:0000000000000002";

    fn line(cells: &[&str]) -> String {
        cells.join(" ")
    }

    fn cell(index: usize, verdict: &'static str, base: &str, head: &str) -> ChangedCell {
        ChangedCell {
            index,
            verdict,
            classes: [base.to_owned(), head.to_owned()],
        }
    }

    #[test]
    fn compact_labels() {
        let comparison = comparison();
        assert_eq!(comparison.compact(&(0..12).collect::<Vec<_>>()), "*/*/*");
        assert_eq!(comparison.compact(&[0, 1, 3, 4]), "a/*/x,y");
        assert_eq!(comparison.compact(&[0, 6]), "*/parsed/x");
        assert_eq!(comparison.compact(&[0, 1, 2, 9]), "a/parsed/*;b/edited/x");
        assert_eq!(comparison.compact(&[0, 4]), "a/parsed/x;a/edited/y");
    }

    #[test]
    fn excerpts_start_before_the_first_difference() {
        let base = format!("{}1. a\n2. b", "x".repeat(50));
        let head = format!("{}1. a\n1. b", "x".repeat(50));
        let (at, base_excerpt, head_excerpt) = excerpt(&base, &head);
        assert_eq!(at, 55);
        assert_eq!(base_excerpt, &base[15..]);
        assert_eq!(head_excerpt, &head[15..]);
        // Cut at char boundaries, and where one write is a prefix of the other.
        assert_eq!(
            excerpt("\u{e9}\u{e9}", "\u{e9}\u{e8}"),
            (3, "\u{e9}\u{e9}", "\u{e9}\u{e8}")
        );
        assert_eq!(excerpt("ab", "abc"), (2, "ab", "abc"));
    }

    #[test]
    fn verdicts_check_failures_then_refusals_then_html() {
        let cell = |text: &'static str| -> [&'static str; 3] {
            let mut parts = text.splitn(3, ':');
            [(); 3].map(|()| parts.next().unwrap())
        };
        let pass = cell(PASS);
        let other = cell("0000000000000003:pass:0000000000000002");
        let html = cell("0000000000000003:html:0000000000000004");
        let refused = cell("refused-R1:refused:-");
        let refused_other = cell("refused-R2:refused:-");
        let panic = cell("panic:panic:-");
        let read_panic = cell("0000000000000003:panic:-");
        let crashed = ["crashed", "crashed", "-"];
        assert_eq!(verdict(&pass, &other), "same-html");
        assert_eq!(verdict(&pass, &html), "html-changed");
        assert_eq!(verdict(&pass, &refused), "refused");
        assert_eq!(verdict(&refused, &pass), "unrefused");
        assert_eq!(verdict(&refused, &refused_other), "refusal-changed");
        assert_eq!(verdict(&refused, &panic), "panic");
        assert_eq!(verdict(&pass, &read_panic), "panic");
        assert_eq!(verdict(&pass, &crashed), "panic");
        assert_eq!(verdict(&panic, &refused), "fixed");
        assert_eq!(verdict(&crashed, &pass), "fixed");
        assert_eq!(verdict(&panic, &crashed), "panic-changed");
    }

    #[test]
    fn counts() {
        let mut comparison = comparison();
        let same = line(&[PASS; 12]);
        let mut changed = [PASS; 12];
        changed[0] = "0000000000000003:pass:0000000000000002";
        changed[7] = "0000000000000004:html:0000000000000005";
        changed[11] = "refused-R1:refused:-";
        let changed = line(&changed);
        // The same writes, but one reads back as other HTML, and one panics in reading back.
        let mut otherwise = [PASS; 12];
        otherwise[2] = "0000000000000001:pass:0000000000000009";
        otherwise[3] = "0000000000000001:panic:-";
        let otherwise = line(&otherwise);
        let base = format!(
            "c~000:0\t{same}\nc~000:1\t{same}\nc~000:2\t{same}\nc~000:3\tcrashed\nc~000:4\t{same}\n"
        );
        let head = format!(
            "c~000:0\t{same}\nc~000:1\t{changed}\nc~000:2\tpanicked\nc~000:3\t{same}\nc~000:4\t{otherwise}\n"
        );
        comparison.add("c~000", &base, &head).unwrap();
        assert_eq!(comparison.inputs, 5);
        assert_eq!(comparison.changed.len(), 3);
        assert_eq!(comparison.writes_changed, 3 + 12 + 12);
        // The input that panicked at the working tree, and the one that panics in reading back.
        assert_eq!(comparison.new_failures, 2);
        assert_eq!(
            comparison.changed[0].cells,
            [
                cell(0, "same-html", "pass", "pass"),
                cell(7, "html-changed", "pass", "html"),
                cell(11, "refused", "pass", "refused"),
            ]
        );
        assert_eq!(comparison.changed[0].unavailable, [false, false]);
        // A whole input's failure counts as each of its cells.
        assert!(
            comparison.changed[1]
                .cells
                .iter()
                .all(|cell| cell.verdict == "panic" && cell.classes == ["pass", "panicked"])
        );
        assert!(
            comparison.changed[2]
                .cells
                .iter()
                .all(|cell| cell.verdict == "fixed" && cell.classes == ["crashed", "pass"])
        );
        assert_eq!(comparison.changed[2].unavailable, [true, false]);
        assert_eq!(comparison.by_part[0]["a"].inputs, 3);
        assert_eq!(comparison.by_part[0]["b"].writes["panic"], 6);
        assert_eq!(comparison.by_part[1]["edited"].writes["fixed"], 6);
        assert_eq!(
            comparison.classes[&("pass".to_owned(), "html".to_owned())],
            1
        );
        assert_eq!(
            comparison.classes[&("pass".to_owned(), "panicked".to_owned())],
            12
        );
        assert_eq!(comparison.whole[0]["crashed"], 1);
        assert_eq!(comparison.whole[1]["panicked"], 1);
        assert_eq!(comparison.failed_writes, [12, 13]);
        assert_eq!(
            comparison.read_otherwise_inputs[0].cells,
            [
                cell(2, "html-changed", "pass", "pass"),
                cell(3, "panic", "pass", "panic"),
            ]
        );
        assert_eq!(
            comparison.read_otherwise[&("pass".to_owned(), "panic".to_owned())],
            1
        );
        assert_eq!(comparison.by_corpus["c"], (5, 3));
        let list = comparison.list(&comparison.changed);
        assert!(list.starts_with(
            "c~000:1\t3\t2\thtml-changed=1@b/parsed/y refused=1@b/edited/z same-html=1@a/parsed/x\nc~000:2\t12\t12\tpanic=12@*/*/*\n"
        ));
        assert_eq!(
            comparison.list(&comparison.read_otherwise_inputs),
            "c~000:4\t2\t2\thtml-changed=1@a/parsed/z panic=1@a/edited/x\n"
        );
    }

    #[test]
    fn writes_that_detail_did_not_give_are_missing() {
        let cell = serde_json::json!({ "written": { "ok": "a\n" } });
        let refused = serde_json::json!({ "written": { "err": "refused-R1" } });
        assert_eq!(written(&cell, "pass", false), Some("a\n"));
        assert_eq!(written(&refused, "refused", false), Some("refused-R1"));
        assert_eq!(
            written(&serde_json::Value::Null, "crashed", true),
            Some("crashed")
        );
        assert_eq!(written(&serde_json::Value::Null, "pass", false), None);
    }

    #[test]
    fn remove_takes_a_directory_or_a_file() {
        let directory =
            std::env::temp_dir().join(format!("writer-gate-remove-{}", std::process::id()));
        std::fs::create_dir_all(directory.join("tree")).unwrap();
        std::fs::write(directory.join("tree").join("file"), "").unwrap();
        std::fs::write(directory.join("tree.tar"), "").unwrap();
        remove(&directory.join("tree")).unwrap();
        remove(&directory.join("tree.tar")).unwrap();
        remove(&directory.join("absent")).unwrap();
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        std::fs::remove_dir(&directory).unwrap();
    }

    #[test]
    fn malformed_lines_are_errors() {
        let mut comparison = comparison();
        let same = line(&[PASS; 12]);
        assert!(
            comparison
                .add("c~000", &format!("c~000:0\t{same}\n"), "")
                .is_err()
        );
        assert!(
            comparison
                .add(
                    "c~000",
                    &format!("c~000:0\t{same}\n"),
                    &format!("c~000:1\t{same}\n")
                )
                .is_err()
        );
        assert!(
            comparison
                .add(
                    "c~000",
                    &format!("c~000:0\t{same}\n"),
                    &format!("c~000:0\t{PASS}\n")
                )
                .is_err()
        );
    }
}
