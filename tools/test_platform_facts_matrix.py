#!/usr/bin/env python3
"""Regression tests for the Platform facts matrix source extraction."""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path
import subprocess
import sys
from unittest import mock

from tools import generate_platform_facts_matrix as matrix


class PlatformFactsMatrixTests(unittest.TestCase):
    def test_only_platform_impl_counts_and_comment_is_not_macro(self):
        source = """
impl Platform for Fixture {
    fn implemented(&self) {}
    // crate::impl_platform_state_properties!();
}
impl Fixture {
    fn unrelated(&self) {}
}
"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "fixture.rs").write_text(source, encoding="utf-8")
            with mock.patch.object(matrix, "ROOT", root):
                self.assertEqual(matrix.overridden("fixture.rs"), {"implemented"})
                self.assertFalse(matrix.uses_state_macro("fixture.rs"))

    def test_missing_platform_implementation_is_an_error(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "fixture.rs").write_text("impl Fixture {}\n", encoding="utf-8")
            with mock.patch.object(matrix, "ROOT", root):
                with self.assertRaisesRegex(ValueError, "expected exactly one Platform implementation"):
                    matrix.overridden("fixture.rs")

    def test_macro_without_window_state_excludes_window_methods(self):
        full = matrix.macro_methods()
        reduced = matrix.macro_methods("without_window_state")
        self.assertIn("set_window_state", full)
        self.assertNotIn("set_window_state", reduced)
        self.assertIn("set_widget_value", reduced)
        with self.assertRaisesRegex(ValueError, "unrecognised state macro argument"):
            matrix.macro_methods("unknown")

    def test_windows_default_is_not_marked_as_macro(self):
        line = next(
            line for line in matrix.render().splitlines()
            if line.startswith("| `set_widget_value` |")
        )
        self.assertEqual(line.split("|")[2].strip(), "·")

    def test_stale_matrix_fails_check(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "matrix.md"
            output.write_text("stale\n", encoding="utf-8")
            result = subprocess.run(
                [sys.executable, str(matrix.ROOT / "tools/generate_platform_facts_matrix.py"),
                 "--check", "--output", str(output)],
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("is stale", result.stdout)

    def test_new_platform_method_makes_checked_in_matrix_fail(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            types = root / "src/platform/types/traits.rs"
            state_impl = root / "src/platform/state_impl.rs"
            types.parent.mkdir(parents=True)
            types.write_text(
                "pub trait Platform {\n    fn existing(&self);\n}\n",
                encoding="utf-8",
            )
            state_impl.parent.mkdir(parents=True, exist_ok=True)
            state_impl.write_text("", encoding="utf-8")
            for _, relative_path in matrix.BACKENDS:
                implementation = root / relative_path
                implementation.parent.mkdir(parents=True, exist_ok=True)
                implementation.write_text("impl Platform for Fixture {\n}\n", encoding="utf-8")

            output = root / "docs/plans/platform_facts_matrix.md"
            output.parent.mkdir(parents=True)
            with mock.patch.object(matrix, "ROOT", root), \
                    mock.patch.object(matrix, "TYPES", types), \
                    mock.patch.object(matrix, "STATE_IMPL", state_impl), \
                    mock.patch.object(
                        sys, "argv", ["generate_platform_facts_matrix.py", "--check"]
                    ), \
                    contextlib.redirect_stdout(io.StringIO()) as stdout:
                output.write_text(matrix.render(), encoding="utf-8")
                self.assertEqual(matrix.main(), 0)

                types.write_text(
                    "pub trait Platform {\n"
                    "    fn existing(&self);\n"
                    "    fn unclassified_probe(&self);\n"
                    "}\n",
                    encoding="utf-8",
                )
                self.assertIn("| `unclassified_probe` |", matrix.render())
                self.assertEqual(matrix.main(), 1)
                self.assertIn("is stale", stdout.getvalue())


if __name__ == "__main__":
    unittest.main()
