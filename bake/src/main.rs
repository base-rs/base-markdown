// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

fn main() -> std::process::ExitCode {
    bake::main()
}

#[path = "bake_generated_tasks/mod.rs"]
mod bake_generated_tasks;

/// Run the timing tests, which assert how time grows with input (`design/linear-time.md`): the
/// tests whose names hold `linear`, under `--cfg linear_time`, which `cargo test` otherwise
/// ignores, one at a time, so that no test running beside one loads the machine it times, and
/// with every feature, so that those of deserialization run too.
#[bake::task(name = "test:linear-time")]
fn linear_time(context: &mut bake::Context) -> bake::Result<String> {
    // Flags already given, such as `-D warnings` in CI, still apply.
    let mut flags = std::env::var("RUSTFLAGS").unwrap_or_default();
    if !flags.is_empty() {
        flags.push(' ');
    }
    flags.push_str("--cfg linear_time");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let arguments = [
        "test",
        "--workspace",
        "--locked",
        "--all-features",
        "--",
        "linear",
        "--test-threads",
        "1",
    ];
    let status = context
        .command(cargo)
        .env("RUSTFLAGS", flags)
        .args(arguments)
        .status()?;
    if status.success() {
        Ok("Timing tests passed".to_owned())
    } else {
        Err(bake::Error::new(format!(
            "cargo {} failed: {status}",
            arguments.join(" ")
        )))
    }
}

/// Run the random sweeps at their full size, as `FULL_SWEEPS=1` asks (`tests/support/sweep.rs`),
/// which `cargo test` runs small so that the suite takes seconds: the round-trip fuzz at 10,000
/// inputs per corpus against its full baseline, the dialect round trip at 20,000 inputs, the
/// incremental parser's 2,000 random documents, the contract's 3,000 samples of each corpus and
/// every variant of each sample of contract clause 1.2. CI runs it in a job of its own, which pull
/// requests and the merge queue require (#201).
///
/// The test binaries to run are not listed, so none can be left out: after building them, each
/// that compiles `tests/support/sweep.rs`, as rustc's dependency file of the binary records,
/// however the module is declared, or a source file that names `FULL_SWEEPS`, runs, every test in
/// it.
#[bake::task(name = "test:fuzz")]
fn fuzz(context: &mut bake::Context) -> bake::Result<String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let package = ["--package", "base-markdown", "--locked", "--all-features"];
    let built = context
        .command(&cargo)
        .args([
            "test",
            "--no-run",
            "--message-format=json-render-diagnostics",
        ])
        .args(package)
        .stderr(std::process::Stdio::inherit())
        .output()?;
    if !built.status.success() {
        return Err(bake::Error::new(format!(
            "cargo test --no-run failed: {}",
            built.status
        )));
    }
    let sweep = std::fs::canonicalize(context.root().join("tests/support/sweep.rs"))?;
    let mut selected = Vec::new();
    for line in String::from_utf8_lossy(&built.stdout).lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let (Some(executable), Some(kind), Some(name)) = (
            message["executable"].as_str(),
            message["target"]["kind"][0].as_str(),
            message["target"]["name"].as_str(),
        ) else {
            continue;
        };
        let dependencies = dependencies(&format!("{executable}.d"))?;
        let sized = dependencies.iter().any(|path| {
            std::fs::canonicalize(path).is_ok_and(|path| path == sweep)
                || std::fs::read_to_string(path).is_ok_and(|text| text.contains("FULL_SWEEPS"))
        });
        if sized {
            selected.push(match kind {
                "lib" => vec!["--lib".to_owned()],
                "test" => vec!["--test".to_owned(), name.to_owned()],
                other => vec![format!("--{other}"), name.to_owned()],
            });
        }
    }
    if selected.is_empty() {
        return Err(bake::Error::new(
            "no test binary compiles tests/support/sweep.rs or names FULL_SWEEPS",
        ));
    }
    let mut arguments: Vec<String> = ["test"]
        .into_iter()
        .chain(package)
        .map(String::from)
        .collect();
    arguments.extend(selected.into_iter().flatten());
    let status = context
        .command(&cargo)
        .env("FULL_SWEEPS", "1")
        .args(&arguments)
        .status()?;
    if status.success() {
        Ok("Full-size sweeps passed".to_owned())
    } else {
        Err(bake::Error::new(format!(
            "FULL_SWEEPS=1 cargo {} failed: {status}",
            arguments.join(" ")
        )))
    }
}

/// The stages that `bench:instructions` counts, as `examples/instructions.rs` runs them.
const STAGES: [&str; 5] = ["events", "parse", "html", "normalize", "markdown"];

/// Count the user-space instructions of each stage on each workload of the performance history
/// (`benches/comparison/workloads.py`) under callgrind, which counts them alike on every machine
/// and in every run, at `--base REV` and at the working tree, built with the same toolchain. Where
/// the geometric mean over the workloads of a stage's growth is more than 1%, it fails, unless the
/// pull request states why: a line of `PULL_REQUEST_BODY`, which CI sets to its description, that
/// starts with `Instructions:` and gives a reason (`design/performance.md`). A base without the
/// driver, `examples/instructions.rs`, is counted with the working tree's.
#[bake::task(name = "bench:instructions")]
fn instructions(context: &mut bake::Context, base: String) -> bake::Result<String> {
    let root = context.root().to_path_buf();
    let work = root.join("target/instructions");
    let workloads = work.join("workloads");
    run(context
        .command("python3")
        .args(["-I", "benches/comparison/workloads.py"])
        .arg(&workloads))?;
    let dialects: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&std::fs::read_to_string(workloads.join("dialects.json"))?)
            .map_err(|error| bake::Error::new(format!("dialects.json: {error}")))?;
    let tree = work.join("base");
    if tree.exists() {
        std::fs::remove_dir_all(&tree)?;
    }
    std::fs::create_dir_all(&tree)?;
    run(context
        .command("sh")
        .args(["-c", "git archive \"$0\" | tar -x -C \"$1\""])
        .arg(&base)
        .arg(&tree))?;
    // A driver that changes counts other code at the base than at the working tree.
    let driver = tree.join("examples/instructions.rs");
    let head_driver = std::fs::read(root.join("examples/instructions.rs"))?;
    let driver_changed = match std::fs::read(&driver) {
        Ok(base_driver) => base_driver != head_driver,
        Err(_) => {
            std::fs::write(&driver, &head_driver)?;
            false
        }
    };
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut counts = Vec::new();
    for (index, tree) in [&tree, &root].into_iter().enumerate() {
        let target = work.join(format!("target-{index}"));
        run(context
            .command(&cargo)
            .current_dir(tree)
            .env("CARGO_TARGET_DIR", &target)
            .args([
                "build",
                "--release",
                "--locked",
                "--example",
                "instructions",
            ]))?;
        let driver = target.join("release/examples/instructions");
        counts.push(count(&driver, &workloads, &dialects)?);
    }
    let mut table =
        format!("| Stage | {base} | Working tree | Change |\n| --- | --- | --- | --- |\n");
    let mut grown = Vec::new();
    for (stage, name) in STAGES.iter().enumerate() {
        let [before, after] = [&counts[0], &counts[1]]
            .map(|counts| counts.iter().map(|workload| workload[stage]).sum::<u64>());
        let logs: f64 = counts[0]
            .iter()
            .zip(&counts[1])
            .map(|(before, after)| (after[stage] as f64 / before[stage] as f64).ln())
            .sum();
        let change = (logs / dialects.len() as f64).exp() - 1.0;
        table.push_str(&format!(
            "| {name} | {before} | {after} | {:+.2}% |\n",
            change * 100.0
        ));
        if change > 0.01 {
            grown.push(*name);
        }
    }
    if driver_changed {
        table.push_str("\nThe driver, `examples/instructions.rs`, differs from the base's, so each counts what its own driver runs.\n");
    }
    eprintln!("{table}");
    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        std::fs::write(
            summary,
            format!(
                "Each stage's instructions, summed over the workloads, and the geometric mean of each workload's change.\n\n{table}"
            ),
        )?;
    }
    let mut why = Vec::new();
    if !grown.is_empty() {
        why.push(format!("{} grew by more than 1%", grown.join(", ")));
    }
    if driver_changed {
        why.push("the driver changed".to_owned());
    }
    if why.is_empty() {
        return Ok("No stage grew by more than 1%".to_owned());
    }
    let why = why.join(", and ");
    match reason(&std::env::var("PULL_REQUEST_BODY").unwrap_or_default()) {
        Some(reason) => Ok(format!("{why}, as the pull request states: {reason}")),
        None => Err(bake::Error::new(format!(
            "{why}; state why in a line of the pull request's description, outside code and comments, that starts with `Instructions:` and gives a reason of three words or more"
        ))),
    }
}

/// The reason that `body`, a pull request's description, gives for a regression: what follows
/// `Instructions:` on a line, outside fenced code and HTML comments, which a template's hidden
/// text is, unless it is under three words, as a placeholder such as `n/a` or `TODO` is.
fn reason(body: &str) -> Option<String> {
    let mut fence: Option<&str> = None;
    let mut comment = false;
    for line in body.lines() {
        if let Some(open) = fence {
            let line = line.trim();
            if line.starts_with(open) && line.trim_end_matches(open).is_empty() {
                fence = None;
            }
            continue;
        }
        // The line's text outside comments, which can span lines.
        let mut visible = String::new();
        let mut rest = line;
        loop {
            let (marker, inside) = if comment {
                ("-->", true)
            } else {
                ("<!--", false)
            };
            let Some(at) = rest.find(marker) else {
                if !inside {
                    visible.push_str(rest);
                }
                break;
            };
            if !inside {
                visible.push_str(&rest[..at]);
            }
            comment = !comment;
            rest = &rest[at + marker.len()..];
        }
        let visible = visible.trim();
        if let Some(marker) = ["```", "~~~"]
            .into_iter()
            .find(|marker| visible.starts_with(*marker))
        {
            fence = Some(marker);
        } else if let Some(reason) = visible.strip_prefix("Instructions:").map(str::trim)
            && reason.split_whitespace().count() >= 3
        {
            return Some(reason.to_owned());
        }
    }
    None
}

/// Each workload's count of each stage's instructions, as `driver` runs it under callgrind, which
/// counts only within the stage's function. The workloads of a stage run at once.
fn count(
    driver: &std::path::Path,
    workloads: &std::path::Path,
    dialects: &std::collections::BTreeMap<String, String>,
) -> bake::Result<Vec<[u64; 5]>> {
    let mut counts = vec![[0; 5]; dialects.len()];
    for (stage, name) in STAGES.iter().enumerate() {
        let mut runs = Vec::new();
        for (workload, dialect) in dialects {
            let run = std::process::Command::new("valgrind")
                .args(["--tool=callgrind", "--callgrind-out-file=/dev/null"])
                .arg(format!("--toggle-collect=*stage_{name}*"))
                .arg(driver)
                .args([name, dialect.as_str()])
                .arg(workloads.join(format!("{workload}.md")))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|error| bake::Error::new(format!("cannot run valgrind: {error}")))?;
            runs.push((workload, run));
        }
        for (index, (workload, run)) in runs.into_iter().enumerate() {
            let output = run.wait_with_output()?;
            let stderr = String::from_utf8_lossy(&output.stderr);
            counts[index][stage] = stderr
                .lines()
                .find_map(|line| line.split_once("Collected : ")?.1.trim().parse().ok())
                .filter(|&count: &u64| output.status.success() && count > 0)
                .ok_or_else(|| {
                    // A count of none is a stage function that the pattern does not find.
                    bake::Error::new(format!(
                        "callgrind of {name} on {workload} failed or counted nothing in `stage_{name}`: {}\n{stderr}",
                        output.status
                    ))
                })?;
        }
    }
    Ok(counts)
}

#[test]
fn a_reason_is_three_words_or_more_outside_code() {
    assert_eq!(
        reason("Text.\r\n\r\n  Instructions: the writer checks more now\r\n").as_deref(),
        Some("the writer checks more now")
    );
    for body in [
        "Instructions: n/a",
        "Instructions: -",
        "Instructions: TODO",
        "Instructions: two words",
        "Instructions:",
        "```\nInstructions: inside a fence of code\n```\n",
        "~~~ text\nInstructions: inside a fence of code\n~~~\n",
        "<!-- Instructions: a template's hidden reason -->\n",
        "<!--\nInstructions: a template's hidden reason\n-->\n",
        "Text <!-- a comment\nInstructions: still in the comment\n--> more text.\n",
    ] {
        assert_eq!(reason(body), None, "{body:?}");
    }
    assert_eq!(
        reason("```\ncode\n```\nInstructions: after the fence ends\n").as_deref(),
        Some("after the fence ends")
    );
    assert_eq!(
        reason("<!-- a note --> Instructions: after the comment ends\n").as_deref(),
        Some("after the comment ends")
    );
}

/// Run `command`, failing unless it succeeds.
fn run(command: &mut std::process::Command) -> bake::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(bake::Error::new(format!("{command:?} failed: {status}")))
    }
}

/// The source files that rustc's dependency file `path` records for its first target, which a
/// build of a binary writes beside it.
fn dependencies(path: &str) -> bake::Result<Vec<std::path::PathBuf>> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| bake::Error::new(format!("cannot read {path}: {error}")))?;
    let line = text.lines().next().unwrap_or_default();
    // `target: dependency dependency …`, where a space in a path is escaped as `\ `.
    let Some((_, list)) = line.split_once(": ") else {
        return Err(bake::Error::new(format!("{path} lists no dependencies")));
    };
    let mut paths = Vec::new();
    let mut current = String::new();
    let mut characters = list.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => current.extend(characters.next()),
            ' ' => paths.extend((!current.is_empty()).then(|| std::mem::take(&mut current).into())),
            _ => current.push(character),
        }
    }
    paths.extend((!current.is_empty()).then(|| current.into()));
    Ok(paths)
}
