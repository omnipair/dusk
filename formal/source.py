"""Shared by the checks in this folder: the programs' code without its tests, and the names in the Lean project."""

import hashlib
import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
FUNCTION = re.compile(r"^(\s*)(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:unsafe\s+)?fn\s+(\w+)")
CONSTANT = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const|static)\s+\w+")
DECLARED = re.compile(
    r"\s*(?:@\[[^\]]*\]\s*)?(?:(?:private|protected|noncomputable|partial)\s+)*"
    r"(theorem|lemma|def|structure|inductive|abbrev)\s+([^\s({:\[]+)"
)


class Source:
    """The shipped files of a program. Its unit tests live in a folder of their own."""

    def __init__(self, program):
        self.root = REPO / "programs" / program / "src"
        self.lines = {}
        for path in sorted(self.root.rglob("*.rs")):
            name = path.relative_to(self.root).as_posix()
            if not name.startswith("tests/"):
                self.lines[name] = path.read_text().splitlines()

    def code(self, name, number):
        return self.lines[name][number - 1].split("//")[0]

    def function(self, name, number):
        """First line and name of the function around a line, or `-` for a constant."""
        lines = self.lines[name]
        if CONSTANT.match(lines[number - 1]):
            return 0, "-"
        for index in range(number - 1, -1, -1):
            if found := FUNCTION.match(lines[index]):
                return index + 1, found.group(2)
            if lines[index].startswith("}"):
                break
        return 0, "-"

    def block(self, name, first):
        """Lines up to the closing brace at the indentation of line `first`."""
        lines = self.lines[name]
        indent = re.match(r"\s*", lines[first - 1]).group()
        for index in range(first, len(lines)):
            if lines[index].startswith(indent + "}"):
                return range(first, index + 2)
        sys.exit(f"{name}:{first}: no end found")

    def fingerprint(self, name, first):
        """Hash of a function's code. Comments and layout do not count."""
        text = " ".join(self.code(name, number) for number in self.block(name, first))
        return hashlib.sha256("".join(text.split()).encode()).hexdigest()[:16]


def lean_names():
    """Every declaration of the Lean project, with its kind."""
    names = {}
    for path in (REPO / "formal/lean/Dusk").rglob("*.lean"):
        spaces = []
        for line in path.read_text().splitlines():
            if found := re.match(r"(?:noncomputable\s+)?(namespace|section)\b\s*(\S*)", line):
                spaces.append(found.group(2) if found.group(1) == "namespace" else "")
            elif re.match(r"end\b", line):
                if spaces:
                    spaces.pop()
            elif found := DECLARED.match(line):
                kind, name = found.groups()
                inside = [] if name.startswith("_root_.") else [space for space in spaces if space]
                names[".".join([*inside, name.removeprefix("_root_.")])] = kind
    return names


def lean_theorems():
    return {name for name, kind in lean_names().items() if kind in ("theorem", "lemma")}
