"""Turns failures in `cargo test` output into GitHub annotations.

Annotations show on the run's page and can be read through the API
without logging in (job logs can't), so a failure says what it was
wherever it's looked at. Usage: failures.py LOG...
"""

import re
import sys

MAX = 10  # GitHub keeps 10 error annotations a step.


def escape(text):
    return text.replace("%", "%25").replace("\r", "").replace("\n", "%0A")


def escape_title(text):
    return escape(text).replace(":", "%3A").replace(",", "%2C")


def failures(log):
    """(title, details) for each failed test, else for each compile error."""
    lines = log.splitlines()
    found = []
    for i, line in enumerate(lines):
        m = re.match(r"^---- (.+) stdout ----$", line)
        if m:
            body = []
            for rest in lines[i + 1 :]:
                if rest.startswith("---- ") or rest in ("failures:", "successes:"):
                    break
                body.append(rest)
            found.append((m.group(1), "\n".join(body[:40]).strip()))
    if found:
        return found
    for i, line in enumerate(lines):
        if re.match(r"^error(\[E\d+\])?: ", line):
            found.append((line[:120], "\n".join(lines[i : i + 15])))
    return found


def main():
    shown = 0
    for path in sys.argv[1:]:
        try:
            log = open(path, encoding="utf-8", errors="replace").read()
        except OSError:
            continue
        found = failures(log)
        if not found and "test result: FAILED" not in log and "error:" not in log:
            continue
        if not found:
            found = [(path, "\n".join(log.splitlines()[-40:]))]
        for title, details in found:
            if shown == MAX:
                print(f"::error title=more failures::{len(found)} in {escape(path)}, not all shown")
                return
            print(f"::error title={escape_title(title)}::{escape(details)}")
            shown += 1


main()
