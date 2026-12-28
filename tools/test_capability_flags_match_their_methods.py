#!/usr/bin/env python3
"""Regression tests for capability flag extraction."""

import tempfile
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
impl Platform for Fixture {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities {
            ime: cfg!(all(feature = "native", not(test))),
        }
    }
}
        """
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`ime:" in finding for finding in findings), findings)

    def test_partial_clipboard_and_async_picker_claims_are_detected(self):
        source = """
impl Platform for Fixture {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities { clipboard: true, file_dialog: true }
    }
    fn set_clipboard_text(&self) {}
    fn request_path(&self) {}
}
"""
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`clipboard:" in finding for finding in findings), findings)
        self.assertTrue(any("`file_dialog:" in finding for finding in findings), findings)
        complete = source.replace(
            "\n}\n",
            "\n    fn get_clipboard_text(&self) {}\n    fn take_path_choice(&self) {}\n}\n",
        )
        self.assertEqual(gate.check_backend_text("fixture", "fixture.rs", complete), [])

    def test_inherited_default_trigger_claim_requires_both_methods(self):
        source = "impl Platform for Fixture {\n}\n"
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`typed_widget_trigger:" in finding for finding in findings), findings)
        partial = source.replace("\n}\n", "\n    fn poll_widget_trigger_event(&self) {}\n}\n")
        self.assertTrue(
            any("`typed_widget_trigger:" in finding
                for finding in gate.check_backend_text("fixture", "fixture.rs", partial))
        )
        complete = partial.replace(
            "\n}\n", "\n    fn inject_widget_trigger_event(&self) {}\n}\n"
        )
        self.assertEqual(gate.check_backend_text("fixture", "fixture.rs", complete), [])

    def test_struct_update_checks_inherited_default_trigger_claim(self):
        source = """
impl Platform for Fixture {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities {
            ime: false,
            ..crate::platform::types::default_capabilities_for(self.family())
        }
    }
}
"""
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`typed_widget_trigger:" in finding for finding in findings), findings)
        refused = source.replace("ime: false,", "ime: false, typed_widget_trigger: false,")
        self.assertEqual(gate.check_backend_text("fixture", "fixture.rs", refused), [])
        unknown = source.replace("default_capabilities_for(self.family())", "other_default()")
        with self.assertRaisesRegex(ValueError, "unrecognised capability struct update"):
            gate.check_backend_text("fixture", "fixture.rs", unknown)

    def test_unrelated_types_cannot_satisfy_backend_claim(self):
        source = """
impl Platform for Fixture {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities { ime: true }
    }
}
impl Other {
    fn ime_bridge(&self) {}
}
"""
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`ime:" in finding for finding in findings), findings)

    def test_unrelated_capabilities_cannot_hide_backend_default(self):
        source = """
impl Other {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities { typed_widget_trigger: false }
    }
}
impl Platform for Fixture {
}
"""
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`typed_widget_trigger:" in finding for finding in findings), findings)

    def test_supports_claim_cannot_use_another_types_method(self):
        source = """
impl Platform for Fixture {
    fn supports_surfaces(&self) -> bool { true }
}
impl Other {
    fn mount_surface(&self) {}
}
"""
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "fixture.rs"
            path.write_text(source, encoding="utf-8")
            findings = gate.check_supports_claims("fixture", str(path))
            self.assertTrue(any("mount_surface" in finding for finding in findings), findings)
            path.write_text(
                source.replace(
                    "    fn supports_surfaces(&self) -> bool { true }",
                    "    fn supports_surfaces(&self) -> bool { true }\n"
                    "    fn mount_surface(&self) {}",
                ),
                encoding="utf-8",
            )
            self.assertEqual(gate.check_supports_claims("fixture", str(path)), [])

    def test_nested_function_does_not_replace_backend_capabilities(self):
        source = """
impl Platform for Fixture {
    fn helper(&self) {
        fn capabilities() -> PlatformCapabilities {
            PlatformCapabilities { typed_widget_trigger: false }
        }
    }
}
"""
        findings = gate.check_backend_text("fixture", "fixture.rs", source)
        self.assertTrue(any("`typed_widget_trigger:" in finding for finding in findings), findings)

    def test_capability_literal_cannot_come_from_a_later_function(self):
        source = """
impl Platform for Fixture {
    fn capabilities(&self) -> PlatformCapabilities {
        self.other_capabilities()
    }
    fn other_capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities { typed_widget_trigger: false }
    }
}
"""
        with self.assertRaisesRegex(ValueError, "does not contain a PlatformCapabilities literal"):
            gate.check_backend_text("fixture", "fixture.rs", source)


if __name__ == "__main__":
    unittest.main()
