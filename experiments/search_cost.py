"""Compare literal file lookup on a pinned tree. Run from the repository root."""

import platform
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import closing
from io import BytesIO
from pathlib import Path
from statistics import median
from time import perf_counter_ns
from zipfile import ZipFile

REV = "cd985d91921f3114abbcd02adff56fdc4bdb3321"
QUERIES = ("compute_fingerprint", "WorkspaceContext", "zz_missing_symbol", "let")


def measure(name, action, expected):
    times = []
    for _ in range(23):
        start = perf_counter_ns()
        result = action()
        elapsed = perf_counter_ns() - start
        if result != expected:
            raise ValueError(f"{name} returned {result} instead of {expected}")
        times.append(elapsed / 1e6)
    samples = sorted(times[3:])
    print(f"{name:32} median {median(samples):8.3f} ms p95 {samples[18]:8.3f} ms")


def lookup(db, term):
    rows = db.execute("SELECT rowid FROM docs WHERE docs MATCH ?", (f'"{term}"',))
    return sorted(row[0] for row in rows)


def experiment(root):
    archive = subprocess.check_output(["git", "archive", "--format=zip", REV, "crates"])
    with ZipFile(BytesIO(archive)) as tree:
        docs = [tree.read(n).decode() for n in sorted(tree.namelist()) if n.endswith(".rs")]
    if "--expanded" in sys.argv:
        docs += [
            body.replace("compute_fingerprint", f"fingerprint_copy_{copy:02d}")
            for copy in range(1, 32)
            for body in tuple(docs)
        ]
    print(
        platform.platform(), platform.processor(), platform.python_version(), sqlite3.sqlite_version
    )
    print(len(docs), "files", sum(len(s.encode()) for s in docs), "bytes")
    path = root / "search.db"

    def build():
        path.unlink(missing_ok=True)
        with closing(sqlite3.connect(path)) as db, db:
            db.execute(
                """CREATE VIRTUAL TABLE docs USING fts5(body, tokenize="trigram case_sensitive 1")"""
            )
            db.executemany("INSERT INTO docs(body) VALUES (?)", ((s,) for s in docs))
            return db.execute("SELECT count(*) FROM docs").fetchone()[0]

    measure("create and commit", build, len(docs))
    print(path.stat().st_size, "database bytes")
    with closing(sqlite3.connect(path)) as db:
        for term in QUERIES:

            def scan(query=term):
                return [i for i, body in enumerate(docs, 1) if query in body]

            def reopen(query=term):
                with closing(sqlite3.connect(path)) as other:
                    return lookup(other, query)

            expected = scan()
            print(term, len(expected), "matches")
            measure("resident linear scan", scan, expected)
            measure("resident trigram query", lambda q=term: lookup(db, q), expected)
            measure("reopened trigram query", reopen, expected)
        print("short query id", sum("id" in s for s in docs), len(lookup(db, "id")))
        key = QUERIES[0]
        row = next(i for i, doc in enumerate(docs, 1) if key in doc)
        replacement = docs[row - 1].replace(key, "z" * len(key))
        original = lookup(db, key)
        changed = [i for i in original if i != row]

        def update():
            with db:
                db.execute("UPDATE docs SET body=? WHERE rowid=?", (replacement, row))
            after = lookup(db, key)
            with db:
                db.execute("UPDATE docs SET body=? WHERE rowid=?", (docs[row - 1], row))
            return after, lookup(db, key)

        measure("change and restore, two commits", update, (changed, original))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=".") as directory:
        experiment(Path(directory))
