# usage: lines.py [--prs]: lines of src for each revision and stage, excluding the Unicode and constant tables
# (src/util/unicode.rs, src/util/constant.rs) and test modules (*_tests.rs, tests.rs, #[cfg(test)] blocks).
# "all" counts every line; "code" leaves out blank lines and comment lines.
# normalize's share of the document files is estimated from a name-based call graph: functions reachable from
# `normalize` / `is_normalized`, and not from `parse`, the builder or edits. It is approximate.
# `is_normalized` was removed after this study, by the change that tests normalizing by its idempotence, so for a
# later revision only `normalize` is a root; the figures recorded here, of the revisions in REVS, predate that.
import pathlib, re, json, collections

H = pathlib.Path(__file__).resolve().parent.parent
REVS = ["b5b73356", "v0.1.0", "v0.1.4", "v0.2.0", "v0.3.0", "f6a36a4d", "v0.4.0", "v0.5.0", "v0.6.0", "main-93adf610"]
TABLES = {"util/unicode.rs", "util/constant.rs"}


def stage_of(rel):
    if rel.startswith("markdown/"):
        return "write"
    if rel in ("event_html_renderer.rs", "headings.rs", "util/sanitize_uri.rs", "util/encode.rs"):
        return "html"
    if rel.startswith("document") or rel in ("bindings.rs", "node_syntax.rs", "ast.rs"):
        return "document"
    if rel in ("configuration.rs", "lib.rs", "message.rs", "contract.rs") or rel.startswith("configuration/"):
        return "shared"
    return "parse"


def strip_tests(text):
    # Drop #[cfg(test)] items: the attribute and the brace-balanced item after it.
    out, i, lines = [], 0, text.split("\n")
    while i < len(lines):
        if lines[i].strip() == "#[cfg(test)]":
            depth, j, opened = 0, i + 1, False
            while j < len(lines):
                depth += lines[j].count("{") - lines[j].count("}")
                opened |= "{" in lines[j]
                if opened and depth <= 0:
                    break
                if not opened and lines[j].rstrip().endswith(";"):
                    break
                j += 1
            i = j + 1
            continue
        out.append(lines[i])
        i += 1
    return out


def is_code(line):
    s = line.strip()
    return bool(s) and not s.startswith("//")


FN = re.compile(r"^(\s*)(pub(\([a-z]+\))? )?(const )?(unsafe )?fn ([a-zA-Z0-9_]+)")


def functions(lines):
    fns, i = [], 0
    while i < len(lines):
        m = FN.match(lines[i])
        if m and not lines[i].rstrip().endswith(";"):
            ind, name = m.group(1), m.group(6)
            s = i
            while s > 0 and re.match(r"^\s*(//|#\[)", lines[s - 1]):
                s -= 1
            e = i
            while e < len(lines) and lines[e] != ind + "}":
                e += 1
            fns.append((name, s, e))
            i = e + 1
            continue
        i += 1
    return fns


def normalize_share(files):
    # files: rel -> lines, for the document files.
    bodies, sizes = collections.defaultdict(str), collections.Counter()
    for rel, lines in files.items():
        for name, s, e in functions(lines):
            body = "\n".join(lines[s:e + 1])
            bodies[name] += body
            sizes[name] += sum(map(is_code, lines[s:e + 1]))
    names = set(bodies)
    calls = {n: {m for m in re.findall(r"\b([a-z_][a-z0-9_]*)\s*(?:::<[^>]*>)?\(", b) if m in names and m != n} for n, b in bodies.items()}

    def reach(roots):
        seen, todo = set(), [r for r in roots if r in names]
        while todo:
            n = todo.pop()
            if n not in seen:
                seen.add(n)
                todo += calls[n]
        return seen

    # A root that a revision does not define is skipped, as `is_normalized` is after its removal.
    norm = reach(["normalize", "is_normalized"])
    other = reach(["parse", "finish", "consume", "push", "append_child", "set_kind", "detach", "attach", "insert_from",
                   "replace_heading_section", "parse_children", "events", "set_parse_options"])
    only = norm - other
    return sum(sizes[n] for n in only), sum(sizes[n] for n in norm)


import sys
if "--prs" in sys.argv:
    # Code lines per stage of every per-PR export, for attribute.py.
    out = {}
    for line in open(H / "data/fp-all.txt"):
        rev = "c-" + line.strip()
        root = H / "src" / rev / "src"
        code = collections.Counter()
        for p in sorted(root.rglob("*.rs")):
            rel = str(p.relative_to(root))
            if rel in TABLES or rel.endswith("_tests.rs") or rel.endswith("/tests.rs") or rel == "tests.rs":
                continue
            code[stage_of(rel)] += sum(map(is_code, strip_tests(p.read_text())))
        out[rev] = dict(code)
    json.dump(out, open(H / "data/fp-lines.json", "w"), indent=0)
    sys.exit()

result = {}
for rev in REVS:
    root = H / "src" / rev / "src"
    per = collections.Counter()
    code = collections.Counter()
    doc_files = {}
    for p in sorted(root.rglob("*.rs")):
        rel = str(p.relative_to(root))
        if rel in TABLES or rel.endswith("_tests.rs") or rel.endswith("/tests.rs") or rel == "tests.rs":
            continue
        lines = strip_tests(p.read_text())
        st = stage_of(rel)
        per[st] += len(lines)
        code[st] += sum(map(is_code, lines))
        if st == "document":
            doc_files[rel] = lines
    only, reachable = normalize_share(doc_files)
    result[rev] = dict(all=dict(per), code=dict(code), normalize_only_code=only, normalize_reachable_code=reachable,
                       total_all=sum(per.values()), total_code=sum(code.values()),
                       tables=sum(len((root / t).read_text().split("\n")) for t in TABLES if (root / t).exists()))
json.dump(result, open(H / "data/lines.json", "w"), indent=1)
LABEL = {"b5b73356": "10-25", "f6a36a4d": "12-19", "main-93adf610": "main"}
print("| Lines of `src` (code) | " + " | ".join(LABEL.get(r, r) for r in REVS) + " |")
print("| --- |" + " ---: |" * len(REVS))
for st in ["parse", "document", "html", "write", "shared"]:
    print(f"| {st} | " + " | ".join(f"{result[r]['code'].get(st, 0):,}" for r in REVS) + " |")
print("| normalize's call graph, within document (est.) | " + " | ".join(f"{result[r]['normalize_reachable_code']:,}" for r in REVS) + " |")
print("| **total code** | " + " | ".join(f"**{result[r]['total_code']:,}**" for r in REVS) + " |")
print("| total, all lines | " + " | ".join(f"{result[r]['total_all']:,}" for r in REVS) + " |")
print("| tables excluded | " + " | ".join(f"{result[r]['tables']:,}" for r in REVS) + " |")
