# Agent

## Project Context

- [The Tree](context/tree.md), [The Parser](context/parser.md) and [The Writers](context/writer.md) — how each component works, today and planned, and the `design/` requirements and contracts that govern it.
- [Markdown Parser Architecture](context/markdown-architecture.md) — parser, AST renderer, serializer, and test-corpus structure.
- [Round-trip Fuzz Harness](context/roundtrip-fuzz.md) — fixed-seed round-trip corpora, the failure baseline, comparing a branch with main, and the writer gate, `cargo bake test:writer-gate`, which compares the writer's output with a base revision input by input.
- [Normalize and Serialize Contract](context/normalize-serialize.md) — the numbered clauses `normalize`, `to_markdown` and rendering guarantee, how known gaps are tracked, and `tests/contract.rs`.

## Agent Context

Run `cargo bake agent:context:install` to install context and skills from Cargo dependencies, and use `cargo bake agent:context:list` and `cargo bake agent:context:show` to discover guidance. Read the skills that apply to the task.

Before planning or changing behavior, discover and read applicable `design/*.md`. Use `base-design-review` to assess plans and changes, and `base-design-author` when user requirements are introduced, changed, or removed. Review design compliance before opening or updating a pull request.

Use `base-security-audit` when reviewing code for security issues, and record each review in `security/audit-*.md`. Use `base-security-advisory` for vulnerability reports and for findings that may warrant an advisory. Before reporting a security finding, read the relevant `// SECURITY:` comments and `design/*.md`.
