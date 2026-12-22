"""Write `tables` to standard output: about 100 KB of five-column GFM tables, 30 of 40 rows, with emphasis, strong,
inline code, links and an escaped `|` in their cells, the workload of the writer's allocation map, where most of a
write's allocations were the attention planning of its cells."""
import sys

parts = []
for table in range(30):
    parts.append(f"## Table {table}\n\n| Name | Kind | Value | Link | Notes |\n| :--- | :---: | ---: | --- | --- |\n")
    for row in range(40):
        parts.append(
            f"| item {row} | *kind* {row % 7} | `{31 * row}` | [ref](https://example.com/{table}/{row}) "
            f"| a \\| b **c** {row} |\n"
        )
    parts.append("\n")
sys.stdout.write("".join(parts))
