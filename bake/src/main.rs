// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

fn main() -> std::process::ExitCode {
    bake::main()
}

#[path = "bake_generated_tasks/mod.rs"]
mod bake_generated_tasks;
mod workloads;
mod writer_gate;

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

/// The stages of the instruction gate, `benchmark:instructions`, as `examples/instructions.rs`
/// runs them.
const STAGES: [&str; 5] = ["events", "parse", "html", "normalize", "markdown"];

/// The presets that the gate runs each workload under, each gated alone: `harness`, its profile
/// in the comparison harness, `cm` or `gfm`, as the performance history measured it, and
/// `default`, `Options::default()`, which most callers use. A workload whose profile is `default`,
/// made for the extensions that only that preset reads, runs under it alone.
const PRESETS: [&str; 2] = ["harness", "default"];

/// Write the instruction gate's workloads (`workloads`) to `output`, with `workloads.json`, which
/// lists its runs: each of `STAGES` on each workload under each of `PRESETS`, in that order, as
/// `examples/instructions.rs` takes them. The gate runs this as its `workloads-command`
/// (`Cargo.toml`), with `output` its own directory.
#[bake::task(name = "bench:workloads")]
fn write_workloads(
    context: &mut bake::Context,
    output: std::path::PathBuf,
) -> bake::Result<String> {
    let output = context.root().join(output);
    let dialects = workloads::write(context.root(), &output)?;
    let mut runs = Vec::new();
    for stage in STAGES {
        for preset in PRESETS {
            for (name, dialect) in &dialects {
                let argument = match preset {
                    "harness" if dialect == "default" => continue,
                    "harness" => dialect.as_str(),
                    _ => "default",
                };
                runs.push(serde_json::json!({
                    "stage": stage,
                    "preset": preset,
                    "workload": name,
                    "arguments": [stage, argument, format!("{{directory}}/{name}.md")],
                }));
            }
        }
    }
    let json = serde_json::to_vec_pretty(&runs)
        .map_err(|error| bake::Error::new(format!("workloads.json: {error}")))?;
    std::fs::write(output.join("workloads.json"), json)?;
    Ok(format!("Wrote {} runs", runs.len()))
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
