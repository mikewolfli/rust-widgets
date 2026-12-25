#!/usr/bin/env python3
"""Verify iOS runner result handling with an isolated simulator fixture."""

import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parent.parent


class IosTestAppRunnerTests(unittest.TestCase):
    def run_probe(
        self,
        result=None,
        stale=None,
        launch_status=0,
        host="Darwin",
        devices=True,
        device_status=0,
        container_status=0,
        boot_status=0,
        install_status=0,
        skip_build=True,
        runtime="com.apple.CoreSimulator.SimRuntime.iOS-18-0",
    ):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            tools = root / "tools"
            tools.mkdir()
            for name in ("run_ios_testapp.sh", "lib_timeout.sh"):
                shutil.copyfile(ROOT / "tools" / name, tools / name)
            app = root / "target/ios-testapp-x86_64/rwiosprobe.app"
            app.mkdir(parents=True)
            container = root / "container"
            documents = container / "Documents"
            documents.mkdir(parents=True)
            result_file = documents / "ios_probe_result.txt"
            if stale is not None:
                result_file.write_text(stale, encoding="utf-8")
            bin_dir = root / "bin"
            bin_dir.mkdir()
            commands = {
                "uname": '#!/bin/sh\nif [ "$1" = "-m" ]; then echo x86_64; else echo "$MOCK_OS"; fi\n',
                "sleep": "#!/bin/sh\nexit 0\n",
                "xcrun": (
                    '#!/bin/sh\n'
                    'case "$2" in\n'
                    '  list)\n'
                    '    if [ "$MOCK_DEVICE_STATUS" -ne 0 ]; then exit "$MOCK_DEVICE_STATUS"; fi\n'
                    '    if [ "$3" = runtimes ]; then\n'
                    '      echo "iOS 18.0 (22A) - com.apple.CoreSimulator.SimRuntime.iOS-18-0"\n'
                    '      echo "iOS 17.0 (21A) - com.apple.CoreSimulator.SimRuntime.iOS-17-0"\n'
                    '    elif [ "$3" = devices ]; then\n'
                    '      if [ "$MOCK_DEVICES" = 1 ]; then\n'
                    '        echo "-- iOS 17.0 --"\n'
                    '        echo "    iPhone Fake (22222222-2222-2222-2222-222222222222) (Shutdown)"\n'
                    '        echo "-- iOS 18.0 --"\n'
                    '        echo "    iPhone Fake (11111111-1111-1111-1111-111111111111) (Shutdown)"\n'
                    '      fi\n'
                    '    else exit 1; fi ;;\n'
                    '  bootstatus) exit "$MOCK_BOOT_STATUS" ;;\n'
                    '  boot) exit 0 ;;\n'
                    '  install) exit "$MOCK_INSTALL_STATUS" ;;\n'
                    '  uninstall) exit 1 ;;\n'
                    '  get_app_container)\n'
                    '    if [ "$MOCK_CONTAINER_STATUS" -ne 0 ]; then exit "$MOCK_CONTAINER_STATUS"; fi\n'
                    '    printf "%s\\n" "$MOCK_CONTAINER" ;;\n'
                    '  launch)\n'
                    '    if [ "$MOCK_LAUNCH_STATUS" -ne 0 ]; then exit "$MOCK_LAUNCH_STATUS"; fi\n'
                    '    if [ "$MOCK_WRITE_RESULT" = 1 ]; then\n'
                    '      printf "%s" "$MOCK_RESULT" > "$MOCK_CONTAINER/Documents/ios_probe_result.txt"\n'
                    '    fi ;;\n'
                    '  *) exit 1 ;;\n'
                    'esac\n'
                ),
            }
            for name, contents in commands.items():
                command = bin_dir / name
                command.write_text(contents, encoding="utf-8")
                command.chmod(0o755)
            env = os.environ.copy()
            env.update(
                PATH=f"{bin_dir}{os.pathsep}{env['PATH']}",
                IOS_SIM_ARCH="x86_64",
                IOS_SIMCTL_TIMEOUT="10",
                IOS_SIM_DEVICE="iPhone Fake" if devices else "",
                IOS_SIM_RUNTIME=runtime,
                SKIP_BUILD="1" if skip_build else "0",
                MOCK_OS=host,
                MOCK_DEVICES="1" if devices else "0",
                MOCK_DEVICE_STATUS=str(device_status),
                MOCK_BOOT_STATUS=str(boot_status),
                MOCK_INSTALL_STATUS=str(install_status),
                MOCK_CONTAINER=str(container),
                MOCK_CONTAINER_STATUS=str(container_status),
                MOCK_LAUNCH_STATUS=str(launch_status),
                MOCK_WRITE_RESULT="0" if result is None else "1",
                MOCK_RESULT=result or "",
            )
            run = subprocess.run(
                ["bash", str(tools / "run_ios_testapp.sh")],
                cwd=root,
                env=env,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                timeout=150,
                check=False,
            )
            return run.returncode, run.stdout, result_file.exists()

    def test_completed_probe_passes(self):
        status, output, _ = self.run_probe(
            result="[PASS] quit_is_clean: returned\nRESULT: PASS\n"
        )
        self.assertEqual(status, 0, output)
        self.assertIn("RESULT: PASS", output)

    def test_device_selection_is_scoped_to_requested_runtime(self):
        result = "[PASS] quit_is_clean: returned\nRESULT: PASS\n"
        for runtime, expected_udid in (
            ("com.apple.CoreSimulator.SimRuntime.iOS-17-0", "22222222-2222-2222-2222-222222222222"),
            ("com.apple.CoreSimulator.SimRuntime.iOS-18-0", "11111111-1111-1111-1111-111111111111"),
            ("", "11111111-1111-1111-1111-111111111111"),
        ):
            with self.subTest(runtime=runtime):
                status, output, _ = self.run_probe(result=result, runtime=runtime)
                self.assertEqual(status, 0, output)
                self.assertIn(f"({expected_udid})", output)
        status, output, _ = self.run_probe(runtime="unavailable")
        self.assertEqual(status, 2, output)
        self.assertIn("requested iOS Simulator runtime is not available", output)

    def test_empty_incomplete_and_failed_results_are_not_passes(self):
        cases = (
            "",
            "[PASS] quit_is_clean: returned\n",
            "RESULT: PASS\n",
            "[FAIL] create_window: failed\n[PASS] quit_is_clean: returned\nRESULT: PASS\n",
        )
        for result in cases:
            with self.subTest(result=result):
                status, output, _ = self.run_probe(result=result)
                self.assertEqual(status, 1, output)
                self.assertIn("RESULT: FAIL", output)

    def test_old_result_cannot_make_a_new_run_pass(self):
        status, output, exists = self.run_probe(
            stale="[PASS] quit_is_clean: old\nRESULT: PASS\n"
        )
        self.assertEqual(status, 1, output)
        self.assertFalse(exists, output)
        self.assertIn("RESULT: FAIL", output)

    def test_launch_failure_cannot_use_an_old_result(self):
        status, output, exists = self.run_probe(
            stale="[PASS] quit_is_clean: old\nRESULT: PASS\n", launch_status=9
        )
        self.assertEqual(status, 9, output)
        self.assertFalse(exists, output)
        self.assertIn("simulator probe launch failed", output)

    def test_non_apple_host_is_explicitly_skipped(self):
        status, output, _ = self.run_probe(host="Linux")
        self.assertEqual(status, 2, output)
        self.assertIn("unsupported host", output)

    def test_missing_simulator_is_detected_before_build(self):
        status, output, _ = self.run_probe(devices=False, skip_build=False)
        self.assertEqual(status, 2, output)
        self.assertIn("unsupported host: no available iPhone simulator", output)

    def test_simulator_query_errors_are_not_reported_as_missing_devices(self):
        for error in (9, 124):
            with self.subTest(error=error):
                status, output, _ = self.run_probe(device_status=error)
                self.assertEqual(status, error, output)
                self.assertIn("TIMEOUT" if error == 124 else "FAIL: cannot list", output)
                self.assertNotIn("unsupported host", output)

    def test_container_lookup_failure_is_not_a_pass(self):
        for error in (9, 124):
            with self.subTest(error=error):
                status, output, _ = self.run_probe(container_status=error)
                self.assertEqual(status, error, output)
                self.assertIn("TIMEOUT" if error == 124 else "FAIL: cannot obtain", output)

    def test_boot_install_and_launch_failures_do_not_pass(self):
        for field in ("boot_status", "install_status", "launch_status"):
            for error in (9, 124):
                with self.subTest(field=field, error=error):
                    status, output, _ = self.run_probe(**{field: error})
                    self.assertEqual(status, error, output)
                    self.assertIn("TIMEOUT" if error == 124 else "FAIL:", output)
                    self.assertNotIn("RESULT: PASS", output)

    def test_producer_writes_result_after_the_last_probe(self):
        source = (ROOT / "bindings/ios/main.m").read_text(encoding="utf-8")
        self.assertRegex(
            source,
            re.compile(
                r'(?m)^\s*record\(@"quit_is_clean".*?'
                r'^\s*\[gLines addObject:result\];\s*'
                r'NSString \*writeError = nil;\s*'
                r'BOOL wroteResult = writeResultFile\(\[gLines componentsJoinedByString:@"\\n"\]',
                re.DOTALL,
            ),
        )


class AppleGateReportingTests(unittest.TestCase):
    def run_gate(self, static_status=0, ios_status=0, skip_ios=False):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            tools = root / "tools"
            tools.mkdir()
            for name in ("check_apple_native.sh", "lib_timeout.sh"):
                shutil.copyfile(ROOT / "tools" / name, tools / name)
            for name, status in (
                ("check_apple_thread_safety.sh", static_status),
                ("run_ios_testapp.sh", ios_status),
            ):
                (tools / name).write_text(
                    f'#!/bin/sh\nexit {status}\n', encoding="utf-8"
                )
            fake_uname = root / "uname"
            fake_uname.write_text("#!/bin/sh\necho Darwin\n", encoding="utf-8")
            fake_uname.chmod(0o755)
            env = os.environ.copy()
            env["PATH"] = f"{root}{os.pathsep}{env['PATH']}"
            env["SKIP_IOS_PROBE"] = "1" if skip_ios else "0"
            return subprocess.run(
                ["bash", str(tools / "check_apple_native.sh")],
                cwd=root,
                env=env,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                timeout=2500,
                check=False,
            )

    def test_explicit_skip_is_not_reported_as_native_success(self):
        result = self.run_gate(skip_ios=True)
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertIn("partial-skip:", result.stdout)
        self.assertIn("macOS native backend NOT-RUN", result.stdout)
        self.assertNotIn("Apple native checks PASSED", result.stdout)

    def test_apple_gate_propagates_static_and_simulator_failures(self):
        for static_status, ios_status, expected in ((42, 0, 42), (0, 9, 9)):
            with self.subTest(static_status=static_status, ios_status=ios_status):
                result = self.run_gate(static_status=static_status, ios_status=ios_status)
                self.assertEqual(result.returncode, expected, result.stdout)
                self.assertNotIn("probe passed", result.stdout)
                self.assertIn("FAIL:" if static_status else "did not pass", result.stdout)


if __name__ == "__main__":
    unittest.main()
