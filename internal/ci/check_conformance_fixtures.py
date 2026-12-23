#!/usr/bin/env python3
"""Validate the language-neutral conformance fixtures.

This is structural validation only: it keeps fixture ids unique, layers valid
and normative source links resolving. It does not execute the fixtures; each
runtime's adapter does that.
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from internal.conformance.fixtures import FixtureError, load_and_validate


def main() -> None:
    try:
        loaded = load_and_validate()
    except FixtureError as error:
        print(f"check_conformance_fixtures: {error}", file=sys.stderr)
        raise SystemExit(1)
    print(
        f"check_conformance_fixtures: {len(loaded['fixtures'])} fixtures in "
        f"{len(loaded['files'])} files are structurally valid"
    )


if __name__ == "__main__":
    main()
