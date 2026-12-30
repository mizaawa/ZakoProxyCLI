"""Parse pinned upstream display metadata as data, without running JavaScript."""

import os
from pathlib import Path
import re
import tempfile

REPOSITORY = "https://github.com/3641397194-wq/gpt6-Astra"
REVISION = "bf504d908e7ee05644f36d7db346a5036ada8c4b"
METADATA_FILE = "desktop/src/shared/workbench-core.js"


def seat_labels(inputs):
    text = inputs[METADATA_FILE].decode("utf-8")
    seats = re.search(r"const SEATS = \[(.*?)\];", text, re.DOTALL)
    if not seats:
        raise ValueError("Missing upstream seat metadata")
    deepseek = re.findall(r"const DEEPSEEK_LABEL = '([^'\r\n]+)'", text)
    labels = {}
    for seat, literal, constant in re.findall(
        r"\{id:'([^']+)',tag:(?:'([^'\r\n]*)'|(DEEPSEEK_LABEL))", seats[1]
    ):
        label = literal if not constant else (deepseek[0] if len(deepseek) == 1 else "")
        if seat in labels or not label.strip():
            raise ValueError(f"Invalid or duplicate upstream seat label: {seat}")
        labels[seat] = label
    return labels


def atomic_write(path, data):
    if path.exists() and path.read_bytes() == data:
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        temporary = Path(stream.name)
        stream.write(data)
    try:
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)
