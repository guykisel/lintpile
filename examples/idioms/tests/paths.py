from pathlib import Path

from asset_paths import meta_path


def collect(assets, results):
    # ruleid: idiom/python-indexed-copy
    for i in range(len(assets)):
        results.append(assets[i])
    # ok: idiom/python-indexed-copy
    for i in range(len(assets)):
        results.append((i, assets[i]))
    # ok: idiom/python-indexed-copy
    for i in range(len(assets)):
        results.append(assets[i])
        record_index(i)
    # ok: idiom/python-indexed-copy
    for i in range(len(assets)):
        results.append(assets[i + 1])
    # ruleid: studio/reuse-meta-path
    sidecar = Path(str(assets[0]) + ".meta")
    # ok: studio/reuse-meta-path
    assert sidecar == meta_path(assets[0])
    # ok: studio/reuse-meta-path
    return Path(str(assets[0]) + ".bak")
