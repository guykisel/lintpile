from pathlib import Path


def meta_path(asset: Path) -> Path:
    """Return the Unity sidecar path, retaining the asset extension."""
    return asset.with_name(asset.name + ".meta")
