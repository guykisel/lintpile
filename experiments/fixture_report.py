"""Read assertion identities, never infer a hit from a failing command or message."""

import json


def read_suite(run):
    try:
        report = json.loads(run.stdout)
        if (
            report["schema"] == "lintpile.rule-tests.v1"
            and not run.stderr
            and isinstance(report["failures"], list)
            and run.returncode == int(bool(report["failures"]))
        ):
            return report
    except (ValueError, KeyError, TypeError) as error:
        raise ValueError("Unexpected test-rules JSON; check CLI version") from error
    raise ValueError("Unexpected test-rules result; check stderr and CLI version")


def matches(failure, fixture, line, mismatch):
    return (
        failure["fixture"].replace("\\", "/") == fixture
        and failure["line"] == line
        and failure.get("mismatch") == mismatch
    )
