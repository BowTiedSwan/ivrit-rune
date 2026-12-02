#!/usr/bin/env python3
"""Exercise real Rune/winit + AppKit startup in an isolated learner profile.

Headless rendering does not exercise AppKit's event loop. A launch must remain
alive through several event-loop turns instead of aborting on native reentry.
"""
import os
from pathlib import Path
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
binary = root / "target/bundle/Ivrit.app/Contents/MacOS/Ivrit"
with tempfile.TemporaryDirectory(prefix="ivrit-launch-smoke-") as directory:
    env = dict(os.environ, IVRIT_DATA_DIR=directory)
    process = subprocess.Popen([str(binary)], env=env, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, text=True)
    try:
        output, _ = process.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        process.terminate()
        try:
            output, _ = process.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            output, _ = process.communicate()
        if "panicked at" in output or "uncaught exception" in output:
            raise SystemExit(output)
        print("PASS: bundled Rune/AppKit application remained alive for 10 seconds.")
        if output.strip():
            print(output.strip())
    else:
        raise SystemExit(f"FAIL: app exited during startup ({process.returncode})\n{output}")
