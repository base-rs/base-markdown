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
