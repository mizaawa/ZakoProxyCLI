#!/usr/bin/env python3
"""Test double that fails the headless Turnstile solve without printing secrets."""

import sys

sys.stderr.write("turnstile-failed\n")
sys.exit(1)
