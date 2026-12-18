"""Write data/bench-attention.json in the current directory: emphasis-dense prose (`light`), `*a* ` repeated (`stara`), and
each without its attention markers (`-plain`), for the Markdown-output comparison."""
import json
from pathlib import Path

# Run from the harness directory, beside the data that prepare.py writes.
D = Path.cwd() / "data"
D.mkdir(exist_ok=True)
light = "Some *emphasis* and **strong** text with `code` and a [link](u).\n\n" * 2000
light_plain = "Some emphasis and strong text with `code` and a [link](u).\n\n" * 2000
(D / "bench-attention.json").write_text(json.dumps([
    {"name": "light", "markdown": light},
    {"name": "light-plain", "markdown": light_plain},
    {"name": "stara", "markdown": "*a* " * 10000},
    {"name": "stara-plain", "markdown": "a " * 10000},
], ensure_ascii=False))
