"""The tool must parse as Python 3.9, and the generator must have no source of nondeterminism."""
from __future__ import annotations

import ast
import unittest
from pathlib import Path

PKG = Path(__file__).resolve().parent.parent

# File stems, relative to the package. A module a later task has not created yet is skipped.
# Every module under families/ is a generator module, so those are found rather than listed.
GENERATOR_MODULES = ["rng", "pdf", "mbox", "facts", "forms", "filler", "shadow", "mail", "world",
                     "webfacts", "web", "webfiller", "websearch"] + sorted(
    "families/" + p.stem for p in (PKG / "families").glob("*.py"))

BANNED_MODULES = {"random", "time", "uuid", "secrets"}
BANNED_CALLS = {"now", "today", "urandom"}
# Banned only as a bare name: `x.hash()` is some object's own method.
BANNED_BUILTINS = {"hash"}


def nondeterminism(tree: ast.AST) -> list:
    """Return "line N: what" for every banned import or call in the tree."""
    found = []
    for node in ast.walk(tree):
        bad = []
        if isinstance(node, ast.Import):
            bad = ["import " + a.name for a in node.names if a.name.split(".")[0] in BANNED_MODULES]
        elif isinstance(node, ast.ImportFrom) and node.level == 0:
            if (node.module or "").split(".")[0] in BANNED_MODULES:
                bad = ["from " + str(node.module) + " import"]
        elif isinstance(node, ast.Call):
            func = node.func
            if isinstance(func, ast.Attribute) and func.attr in BANNED_CALLS:
                bad = ["." + func.attr + "()"]
            elif isinstance(func, ast.Name) and func.id in BANNED_CALLS | BANNED_BUILTINS:
                bad = [func.id + "()"]
        found.extend("line {}: {}".format(node.lineno, what) for what in bad)
    return found


class SyntaxTest(unittest.TestCase):
    def test_every_module_parses_as_3_9_and_has_the_future_import(self):
        for path in sorted(PKG.rglob("*.py")):
            src = path.read_text(encoding="utf-8")
            ast.parse(src, feature_version=(3, 9))
            if src.strip():
                self.assertIn("from __future__ import annotations", src, path)

    def test_no_directory_has_the_name_of_a_module(self):
        """An `__init__.py` put into it would hide the module."""
        directories = {path.name for path in PKG.iterdir() if path.is_dir()}
        self.assertIn("fixtures", directories)
        self.assertEqual(directories & {path.stem for path in PKG.glob("*.py")}, set())

    def test_the_walker_finds_every_banned_name(self):
        bad = ["import " + name for name in sorted(BANNED_MODULES)] \
            + ["from {} import x".format(name) for name in sorted(BANNED_MODULES)] \
            + ["x.{}()".format(name) for name in sorted(BANNED_CALLS)] \
            + ["{}(x)".format(name) for name in sorted(BANNED_CALLS | BANNED_BUILTINS)]
        for line in bad + ["import os, random", "import time as t", "from random import choice",
                           "a = [hash(b) for b in c]", "datetime.datetime.now().date()"]:
            self.assertEqual(len(nondeterminism(ast.parse("def f():\n    " + line))), 1, line)
        fine = "from .rng import Stream\nimport hashlib\nx.hash()\nrandom = now = 1\ns.choice(random)"
        self.assertEqual(nondeterminism(ast.parse(fine)), [])

    def test_generator_modules_import_no_source_of_nondeterminism(self):
        checked = []
        for name in GENERATOR_MODULES:
            path = PKG / (name + ".py")
            if not path.is_file():
                continue
            checked.append(name)
            tree = ast.parse(path.read_text(encoding="utf-8"))
            self.assertEqual(nondeterminism(tree), [], path)
        # Without this a wrong PKG would skip every module and pass.
        self.assertIn("rng", checked)
        self.assertIn("families/mail", checked)
        self.assertLessEqual({"webfacts", "web", "webfiller", "websearch"}, set(checked))
