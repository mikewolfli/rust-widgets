#!/usr/bin/env python3
"""Exercise cross-gate preflight and partial coverage without cross toolchains."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

from tools import generate_platform_capability_matrix


ROOT = Path(__file__).resolve().parent.parent
GATES = {
    "check_android_cross.sh": "aarch64-linux-android",
    "check_ios_cross.sh": "aarch64-apple-ios",
    "check_macos_cross.sh": "x86_64-apple-darwin",
    "check_bsd_cross.sh": "x86_64-unknown-freebsd",
    "check_macos_backends_clippy.sh": "aarch64-apple-darwin",
    "check_linux_gtk_check.sh": "x86_64-unknown-linux-gnu",
}


class CrossGatePreflightTests(unittest.TestCase):
    def test_macos_canvas_requires_executed_tests_and_probe_markers(self):
        test_pass = "test result: ok. 3 passed; 0 failed; 0 ignored"
        probe_pass = "macos_canvas_lifecycle_probe: PASS cycles=2000 reuse_cycles=200"
        cocoa_pass = f"macos_canvas_lifecycle_probe: backend=cocoa\n{probe_pass}"
        objc2_pass = f"macos_canvas_lifecycle_probe: backend=macos-objc2-preview\n{probe_pass}"
        cocoa_accessibility = "macos_accessibility_probe: PASS backend=cocoa"
        objc2_accessibility = "macos_accessibility_probe: PASS backend=macos-objc2-preview"
        cases = (
            (test_pass, cocoa_pass, objc2_pass, cocoa_accessibility, objc2_accessibility, 0, 5),
            ("test result: ok. 0 passed; 0 failed; 0 ignored", cocoa_pass, objc2_pass,
             cocoa_accessibility, objc2_accessibility, 1, 1),
            ("test result: ok. 0 passed; 0 failed; 3 ignored", cocoa_pass, objc2_pass,
             cocoa_accessibility, objc2_accessibility, 1, 1),
            (test_pass, "probe produced no result", objc2_pass,
             cocoa_accessibility, objc2_accessibility, 1, 2),
            (test_pass, cocoa_pass, "probe produced no result",
             cocoa_accessibility, objc2_accessibility, 1, 3),
            (test_pass, cocoa_pass, cocoa_pass, cocoa_accessibility, objc2_accessibility, 1, 3),
            (test_pass, cocoa_pass, objc2_pass, "probe produced no result", objc2_accessibility, 1, 4),
            (test_pass, cocoa_pass, objc2_pass, cocoa_accessibility, "probe produced no result", 1, 5),
            (test_pass, cocoa_pass, objc2_pass, cocoa_accessibility + "-wrong", objc2_accessibility, 1, 4),
            (test_pass, cocoa_pass, objc2_pass, cocoa_accessibility, objc2_accessibility + "-wrong", 1, 5),
        )
        for bitmap, cocoa, objc2, cocoa_a11y, objc2_a11y, expected, calls in cases:
            with self.subTest(bitmap=bitmap, cocoa=cocoa, objc2=objc2, cocoa_a11y=cocoa_a11y,
                              objc2_a11y=objc2_a11y):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("check_macos_canvas_lifecycle.sh", "lib_timeout.sh", "lib_test_probe.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    uname = root / "uname"
                    uname.write_text("#!/bin/sh\necho Darwin\n", encoding="utf-8")
                    uname.chmod(0o755)
                    cargo = root / "cargo"
                    cargo.write_text(
                        '#!/bin/sh\nprintf "%s\\n" "$*" >> "$MOCK_CALLS"\n'
                        'case "$*" in\n'
                        '  test*) printf "%s\\n" "$MOCK_BITMAP" ;;\n'
                        '  *desktop,macos*macos_accessibility_probe*) printf "%s\\n" "$MOCK_OBJC2_A11Y" ;;\n'
                        '  *macos_accessibility_probe*) printf "%s\\n" "$MOCK_COCOA_A11Y" ;;\n'
                        '  *desktop,macos*) printf "%s\\n" "$MOCK_OBJC2" ;;\n'
                        '  *) printf "%s\\n" "$MOCK_COCOA" ;;\n'
                        'esac\n',
                        encoding="utf-8",
                    )
                    cargo.chmod(0o755)
                    log = root / "calls"
                    env = os.environ.copy()
                    env.update(
                        PATH=f"{root}{os.pathsep}{env['PATH']}",
                        CARGO=str(cargo),
                        MOCK_CALLS=str(log),
                        MOCK_BITMAP=bitmap,
                        MOCK_COCOA=cocoa,
                        MOCK_OBJC2=objc2,
                        MOCK_COCOA_A11Y=cocoa_a11y,
                        MOCK_OBJC2_A11Y=objc2_a11y,
                    )
                    result = subprocess.run(
                        ["bash", str(tools / "check_macos_canvas_lifecycle.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertEqual(len(log.read_text(encoding="utf-8").splitlines()), calls)
                    if expected:
                        self.assertIn("required marker", result.stdout)
                        self.assertNotIn("check_macos_canvas_lifecycle: OK", result.stdout)

    def test_wayland_compositor_requires_live_and_negative_test_evidence(self):
        success = "test result: ok. 1 passed; 0 failed; 0 ignored"
        live = "bound live compositor: wl_compositor=yes xdg_wm_base=yes"
        suite = "test platform::wayland::tests::native_session_stays_empty_without_compositor ... ok"
        positive = f"{live}\n{success}"
        cases = (
            (suite, positive, success, 0, 0, 0, "Wayland live compositor binding"),
            ("running 0 tests", positive, success, 0, 0, 1, "required marker"),
            (suite, "running 0 tests", success, 0, 0, 1, "required marker"),
            (suite, live, success, 0, 0, 1, "required marker"),
            (suite, positive, "running 0 tests", 0, 0, 1, "required marker"),
            (suite, positive, "test result: ok. 0 passed; 0 failed; 1 ignored", 0, 0, 1, "required marker"),
            (suite, positive, success, 42, 0, 42, live),
            (suite, positive, success, 0, 124, 124, success),
        )
        for suite_output, live_output, negative, positive_status, negative_status, expected, message in cases:
            with self.subTest(suite=suite_output, positive=live_output, negative=negative, expected=expected):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in (
                        "run_wayland_compositor_tests.sh", "lib_timeout.sh",
                        "lib_python.sh", "lib_test_probe.sh",
                    ):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    weston = root / "weston"
                    weston.write_text(
                        f"#!{sys.executable}\n"
                        "import os, socket, sys, time\n"
                        "if '--version' in sys.argv:\n"
                        "    print('mock weston')\n"
                        "    sys.exit(0)\n"
                        "name = next(arg.split('=', 1)[1] for arg in sys.argv if arg.startswith('--socket='))\n"
                        "server = socket.socket(socket.AF_UNIX)\n"
                        "server.bind(os.path.join(os.environ['XDG_RUNTIME_DIR'], name))\n"
                        "while True:\n"
                        "    time.sleep(60)\n",
                        encoding="utf-8",
                    )
                    weston.chmod(0o755)
                    cargo = root / "cargo"
                    cargo.write_text(
                        '#!/bin/sh\nprintf "%s\\n" "$*" >> "$MOCK_CALLS"\ncase "$*" in\n'
                        '  *native_session_stays_empty_without_compositor*) '
                        'printf "%s\\n" "$MOCK_NEGATIVE"; exit "$MOCK_NEGATIVE_STATUS" ;;\n'
                        '  *native_session_binds_live_compositor*) '
                        'printf "%s\\n" "$MOCK_POSITIVE"; exit "$MOCK_POSITIVE_STATUS" ;;\n'
                        '  *) printf "%s\\n" "$MOCK_SUITE" ;;\n'
                        'esac\n',
                        encoding="utf-8",
                    )
                    cargo.chmod(0o755)
                    env = os.environ.copy()
                    env.pop("RW_WL_COPY", None)
                    env.update(
                        HOME=str(root),
                        PATH=f"{root}{os.pathsep}{env['PATH']}",
                        WESTON_MODE="system",
                        WESTON_BIN=str(weston),
                        WESTON_RUNTIME_DIR=str(root),
                        MOCK_CALLS=str(root / "calls"),
                        MOCK_SUITE=suite_output,
                        MOCK_POSITIVE=live_output,
                        MOCK_NEGATIVE=negative,
                        MOCK_POSITIVE_STATUS=str(positive_status),
                        MOCK_NEGATIVE_STATUS=str(negative_status),
                    )
                    result = subprocess.run(
                        ["bash", str(tools / "run_wayland_compositor_tests.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertIn(message, result.stdout)
                    if expected == 0:
                        self.assertIn("partial-skip: external clipboard probe", result.stdout)
                        calls = (root / "calls").read_text(encoding="utf-8").splitlines()
                        self.assertEqual(len(calls), 3)
                        self.assertIn("--exact --ignored", calls[1])
                    self.assertEqual(list(root.glob("xdg-weston-*")), [])

    def test_wayland_clipboard_requires_a_passed_test(self):
        success = "test result: ok. 1 passed; 0 failed; 0 ignored"
        for output, status, display, backend, expected in (
            (success, 0, ":fixture", "x11", 0),
            (success, 0, "", "headless", 0),
            (success, 0, "", "", 2),
            (success, 0, "", "x11", 2),
            ("running 0 tests", 0, ":fixture", "x11", 1),
            ("test result: ok. 0 passed; 0 failed; 1 ignored", 0, ":fixture", "x11", 1),
            (success, 124, ":fixture", "x11", 124),
        ):
            with self.subTest(output=output, status=status, display=display, backend=backend):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("run_wayland_clipboard_paste.sh", "lib_timeout.sh", "lib_test_probe.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    for name, script in {
                        "cage": '#!/bin/sh\nshift\nexec "$@"\n',
                        "wl-copy": "#!/bin/sh\nexit 0\n",
                        "cargo": '#!/bin/sh\nprintf "%s\\n" "$MOCK_OUTPUT"\nexit "$MOCK_STATUS"\n',
                    }.items():
                        path = root / name
                        path.write_text(script, encoding="utf-8")
                        path.chmod(0o755)
                    env = os.environ.copy()
                    env.pop("WLR_BACKENDS", None)
                    env.pop("DISPLAY", None)
                    env.update(
                        PATH=f"{root}{os.pathsep}{env['PATH']}",
                        CAGE_BIN=str(root / "cage"),
                        WL_COPY=str(root / "wl-copy"),
                        MOCK_OUTPUT=output,
                        MOCK_STATUS=str(status),
                    )
                    if display:
                        env["DISPLAY"] = display
                    if backend:
                        env["WLR_BACKENDS"] = backend
                    result = subprocess.run(
                        ["bash", str(tools / "run_wayland_clipboard_paste.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    if status == 0 and expected == 1:
                        self.assertIn("required marker", result.stdout)
                    if expected == 0 and not display:
                        self.assertIn("backend=headless", result.stdout)

    def test_capability_matrix_does_not_claim_runtime_from_route_markers(self):
        matrix = generate_platform_capability_matrix.generate_matrix()
        self.assertIn("not evidence of native or device execution", matrix)
        self.assertNotIn("Everything else marked ✅ has been exercised", matrix)
        self.assertNotIn("No ✅ cell is currently compile-verified only", matrix)
        self.assertNotIn("Custom-painted implementation (**fully functional**)", matrix)

    def run_gate(
        self, gate, targets="", probe_status=0, cargo_status=0, pkg_status=0, arguments=()
    ):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name, contents in {
                "rustup": (
                    '#!/bin/sh\n'
                    'if [ -f "$MOCK_PROBE_MARKER" ]; then exit 89; fi\n'
                    ': > "$MOCK_PROBE_MARKER"\n'
                    'if [ "$MOCK_PROBE_STATUS" -ne 0 ]; then exit "$MOCK_PROBE_STATUS"; fi\n'
                    'printf "%s\\n" "$MOCK_TARGETS"\n'
                ),
                "rustc": '#!/bin/sh\nprintf "host: x86_64-unknown-linux-gnu\\n"\n',
                "cargo": (
                    '#!/bin/sh\n'
                    'printf "%s\\n" "$*" >> "$MOCK_CARGO_LOG"\n'
                    'exit "$MOCK_CARGO_STATUS"\n'
                ),
                "pkg-config": '#!/bin/sh\nexit "$MOCK_PKG_STATUS"\n',
            }.items():
                path = root / name
                path.write_text(contents, encoding="utf-8")
                path.chmod(0o755)
            log = root / "cargo.log"
            env = os.environ.copy()
            env.update(
                PATH=f"{root}{os.pathsep}{env['PATH']}",
                CARGO=str(root / "cargo"),
                RW_GATE_NO_CACHE="1",
                RW_CACHE_DIR=str(root / "cache"),
                MACOS_CLIPPY_TARGET="aarch64-apple-darwin",
                OHOS_SDK_NATIVE=str(root / "absent-ohos-sdk"),
                MOCK_TARGETS=targets,
                MOCK_PROBE_STATUS=str(probe_status),
                MOCK_PROBE_MARKER=str(root / "probe-called"),
                MOCK_CARGO_STATUS=str(cargo_status),
                MOCK_CARGO_LOG=str(log),
                MOCK_PKG_STATUS=str(pkg_status),
            )
            result = subprocess.run(
                ["bash", str(ROOT / "tools" / gate), *arguments],
                cwd=ROOT,
                env=env,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                timeout=180,
                check=False,
            )
            calls = log.read_text(encoding="utf-8").splitlines() if log.exists() else []
            return result.returncode, result.stdout, calls

    def test_missing_targets_are_host_limited_not_pass(self):
        for gate in GATES:
            with self.subTest(gate=gate):
                status, output, calls = self.run_gate(gate)
                self.assertEqual(status, 2, output)
                self.assertIn("unsupported host", output)
                self.assertIn("rustup target add", output)
                self.assertEqual(calls, [])

    def test_partial_matrix_runs_installed_target_and_reports_skip(self):
        for gate, target in GATES.items():
            if gate in ("check_macos_backends_clippy.sh", "check_linux_gtk_check.sh"):
                continue
            with self.subTest(gate=gate):
                status, output, calls = self.run_gate(gate, targets=target)
                self.assertEqual(status, 0, output)
                self.assertIn(f"PASS(cross) {target}", output)
                self.assertIn("partial-skip:", output)
                self.assertEqual(len(calls), 1, output)
                self.assertIn(f"--target {target}", calls[0])

    def test_complete_matrix_reports_each_target(self):
        targets = "aarch64-apple-ios\naarch64-apple-ios-sim"
        status, output, calls = self.run_gate("check_ios_cross.sh", targets=targets)
        self.assertEqual(status, 0, output)
        self.assertEqual(len(calls), 2, output)
        for target in targets.splitlines():
            self.assertIn(f"PASS(cross) {target}", output)
        self.assertNotIn("partial-skip:", output)

    def test_bsd_missing_gtk_is_host_limited(self):
        status, output, calls = self.run_gate("check_bsd_cross.sh", pkg_status=1)
        self.assertEqual(status, 2, output)
        self.assertIn("unsupported host", output)
        self.assertIn("libgtk-3-dev", output)
        self.assertEqual(calls, [])

    def test_linux_gtk_preflight_distinguishes_missing_failure_and_timeout(self):
        target = "x86_64-unknown-linux-gnu"
        for pkg_status, expected, message in (
            (1, 2, "unsupported host"),
            (42, 1, "FAIL: pkg-config GTK probe"),
            (124, 124, "TIMEOUT: querying GTK"),
        ):
            with self.subTest(pkg_status=pkg_status):
                status, output, calls = self.run_gate(
                    "check_linux_gtk_check.sh", targets=target, pkg_status=pkg_status
                )
                self.assertEqual(status, expected, output)
                self.assertIn(message, output)
                self.assertEqual(calls, [])

    def test_platform_scanners_preserve_failure_and_timeout(self):
        for gate in ("check_platform_create_coverage.sh", "check_platform_impl_matrix.sh"):
            for scan_status, expected, message in (
                (0, 0, "✅"),
                (42, 1, "FAIL"),
                (124, 124, "TIMEOUT"),
            ):
                with self.subTest(gate=gate, scan_status=scan_status):
                    with tempfile.TemporaryDirectory() as directory:
                        root = Path(directory)
                        tools = root / "tools"
                        tools.mkdir()
                        for name in (gate, "lib_timeout.sh", "lib_python.sh"):
                            shutil.copyfile(ROOT / "tools" / name, tools / name)
                        (tools / "audit_platform_create_coverage.py").write_text("", encoding="utf-8")
                        python = root / "python3"
                        python.write_text(
                            '#!/bin/sh\n'
                            'if [ "$1" = "-c" ]; then echo 3; exit 0; fi\n'
                            'exit "$MOCK_SCAN_STATUS"\n',
                            encoding="utf-8",
                        )
                        python.chmod(0o755)
                        env = os.environ.copy()
                        env.update(
                            PATH=f"{root}{os.pathsep}{env['PATH']}",
                            MOCK_SCAN_STATUS=str(scan_status),
                        )
                        result = subprocess.run(
                            ["bash", str(tools / gate)],
                            cwd=root,
                            env=env,
                            text=True,
                            stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT,
                            timeout=30,
                            check=False,
                        )
                        self.assertEqual(result.returncode, expected, result.stdout)
                        self.assertIn(message, result.stdout)

    def test_android_avd_query_distinguishes_empty_failure_and_timeout(self):
        cases = (
            (0, "", 2, "no AVD installed"),
            (42, "", 1, "FAIL: Android AVD query exited 42"),
            (124, "", 124, "TIMEOUT: querying Android AVDs"),
            (0, "test_avd", 0, "selected AVD test_avd"),
        )
        for probe_status, listing, expected, message in cases:
            with self.subTest(probe_status=probe_status, listing=listing):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("check_android_runtime.sh", "lib_timeout.sh", "lib_adb.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    (tools / "run_android_testapp.sh").write_text(
                        '#!/bin/sh\nprintf "runner AVD=%s ABI=%s\\n" "$ANDROID_AVD" "$ANDROID_ABI"\n',
                        encoding="utf-8",
                    )
                    sdk = root / "sdk"
                    for name, script in {
                        "platform-tools/adb": '#!/bin/sh\nprintf "List of devices attached\\n\\n"\n',
                        "emulator/emulator": (
                            '#!/bin/sh\nprintf "%s\\n" "$MOCK_AVDS"\n'
                            'exit "$MOCK_AVD_STATUS"\n'
                        ),
                    }.items():
                        path = sdk / name
                        path.parent.mkdir(parents=True, exist_ok=True)
                        path.write_text(script, encoding="utf-8")
                        path.chmod(0o755)
                    uname = root / "uname"
                    uname.write_text("#!/bin/sh\necho x86_64\n", encoding="utf-8")
                    uname.chmod(0o755)
                    config = root / ".android/avd/test_avd.avd/config.ini"
                    config.parent.mkdir(parents=True)
                    config.write_text("abi.type=x86_64\n", encoding="utf-8")
                    env = os.environ.copy()
                    for name in ("ANDROID_AVD", "ANDROID_SERIAL", "ANDROID_ABI"):
                        env.pop(name, None)
                    env.update(
                        HOME=str(root),
                        PATH=f"{root}{os.pathsep}{env['PATH']}",
                        ANDROID_SDK_ROOT=str(sdk),
                        MOCK_AVDS=listing,
                        MOCK_AVD_STATUS=str(probe_status),
                    )
                    result = subprocess.run(
                        ["bash", str(tools / "check_android_runtime.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertIn(message, result.stdout)
                    if expected == 0:
                        self.assertIn("runner AVD=test_avd ABI=x86_64", result.stdout)
                    else:
                        self.assertNotIn("runner AVD=", result.stdout)

    def test_android_runtime_selects_attached_device_before_requiring_emulator(self):
        cases = (
            (0, "List of devices attached\nphone device\n", 0, "runner serial=phone"),
            (0, "List of devices attached\nphone unauthorized\n", 2, "no emulator binary"),
            (0, "List of devices attached\none device\ntwo device\n", 1, "multiple devices"),
            (0, "unexpected format\n", 1, "unrecognized adb devices output"),
            (42, "", 1, "FAIL: adb device query exited 42"),
            (124, "", 124, "TIMEOUT: adb device query"),
        )
        for probe_status, listing, expected, message in cases:
            with self.subTest(probe_status=probe_status, listing=listing):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("check_android_runtime.sh", "lib_timeout.sh", "lib_adb.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    (tools / "run_android_testapp.sh").write_text(
                        '#!/bin/sh\nprintf "runner serial=%s\\n" "$ANDROID_SERIAL"\n',
                        encoding="utf-8",
                    )
                    adb = root / "sdk/platform-tools/adb"
                    adb.parent.mkdir(parents=True)
                    adb.write_text(
                        '#!/bin/sh\nprintf "%s" "$MOCK_DEVICES"\nexit "$MOCK_ADB_STATUS"\n',
                        encoding="utf-8",
                    )
                    adb.chmod(0o755)
                    env = os.environ.copy()
                    for name in ("ANDROID_AVD", "ANDROID_SERIAL", "ANDROID_ABI"):
                        env.pop(name, None)
                    env.update(
                        HOME=str(root),
                        ANDROID_SDK_ROOT=str(root / "sdk"),
                        MOCK_DEVICES=listing,
                        MOCK_ADB_STATUS=str(probe_status),
                    )
                    result = subprocess.run(
                        ["bash", str(tools / "check_android_runtime.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertIn(message, result.stdout)
                    if expected != 0:
                        self.assertNotIn("runner serial=", result.stdout)

    def test_toolchain_probe_failure_is_not_host_limited(self):
        for gate in GATES:
            with self.subTest(gate=gate):
                status, output, calls = self.run_gate(gate, probe_status=42)
                self.assertEqual(status, 1, output)
                self.assertIn("FAIL: cannot query installed Rust targets", output)
                self.assertNotIn("unsupported host", output)
                self.assertEqual(calls, [])

    def test_build_failure_is_not_a_skip(self):
        for gate, target in GATES.items():
            with self.subTest(gate=gate):
                status, output, calls = self.run_gate(
                    gate, targets=target, cargo_status=42
                )
                self.assertNotEqual(status, 0, output)
                expected = "failed" if gate in ("check_macos_backends_clippy.sh", "check_linux_gtk_check.sh") else "FAIL"
                self.assertIn(expected, output)
                self.assertNotIn("unsupported host", output)
                self.assertTrue(calls, output)

    def test_timeout_remains_distinct_from_failure_and_skip(self):
        for gate, target in GATES.items():
            with self.subTest(gate=gate):
                status, output, calls = self.run_gate(gate, probe_status=124)
                self.assertEqual(status, 124, output)
                self.assertIn("TIMEOUT", output)
                self.assertEqual(calls, [])
                status, output, calls = self.run_gate(
                    gate, targets=target, cargo_status=124
                )
                self.assertEqual(status, 124, output)
                self.assertIn("TIMEOUT", output)
                self.assertNotIn("unsupported host", output)
                self.assertTrue(calls, output)

    def test_profile_matrix_probes_once_and_runs_all_host_cells(self):
        target = "x86_64-unknown-linux-gnu"
        status, output, calls = self.run_gate(
            "check_profile_target_matrix.sh", targets=target, arguments=("--host-only",)
        )
        self.assertEqual(status, 0, output)
        self.assertEqual(len(calls), 6, output)
        self.assertEqual(output.count("(host check)"), 6, output)
        self.assertNotIn("PASS(cross)", output)
        self.assertIn("matrix: ran 6 cell(s), skipped 0", output)

    def test_profile_matrix_does_not_hide_probe_or_build_errors(self):
        gate = "check_profile_target_matrix.sh"
        cases = ((42, 0, 1), (124, 0, 124), (0, 42, 1), (0, 124, 124))
        for probe_status, cargo_status, expected in cases:
            with self.subTest(probe_status=probe_status, cargo_status=cargo_status):
                status, output, _ = self.run_gate(
                    gate,
                    targets="x86_64-unknown-linux-gnu",
                    probe_status=probe_status,
                    cargo_status=cargo_status,
                    arguments=("--host-only",),
                )
                self.assertEqual(status, expected, output)
                self.assertNotIn("unsupported host", output)

    def test_profile_matrix_checks_harmony_feature_on_android_and_wasm(self):
        targets = "\n".join(
            ("x86_64-unknown-linux-gnu", "x86_64-linux-android", "wasm32-unknown-unknown")
        )
        status, output, calls = self.run_gate("check_profile_target_matrix.sh", targets=targets)
        self.assertEqual(status, 0, output)
        for label, target, features in (
            ("harmony-preview@android", "x86_64-linux-android", "android,harmony"),
            ("harmony-preview@wasm", "wasm32-unknown-unknown", "wasm,harmony"),
        ):
            self.assertIn(f"PASS(cross) {label}", output)
            self.assertTrue(
                any(f"--target {target}" in call and f"--features {features}" in call for call in calls),
                output,
            )

    def test_harmony_target_probe_distinguishes_missing_failure_and_timeout(self):
        gate = "check_harmony_cross.sh"
        for probe_status, expected in ((0, 2), (42, 1), (124, 124)):
            with self.subTest(probe_status=probe_status):
                status, output, calls = self.run_gate(gate, probe_status=probe_status)
                self.assertEqual(status, expected, output)
                self.assertEqual(calls, [])
                if probe_status == 0:
                    self.assertIn("unsupported host", output)
                elif probe_status == 124:
                    self.assertIn("TIMEOUT", output)
                else:
                    self.assertIn("FAIL: cannot query installed Rust targets", output)

    def test_harmony_probes_and_partial_coverage(self):
        cases = (
            (0, 0, 0, 0, "partial-skip: armv7-unknown-linux-ohos"),
            (42, 0, 0, 1, "FAIL: cargo-ohos version probe"),
            (124, 0, 0, 124, "TIMEOUT: cargo-ohos"),
            (0, 42, 0, 1, "FAIL: rustc cannot describe"),
            (0, 124, 0, 124, "TIMEOUT: rustc target probe"),
            (0, 0, 42, 1, "FAIL aarch64-unknown-linux-ohos: cannot inspect bridge"),
            (0, 0, 124, 124, "TIMEOUT: inspecting"),
        )
        for version_status, cfg_status, readelf_status, expected, message in cases:
            with self.subTest(message=message):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("check_harmony_cross.sh", "lib_timeout.sh", "lib_cargo_cache.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    binary = root / "bin"
                    binary.mkdir()
                    sdk_bin = root / "sdk" / "llvm" / "bin"
                    sdk_bin.mkdir(parents=True)
                    for path, script in {
                        binary / "rustup": (
                            '#!/bin/sh\nprintf "aarch64-unknown-linux-ohos\\n"\n'
                        ),
                        binary / "rustc": (
                            '#!/bin/sh\n'
                            'if [ "$MOCK_CFG_STATUS" -ne 0 ]; then exit "$MOCK_CFG_STATUS"; fi\n'
                            'printf \'target_env="ohos"\\ntarget_os="linux"\\n\'\n'
                        ),
                        binary / "cargo-ohos": '#!/bin/sh\nexit 0\n',
                        binary / "cargo": (
                            '#!/bin/sh\n'
                            'printf "%s\\n" "$*" >> "$MOCK_CARGO_LOG"\n'
                            'if [ "$2" = "--version" ]; then exit "$MOCK_VERSION_STATUS"; fi\n'
                            'if [ "$2" = "build" ]; then\n'
                            '  mkdir -p target/aarch64-unknown-linux-ohos/debug\n'
                            '  : > target/aarch64-unknown-linux-ohos/debug/librust_widgets.so\n'
                            'fi\n'
                        ),
                        sdk_bin / "llvm-readelf": (
                            '#!/bin/sh\n'
                            'if [ "$MOCK_READELF_STATUS" -ne 0 ]; then exit "$MOCK_READELF_STATUS"; fi\n'
                            'case "$1" in\n'
                            '  -d) echo libace_ndk.z.so ;;\n'
                            '  -sW) printf "OH_NativeXComponent_foo\\nGLOBAL rw_harmony_bind_xcomponent\\n" ;;\n'
                            '  -h) echo "Machine: AArch64" ;;\n'
                            'esac\n'
                        ),
                    }.items():
                        path.write_text(script, encoding="utf-8")
                        path.chmod(0o755)
                    log = root / "cargo.log"
                    env = os.environ.copy()
                    env.update(
                        PATH=f"{binary}{os.pathsep}{env['PATH']}",
                        HOME=str(root),
                        CARGO=str(binary / "cargo"),
                        OHOS_SDK_NATIVE=str(root / "sdk"),
                        RW_GATE_NO_CACHE="1",
                        RW_CACHE_DIR=str(root / "cache"),
                        MOCK_CARGO_LOG=str(log),
                        MOCK_VERSION_STATUS=str(version_status),
                        MOCK_CFG_STATUS=str(cfg_status),
                        MOCK_READELF_STATUS=str(readelf_status),
                    )
                    result = subprocess.run(
                        ["bash", str(tools / "check_harmony_cross.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertIn(message, result.stdout)
                    if expected == 0:
                        calls = log.read_text(encoding="utf-8").splitlines()
                        self.assertEqual(sum(call.startswith("ohos build ") for call in calls), 2)
                        self.assertIn("partial-skip: SDK has no", result.stdout)
                        self.assertNotIn("All HarmonyOS cross-target checks passed", result.stdout)

    def test_gate_runner_does_not_mask_failure_with_skip_text(self):
        cases = (
            (2, "unsupported host (missing target)", "SKIP", 0),
            (1, "unsupported host (earlier cell)\nFAIL: later cell", "FAIL", 1),
            (2, "[6b/9] SKIPPED: unsupported host -- earlier cell\nerror", "FAIL", 1),
            (124, "unsupported host (earlier cell)", "TIMEOUT", 1),
        )
        for gate_status, message, verdict, expected in cases:
            with self.subTest(gate_status=gate_status, message=message):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("run_all_gates.sh", "lib_timeout.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    (tools / "check_fixture.sh").write_text(
                        '#!/bin/sh\nprintf "%s\\n" "$MOCK_MESSAGE"\nexit "$MOCK_STATUS"\n',
                        encoding="utf-8",
                    )
                    env = os.environ.copy()
                    env.update(MOCK_MESSAGE=message, MOCK_STATUS=str(gate_status))
                    result = subprocess.run(
                        ["bash", str(tools / "run_all_gates.sh"), "--summary"],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertRegex(result.stdout, rf"check_fixture\.sh\s+{verdict}\s")

    def test_redox_probe_and_build_statuses(self):
        cases = (
            ("", "rust-src", 0, 0, 2, "unsupported host"),
            ("nightly", "", 0, 0, 2, "unsupported host"),
            ("nightly", "rust-src", 42, 0, 1, "FAIL: cannot query"),
            ("nightly", "rust-src", 124, 0, 124, "TIMEOUT"),
            ("nightly", "rust-src", 0, 124, 124, "TIMEOUT"),
            ("nightly", "rust-src", 0, 0, 0, "redox cross-target checks passed"),
        )
        for toolchains, components, probe_status, cargo_status, expected, message in cases:
            with self.subTest(expected=expected, message=message):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    for name, script in {
                        "rustup": (
                            '#!/bin/sh\n'
                            'if [ "$MOCK_PROBE_STATUS" -ne 0 ]; then exit "$MOCK_PROBE_STATUS"; fi\n'
                            'case "$1" in\n'
                            '  toolchain) printf "%s\\n" "$MOCK_TOOLCHAINS" ;;\n'
                            '  component) printf "%s\\n" "$MOCK_COMPONENTS" ;;\n'
                            '  *) exit 42 ;;\n'
                            'esac\n'
                        ),
                        "cargo": '#!/bin/sh\nexit "$MOCK_CARGO_STATUS"\n',
                    }.items():
                        path = root / name
                        path.write_text(script, encoding="utf-8")
                        path.chmod(0o755)
                    env = os.environ.copy()
                    env.update(
                        PATH=f"{root}{os.pathsep}{env['PATH']}",
                        CARGO=str(root / "cargo"),
                        RW_GATE_NO_CACHE="1",
                        RW_CACHE_DIR=str(root / "cache"),
                        MOCK_TOOLCHAINS=toolchains,
                        MOCK_COMPONENTS=components,
                        MOCK_PROBE_STATUS=str(probe_status),
                        MOCK_CARGO_STATUS=str(cargo_status),
                    )
                    result = subprocess.run(
                        ["bash", str(ROOT / "tools/check_redox_cross.sh")],
                        cwd=ROOT,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertIn(message, result.stdout)
                    if expected in (1, 124):
                        self.assertNotIn("unsupported host", result.stdout)

    def test_macos_present_reports_skipped_and_missing_probe_results(self):
        cases = (
            (3, 3, "present_smoke: PASS", 2, "unsupported host"),
            (0, 3, "present_smoke: PASS", 0, "partial-skip: 1 macOS backend"),
            (0, 0, "", 1, "probe result missing PASS or contains FAIL"),
            (0, 0, "present_smoke: FAIL x\npresent_smoke: PASS", 1, "contains FAIL"),
            (124, 0, "present_smoke: PASS", 124, "TIMEOUT"),
            (42, 0, "present_smoke: PASS", 1, "FAIL"),
            (0, 0, "present_smoke: PASS\npresent_smoke: SKIP(wiring)", 0, "partial-skip:"),
            (0, 0, "present_smoke: PASS\npresent_smoke: SKIP(host-limited)", 0, "partial-skip:"),
        )
        for cocoa, objc2, message, expected, verdict in cases:
            with self.subTest(cocoa=cocoa, objc2=objc2, message=message):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("run_present_macos.sh", "lib_timeout.sh", "lib_cargo_cache.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    for name, script in {
                        "uname": "#!/bin/sh\necho Darwin\n",
                        "cargo": (
                            '#!/bin/sh\n'
                            'case " $* " in *" build "*) exit 0 ;; esac\n'
                            'printf "%s\\n" "$MOCK_PROBE_OUTPUT"\n'
                            'case " $* " in *" desktop,macos,"*) exit "$MOCK_OBJC2_STATUS" ;;\n'
                            '  *) exit "$MOCK_COCOA_STATUS" ;; esac\n'
                        ),
                    }.items():
                        path = root / name
                        path.write_text(script, encoding="utf-8")
                        path.chmod(0o755)
                    env = os.environ.copy()
                    env.update(
                        PATH=f"{root}{os.pathsep}{env['PATH']}",
                        CARGO=str(root / "cargo"),
                        RW_GATE_NO_CACHE="1",
                        RW_CACHE_DIR=str(root / "cache"),
                        MOCK_COCOA_STATUS=str(cocoa),
                        MOCK_OBJC2_STATUS=str(objc2),
                        MOCK_PROBE_OUTPUT=message,
                    )
                    result = subprocess.run(
                        ["bash", str(tools / "run_present_macos.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertIn(verdict, result.stdout)

    def test_present_matrix_requires_a_real_probe_and_preserves_errors(self):
        cases = (
            ("Linux", 0, None, None, 2, "unsupported host"),
            ("Darwin", 2, None, None, 2, "unsupported host"),
            ("Darwin", 0, None, None, 0, "partial-skip:"),
            ("Darwin", 124, None, None, 124, "TIMEOUT"),
            ("Darwin", 1, None, None, 1, "FAIL"),
            ("Darwin", 1, 124, None, 1, "TIMEOUT: adb"),
            ("Linux", 0, 0, None, 2, "NOT-RUN (available device"),
            ("Linux", 0, 0, None, 1, "FAIL: unrecognized adb devices output"),
            ("Linux", 0, 42, None, 1, "FAIL: adb device query"),
            ("Linux", 0, 124, None, 124, "TIMEOUT: adb"),
            ("Linux", 0, None, 0, 2, "NOT-RUN (available target"),
            ("Linux", 0, None, 0, 1, "FAIL: unrecognized hdc target output"),
            ("Linux", 0, None, 42, 1, "FAIL: hdc target query"),
            ("Linux", 0, None, 124, 124, "TIMEOUT: hdc"),
        )
        for host, present_status, adb_status, hdc_status, expected, message in cases:
            with self.subTest(host=host, present=present_status, adb=adb_status, hdc=hdc_status):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("check_present_matrix.sh", "lib_timeout.sh", "lib_adb.sh", "lib_hdc.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    (tools / "run_present_macos.sh").write_text(
                        '#!/bin/sh\nexit "$MOCK_PRESENT_STATUS"\n', encoding="utf-8"
                    )
                    uname = root / "uname"
                    uname.write_text('#!/bin/sh\necho "$MOCK_HOST"\n', encoding="utf-8")
                    uname.chmod(0o755)
                    for path, status, output in (
                        (root / "Library/Android/sdk/platform-tools/adb", adb_status,
                         "List of devices attached\\nserial device\\n"),
                        (root / "Library/OpenHarmony/Sdk/18/toolchains/hdc", hdc_status,
                         "target\\n"),
                    ):
                        if status is not None:
                            if message == "FAIL: unrecognized adb devices output":
                                output = "unexpected adb format\\n"
                            if message == "FAIL: unrecognized hdc target output":
                                output = "[unexpected]\\n"
                            path.parent.mkdir(parents=True, exist_ok=True)
                            path.write_text(
                                f'#!/bin/sh\nprintf "{output}"\nexit {status}\n',
                                encoding="utf-8",
                            )
                            path.chmod(0o755)
                    env = os.environ.copy()
                    env.pop("ANDROID_SDK_ROOT", None)
                    env.update(
                        HOME=str(root),
                        PATH=f"{root}{os.pathsep}{env['PATH']}",
                        MOCK_HOST=host,
                        MOCK_PRESENT_STATUS=str(present_status),
                    )
                    result = subprocess.run(
                        ["bash", str(tools / "check_present_matrix.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertIn(message, result.stdout)
                    if expected != 0:
                        self.assertNotIn("check_present_matrix: PASS", result.stdout)

    def test_harmony_runtime_preflight_and_timeout_reporting(self):
        cases = (
            (0, 0, 0, "[Empty]", 0, 0, 2, "unsupported host"),
            (0, 0, 0, "[unexpected]", 0, 0, 1, "unrecognized hdc target output"),
            (42, 0, 0, "target", 0, 0, 1, "cargo-ohos version probe"),
            (124, 0, 0, "target", 0, 0, 124, "TIMEOUT: cargo-ohos"),
            (0, 42, 0, "target", 0, 0, 1, "cannot query installed Rust targets"),
            (0, 124, 0, "target", 0, 0, 124, "TIMEOUT: querying installed"),
            (0, 0, 42, "target", 0, 0, 1, "hdc target query exited"),
            (0, 0, 124, "target", 0, 0, 124, "TIMEOUT: hdc target"),
            (0, 0, 0, "target", 42, 0, 1, "hdc property query"),
            (0, 0, 0, "target", 124, 0, 124, "TIMEOUT: hdc property"),
            (0, 0, 0, "target", 0, 124, 124, "TIMEOUT: target did not answer"),
            (0, 0, 0, "target", 0, 0, 1, "FAIL missing line: DONE"),
            (0, 0, 0, "target", 0, 0, 0, "runtime verification PASSED"),
        )
        for version, target_probe, hdc_probe, listing, prop, run, expected, message in cases:
            with self.subTest(message=message):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    tools = root / "tools"
                    tools.mkdir()
                    for name in ("run_harmony_testapp.sh", "lib_timeout.sh", "lib_hdc.sh"):
                        shutil.copyfile(ROOT / "tools" / name, tools / name)
                    binary = root / "bin"
                    binary.mkdir()
                    sdk_bin = root / "sdk" / "llvm" / "bin"
                    sdk_bin.mkdir(parents=True)
                    for name, script in {
                        "cargo-ohos": "#!/bin/sh\nexit 0\n",
                        "cargo": (
                            '#!/bin/sh\n'
                            'if [ "$2" = "--version" ]; then exit "$MOCK_VERSION"; fi\n'
                            'mkdir -p target/aarch64-unknown-linux-ohos/debug/examples\n'
                            ': > target/aarch64-unknown-linux-ohos/debug/examples/embedded_host\n'
                        ),
                        "rustup": (
                            '#!/bin/sh\n'
                            'if [ "$MOCK_TARGET_PROBE" -ne 0 ]; then exit "$MOCK_TARGET_PROBE"; fi\n'
                            'echo aarch64-unknown-linux-ohos\n'
                        ),
                        "hdc": (
                            '#!/bin/sh\n'
                            'if [ "$1" = list ]; then\n'
                            '  if [ "$MOCK_HDC_PROBE" -ne 0 ]; then exit "$MOCK_HDC_PROBE"; fi\n'
                            '  printf "%s\\n" "$MOCK_HDC_LISTING"; exit 0\n'
                            'fi\n'
                            'case "$4" in\n'
                            '  "param get "*) echo fixture; exit "$MOCK_PROPERTY" ;;\n'
                            '  /data/local/tmp/rw_embedded_host)\n'
                            '    if [ "$MOCK_RUN" -ne 0 ]; then exit "$MOCK_RUN"; fi\n'
                            '    printf "DEMO_PROFILE=embedded\\nSUPPORTS_SURFACES=true\\n"\n'
                            '    if [ "$MOCK_INCOMPLETE" != 1 ]; then echo DONE; fi ;;\n'
                            'esac\n'
                        ),
                    }.items():
                        path = binary / name
                        path.write_text(script, encoding="utf-8")
                        path.chmod(0o755)
                    env = os.environ.copy()
                    env.pop("HARMONY_TARGET", None)
                    env.update(
                        PATH=f"{binary}{os.pathsep}{env['PATH']}",
                        HOME=str(root),
                        OHOS_SDK_NATIVE=str(root / "sdk"),
                        MOCK_VERSION=str(version),
                        MOCK_TARGET_PROBE=str(target_probe),
                        MOCK_HDC_PROBE=str(hdc_probe),
                        MOCK_HDC_LISTING=listing,
                        MOCK_PROPERTY=str(prop),
                        MOCK_RUN=str(run),
                        MOCK_INCOMPLETE="1" if message == "FAIL missing line: DONE" else "0",
                    )
                    result = subprocess.run(
                        ["bash", str(tools / "run_harmony_testapp.sh")],
                        cwd=root,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        timeout=30,
                        check=False,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout)
                    self.assertIn(message, result.stdout)
                    if expected in (1, 124):
                        self.assertNotIn("runtime verification PASSED", result.stdout)

    def test_meta_gate_runs_and_enforces_preflight_tests(self):
        for test_status in (0, 1):
            with self.subTest(test_status=test_status), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                tools = root / "tools"
                tools.mkdir()
                for name in (
                    "check_gates_are_worth_running.sh",
                    "lib_python.sh",
                    "lib_timeout.sh",
                ):
                    shutil.copyfile(ROOT / "tools" / name, tools / name)
                (tools / "run_all_gates.sh").write_text(
                    'for gate in tools/check_*.sh; do :; done\n'
                    'RUN_BUDGET="${RW_RUN_TIMEOUT:-3600}"\n',
                    encoding="utf-8",
                )
                (tools / "gates_reverse_injection.md").write_text(
                    "| `check_gates_are_worth_running.sh` | injected | reported |\n",
                    encoding="utf-8",
                )
                fake_python = root / "python3"
                fake_python.write_text(
                    '#!/bin/sh\n'
                    'if [ "$1" = "-c" ]; then echo 3; exit 0; fi\n'
                    'if [ "$1" = "-m" ] && [ "$2" = "unittest" ]; then\n'
                    '  exit "$MOCK_META_TEST_STATUS"\n'
                    'fi\n'
                    'exit 1\n',
                    encoding="utf-8",
                )
                fake_python.chmod(0o755)
                env = os.environ.copy()
                env["PATH"] = f"{root}{os.pathsep}{env['PATH']}"
                env["MOCK_META_TEST_STATUS"] = str(test_status)
                result = subprocess.run(
                    ["bash", str(tools / "check_gates_are_worth_running.sh")],
                    cwd=root,
                    env=env,
                    text=True,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT,
                    timeout=310,
                    check=False,
                )
                self.assertEqual(result.returncode, test_status, result.stdout)
                self.assertIn("[6/6] platform gate and iOS runner tests", result.stdout)
                self.assertEqual(
                    "check_gates_are_worth_running: OK" in result.stdout, test_status == 0
                )


if __name__ == "__main__":
    unittest.main()
