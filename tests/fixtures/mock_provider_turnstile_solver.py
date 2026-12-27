#!/usr/bin/env python3
"""Test double for the Sub2API password-login solver. Prints a token only."""

import os
import sys

args = sys.argv[1:]
blob = "\n".join(args)
if "password" in blob.lower() or "@" in blob or "cookie" in blob.lower():
    sys.stderr.write("refused\n")
    sys.exit(2)

record = os.environ.get("ZAKO_SOLVER_ARGV_RECORD")
if record:
    with open(record, "w", encoding="utf-8") as handle:
        handle.write(blob)

sys.stdout.write("TOKEN mock-turnstile-proof-never-persist\n")
