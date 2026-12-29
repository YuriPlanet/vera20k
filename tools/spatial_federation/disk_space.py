"""Free-space preflight checks using the shared Cargo runner retention policy."""
import os
from pathlib import Path
import shutil

from tools._cargo_cache import CachePolicy


class SpaceBlocked(ValueError):
    """Raised when a build stage lacks the configured free-space reserve."""


def _existing_anchor(path):
    anchor = Path(path).resolve()
    while not anchor.exists():
        parent = anchor.parent
        if parent == anchor:
            break
        anchor = parent
    return anchor


def _volume(anchor):
    drive = os.path.splitdrive(str(anchor))[0]
    return drive + os.sep if drive else str(anchor.anchor or os.sep)


def require_free_space(stage, paths, policy=None, disk_usage=None):
    """Check every distinct volume and raise SpaceBlocked before a build starts.

    ``paths`` maps human-readable path labels to paths. Volumes are checked
    against the same CachePolicy reserve as tools.cargo_run. This function
    only measures space; it never deletes caches, directories, or files.
    """
    if policy is None:
        policy = CachePolicy.from_env()
    usage = shutil.disk_usage if disk_usage is None else disk_usage
    measured = {}
    for label, path in paths.items():
        anchor = _existing_anchor(path)
        volume = _volume(anchor)
        try:
            free = usage(anchor).free
        except OSError as exc:
            raise SpaceBlocked(
                f"BLOCKED: {stage}: cannot measure free space on volume {volume} "
                f"for {label} ({anchor}): {exc}"
            ) from exc
        record = measured.setdefault(volume, {"free_bytes": free, "labels": []})
        record["free_bytes"] = min(record["free_bytes"], free)
        record["labels"].append(label)
    short = [(volume, record) for volume, record in measured.items()
             if record["free_bytes"] < policy.min_free_bytes]
    if short:
        parts = []
        for volume, record in short:
            free_bytes = record["free_bytes"]
            labels = ", ".join(record["labels"])
            parts.append(f"volume {volume} has {free_bytes} bytes free "
                         f"({free_bytes / (1024 ** 3):.2f} GiB) for {labels}")
        details = "; ".join(parts)
        raise SpaceBlocked(
            f"BLOCKED: insufficient free space at {stage}: {details}; "
            f"reserve requires {policy.min_free_bytes} bytes "
            f"({policy.min_free_bytes / (1024 ** 3):.2f} GiB). "
            "No build was started; free space or rerun the same tree after recovery."
        )
    return {volume: dict(record, reserve_bytes=policy.min_free_bytes)
            for volume, record in measured.items()}
