"""Read assertion identities, never infer a hit from a failing command or message."""

import json


def shadow_findings(run, expected_files):
    """Only a complete shadow check can establish that a probe was quiet."""
    report = json.loads(run.stdout)
    summary = report["summary"]
    findings = report["findings"]
    if (
        run.returncode
        or report["schema_version"] != "lintpile.agent.v2"
        or not isinstance(findings, list)
        or summary["status"] != ("violations" if findings else "clean")
        or summary["files_scanned"] != expected_files
    ):
        raise ValueError(
            f"Unexpected or incomplete agent report: exit {run.returncode}, "
            f"status {summary['status']}, files {summary['files_scanned']}/{expected_files}"
        )
    return findings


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
