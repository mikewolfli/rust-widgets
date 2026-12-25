#!/usr/bin/env python3
"""Regression tests for capability flag extraction."""

import unittest
from pathlib import Path

from tools import check_capability_flags_match_their_methods as gate


ROOT = Path(__file__).resolve().parent.parent


class CapabilityFlagsTests(unittest.TestCase):
    def test_extracts_shorthand_blocks_and_nested_cfg(self):
        source = """
        fn capabilities(&self) -> PlatformCapabilities {
            PlatformCapabilities {
                clipboard,
                ime: { if ready { true } else { false } },
                accessibility: cfg!(all(feature = "x", not(test))),
                ..default_capabilities_for(self.family())
            }
        }
        """
        values = gate.capabilities_flag_values(source)
        self.assertEqual(values["clipboard"], "clipboard")
        self.assertIn("if ready", values["ime"])
        self.assertEqual(values["accessibility"], 'cfg!(all(feature = "x", not(test)))')

    def test_real_android_and_linux_flags_are_not_silently_omitted(self):
        android = (ROOT / "src/platform/android/platform_impl.rs").read_text(encoding="utf-8")
        linux = (ROOT / "src/platform/linux/platform_impl.rs").read_text(encoding="utf-8")
        self.assertTrue(
            {"clipboard", "dpi_scaling", "ime", "file_dialog", "system_fonts"}
            <= gate.capabilities_flag_values(android).keys()
        )
        self.assertEqual(set(gate.PROMISED), set(gate.capabilities_flag_values(linux)))

    def test_nested_false_claim_without_bridge_is_detected(self):
        source = """
        fn capabilities(&self) -> PlatformCapabilities {
            PlatformCapabilities {
                ime: cfg!(all(feature = "native", not(test))),
            }
        }
        """
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`ime:" in finding for finding in findings), findings)

    def test_partial_clipboard_and_async_picker_claims_are_detected(self):
        source = """
        fn capabilities(&self) -> PlatformCapabilities {
            PlatformCapabilities { clipboard: true, file_dialog: true }
        }
        fn set_clipboard_text(&self) {}
        fn request_path(&self) {}
        """
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`clipboard:" in finding for finding in findings), findings)
        self.assertTrue(any("`file_dialog:" in finding for finding in findings), findings)
        complete = source + """
        fn get_clipboard_text(&self) {}
        fn take_path_choice(&self) {}
        """
        self.assertEqual(gate.check_backend_text("fixture", "fixture.rs", complete), [])


if __name__ == "__main__":
    unittest.main()
