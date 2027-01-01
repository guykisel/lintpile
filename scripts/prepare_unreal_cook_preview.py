"""Reserve fresh Windows CookList output and print JSON argv. Never start the editor."""

import argparse
import json
import re
import sys
import uuid
from pathlib import Path, PureWindowsPath
from runpy import run_path

profile = run_path(str(Path(__file__).resolve().with_name("export_unreal_cook_preview.py")))


def prepare(project: Path, package: str, single: bool) -> dict:
    if sys.platform != "win32":
        raise ValueError("prepare the capture on the Windows runner")
    if (
        not project.is_absolute()
        or not project.is_file()
        or project.resolve(strict=True) != project
    ):
        raise ValueError("expected a real, absolute project file without redirection")
    if not re.fullmatch(profile["PACKAGE"], package):
        raise ValueError("expected one portable package path")
    token = uuid.uuid4().hex
    root, flags = profile["destination"](PureWindowsPath(project), token)
    args = [str(project), *profile["FLAGS"].split()]
    if single:
        args.append("-CookSinglePackageNoRefs")
    args.extend([f"-Package={package}", *flags])
    Path(root).mkdir()  # Fail even on an empty existing directory or link.
    return {"capture": token, "directory": root.as_posix(), "argv": args}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    parser.add_argument("package")
    parser.add_argument("--single", action="store_true")
    options = parser.parse_args()
    print(json.dumps(prepare(options.project, options.package, options.single)))
