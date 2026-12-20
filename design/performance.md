# Performance

## Requirement

Speed is regained by redesigning a hot path to the simplest structure that passes the tests, not by tuning it. The tests are the contract tests, the byte-identity harnesses, the generators and the fuzz corpora; a redesign that passes them all keeps every guarantee. A pull request that consolidates code deletes more than it adds.

- **A gate on instructions (planned).** A CI check counts user-space instructions for a fixed set of workloads, for `EventParser`, `Document::parse`, HTML, `normalize` and `to_markdown`, and fails on a regression of more than about 1%, unless the pull request states why.
- **HTML at least as fast as Inkmark (a target).** Inkmark builds on pulldown-cmark, which also meets the spec, so a gap between them is one of design, not of correctness. Today base-markdown takes 0.54–1.11× Inkmark's time, and misses the target on `mixed-1m` (`design/writer-budget.md`, *Comparison*). Writing Markdown carries the round-trip guarantee of `design/round-trip.md`, which Inkmark does not make, and has its own budget, `design/writer-budget.md`.

## Rationale

Tuning a complex path makes it faster and more complex, and its next change slower to make and to check. A simpler structure is usually faster too, as it does less, and the tests say whether it still does everything it must. Instruction counts, unlike times, do not move with the load of the machine, so a gate can hold them to about 1%.

## Scope

The parser, `Document::parse`, the HTML renderer, `normalize` and the writer, and the workloads of `benches/comparison/`. `design/linear-time.md` states the bounds on how each operation's time grows, which this does not relax.

## Validation

A change to a hot path counts user-space instructions, `perf stat -e instructions:u`, on the workloads of `benches/comparison/`, before and after, in release builds on one machine, and reports them in its pull request, which the gate will do once it runs. A consolidation reports its net production lines, as the studies in `benches/comparison/measurements/` do. The harness of `benches/comparison/` times HTML against Inkmark, as its readme describes, and `design/writer-budget.md` says how the writer is measured.
