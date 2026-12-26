"""Convert an HD art pack's PNG/APNG pictures to WebP twins (docs/en/hd-art.md).

Every frame gets the cheapest encoding a viewer cannot tell from the PNG at 1:1
(the closest the camera ever shows the 4x art): lossy WebP (cwebp, sharp YUV,
lossless alpha) at the lowest quality whose SSIMULACRA2 score against the PNG
is at least --threshold (90 = "impossible to distinguish from original at
1:1"), else lossless. Scores are taken on what the game draws: pixels at least
half covered over a neutral grey, cropped to the frame's covered box. A frame
whose covered pixels change under lossy alpha, or too small to score, is
lossless. House-colour masks (`*.mask.png`) are lossless and checked bit-exact.

Animated pictures keep exactly one ANMF per APNG frame (libwebp's animation
encoder merges identical frames, which would shift frame numbers), each frame
cropped to its covered box, no blending, disposed to background: the same
canvas as an APNG frame that replaces the canvas.

    python3 -m tools.webp_twins SRC_DIR OUT_DIR [--jobs N] [--threshold 90] [--report FILE]

SRC_DIR is the pack folder (`hd_art/pack`), OUT_DIR a new folder for the
converted pack. Resumable: a picture whose .webp exists in OUT_DIR is skipped.
Other files are copied. With --report, a JSON line per picture is appended to
FILE. Symbolic links are skipped, neither followed nor copied. Each picture's
intermediate PNG and WebP files for cwebp and ssimulacra2 go to a fresh
folder in the system temporary directory, removed when the picture is done.
Needs cwebp and ssimulacra2 on PATH, Pillow and numpy.
"""

from __future__ import annotations

import argparse
import io
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
from multiprocessing import Pool

import numpy as np
from PIL import Image, ImageSequence

LADDER = (75, 80, 85, 90, 95, 100)
# A still picture (a terrain tile, 240x120) starts at q95 and takes it when it
# passes: in a full pack 93% of tiles land there, 1% one rung lower, so the
# search down costs three encodes and scores a tile for almost nothing.
STILL_START = LADDER.index(95)
LOSSLESS = "LL"
MIN_SCORED_SIDE = 16
GREY = 128


def chunk(tag: bytes, data: bytes) -> bytes:
    return tag + struct.pack("<I", len(data)) + data + (b"\0" if len(data) & 1 else b"")


def riff_chunks(webp: bytes):
    i = 12
    while i + 8 <= len(webp):
        tag = webp[i : i + 4]
        n = struct.unpack("<I", webp[i + 4 : i + 8])[0]
        yield tag, webp[i + 8 : i + 8 + n]
        i += 8 + n + (n & 1)


def u24(v: int) -> bytes:
    return struct.pack("<I", v)[:3]


def cwebp(rgba: np.ndarray, quality, tmp: str) -> bytes:
    src = os.path.join(tmp, "f.png")
    dst = os.path.join(tmp, "f.webp")
    Image.fromarray(rgba, "RGBA").save(src, compress_level=1)
    if quality == LOSSLESS:
        args = ["-lossless", "-exact", "-z", "6"]
    else:
        args = ["-q", str(quality), "-m", "4", "-sharp_yuv", "-alpha_q", "100", "-alpha_filter", "best"]
    subprocess.run(["cwebp", "-quiet", *args, src, "-o", dst], check=True)
    with open(dst, "rb") as f:
        return f.read()


def decode(webp: bytes) -> np.ndarray:
    with Image.open(io.BytesIO(webp)) as im:
        return np.asarray(im.convert("RGBA"))


def drawn(rgba: np.ndarray) -> np.ndarray:
    covered = rgba[..., 3:4] >= 128
    return np.where(covered, rgba[..., :3], GREY).astype(np.uint8)


def score(orig: np.ndarray, test: np.ndarray, tmp: str) -> float:
    a = os.path.join(tmp, "a.png")
    b = os.path.join(tmp, "b.png")
    Image.fromarray(drawn(orig)).save(a, compress_level=1)
    Image.fromarray(drawn(test)).save(b, compress_level=1)
    out = subprocess.run(["ssimulacra2", a, b], capture_output=True, text=True, check=True).stdout
    return float(out.split()[-1])


def covered_box(rgba: np.ndarray):
    ys, xs = np.nonzero(rgba[..., 3])
    if len(xs) == 0:
        return None
    return int(xs.min()) & ~1, int(ys.min()) & ~1, int(xs.max()) + 1, int(ys.max()) + 1


def encode_frame(rgba: np.ndarray, tmp: str, threshold: float, start: int, descend: bool = True):
    """(webp bytes, chosen quality, score) for one frame. Searches the ladder
    from index `start` (the previous frame's choice): down while it passes
    (when `descend`), up while it fails; lossless when no rung passes."""
    h, w = rgba.shape[:2]
    if min(w, h) < MIN_SCORED_SIDE:
        return cwebp(rgba, LOSSLESS, tmp), LOSSLESS, None
    covered = rgba[..., 3] >= 128
    cache = {}

    def attempt(i):
        if i not in cache:
            data = cwebp(rgba, LADDER[i], tmp)
            dec = decode(data)
            if dec.shape != rgba.shape or not np.array_equal(dec[..., 3] >= 128, covered):
                cache[i] = (data, None)
            else:
                cache[i] = (data, score(rgba, dec, tmp))
        return cache[i]

    def passes(i):
        s = attempt(i)[1]
        return s is not None and s >= threshold

    i = min(max(start, 0), len(LADDER) - 1)
    if passes(i):
        while descend and i > 0 and passes(i - 1):
            i -= 1
        data, s = attempt(i)
        return data, LADDER[i], s
    while i + 1 < len(LADDER):
        i += 1
        if passes(i):
            data, s = attempt(i)
            return data, LADDER[i], s
    return cwebp(rgba, LOSSLESS, tmp), LOSSLESS, None


def assemble_animation(width, height, frames) -> bytes:
    """frames: (x, y, w, h, frame bitstream chunks); x and y even."""
    body = chunk(b"ANIM", struct.pack("<IH", 0, 0))
    for x, y, w, h, data in frames:
        header = u24(x // 2) + u24(y // 2) + u24(w - 1) + u24(h - 1) + u24(100) + bytes([0b11])
        body += chunk(b"ANMF", header + data)
    vp8x = chunk(b"VP8X", bytes([0x12]) + b"\0\0\0" + u24(width - 1) + u24(height - 1))
    payload = b"WEBP" + vp8x + body
    return b"RIFF" + struct.pack("<I", len(payload)) + payload


def frame_chunks(webp: bytes) -> bytes:
    return b"".join(chunk(t, d) for t, d in riff_chunks(webp) if t in (b"ALPH", b"VP8 ", b"VP8L"))


def read_frames(path: str):
    with Image.open(path) as im:
        frames = [np.asarray(f.convert("RGBA")).copy() for f in ImageSequence.Iterator(im)]
        # Match engine APNG decoding (src/assets/picture_file.rs): skip a
        # static fallback default_image that is not part of the animation.
        if im.info.get("default_image") and len(frames) > 1:
            frames = frames[1:]
        return frames


def decoded_frames(webp: bytes):
    with Image.open(io.BytesIO(webp)) as im:
        return [np.asarray(f.convert("RGBA")).copy() for f in ImageSequence.Iterator(im)]


def convert(src: str, dst: str, threshold: float) -> dict:
    frames = read_frames(src)
    height, width = frames[0].shape[:2]
    # Ground plans store weights and shade, including RGB under zero alpha.
    mask = src.lower().endswith(".mask.png") or os.path.basename(src).lower().startswith("plans_")
    report = {"src": src, "png": os.path.getsize(src), "frames": len(frames), "q": {}}
    scores = []
    with tempfile.TemporaryDirectory() as tmp:
        start = 2

        def one(rgba, descend=True):
            nonlocal start
            if mask:
                return cwebp(rgba, LOSSLESS, tmp), LOSSLESS
            data, q, s = encode_frame(rgba, tmp, threshold, start, descend)
            if q != LOSSLESS:
                start = LADDER.index(q)
            if s is not None:
                scores.append(s)
            return data, q

        if len(frames) == 1:
            start = STILL_START
            data, q = one(frames[0], descend=False)
            report["q"][str(q)] = 1
        else:
            parts = []
            for rgba in frames:
                box = covered_box(rgba) or (0, 0, 1, 1)
                x0, y0, x1, y1 = box
                piece, q = one(np.ascontiguousarray(rgba[y0:y1, x0:x1]))
                report["q"][str(q)] = report["q"].get(str(q), 0) + 1
                parts.append((x0, y0, x1 - x0, y1 - y0, frame_chunks(piece)))
            data = assemble_animation(width, height, parts)
    # The file as a whole: same canvas and frame count; masks bit-exact; every
    # frame keeps the PNG's covered pixels.
    back = decoded_frames(data)
    if len(back) != len(frames):
        raise RuntimeError(f"{len(back)} frames back, {len(frames)} in")
    for i, (a, b) in enumerate(zip(frames, back)):
        if a.shape != b.shape:
            raise RuntimeError(f"frame {i} canvas {b.shape} != {a.shape}")
        if mask and not np.array_equal(a, b):
            raise RuntimeError(f"mask frame {i} not bit-exact")
        if not np.array_equal(a[..., 3] >= 128, b[..., 3] >= 128):
            raise RuntimeError(f"frame {i} coverage changed")
    part = dst + ".part"
    with open(part, "wb") as f:
        f.write(data)
    os.replace(part, dst)
    report["webp"] = len(data)
    report["min_score"] = min(scores) if scores else None
    return report


def job(args):
    src, dst, threshold = args
    try:
        return convert(src, dst, threshold)
    except Exception as error:  # reported; the run goes on
        return {"src": src, "error": repr(error)}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("src")
    parser.add_argument("out")
    parser.add_argument("--report", help="append a JSON line per picture to this file")
    parser.add_argument("--jobs", type=int, default=os.cpu_count())
    parser.add_argument("--threshold", type=float, default=90.0)
    parser.add_argument("--only", help="file of paths relative to SRC to convert (sample runs)")
    a = parser.parse_args()
    src_root = os.path.abspath(a.src)
    out_root = os.path.abspath(a.out)
    try:
        if os.path.commonpath([src_root, out_root]) == src_root:
            parser.error("OUT must not be SRC or inside SRC")
    except ValueError:
        pass
    only = None
    if a.only:
        with open(a.only) as f:
            only = {os.path.normpath(l.strip()) for l in f if l.strip()}
    work = []
    planned_webp: set[str] = set()
    copies = []
    for dirpath, _dirs, files in os.walk(src_root):
        rel_dir = os.path.relpath(dirpath, src_root)
        os.makedirs(os.path.join(out_root, rel_dir), exist_ok=True)
        for name in sorted(files):
            if name == ".DS_Store":
                continue
            src = os.path.join(dirpath, name)
            if os.path.islink(src):
                print("skipping symbolic link", src, flush=True)
                continue
            rel = os.path.normpath(os.path.join(rel_dir, name))
            if only is not None and rel not in only:
                continue
            if name.lower().endswith(".png"):
                dst = os.path.join(out_root, rel)[: -len(".png")] + ".webp"
                key = os.path.normcase(dst)
                if key in planned_webp:
                    continue
                planned_webp.add(key)
                if not os.path.exists(dst):
                    work.append((src, dst, a.threshold))
            else:
                dst = os.path.join(out_root, rel)
                copies.append((src, dst))
    for src, dst in copies:
        if os.path.normcase(dst) in planned_webp:
            continue
        if not os.path.exists(dst):
            shutil.copy2(src, dst)
    errors = 0
    work.sort(key=lambda w: -os.path.getsize(w[0]))  # big first: no long tail
    print(f"{len(work)} pictures to convert", flush=True)
    log = open(a.report, "a") if a.report else None
    with Pool(a.jobs) as pool:
        for done, report in enumerate(pool.imap_unordered(job, work, chunksize=1), 1):
            if log is not None:
                log.write(json.dumps(report) + "\n")
                log.flush()
            if "error" in report:
                errors += 1
                print("ERROR", report["src"], report["error"], flush=True)
            if done % 200 == 0:
                print(f"{done}/{len(work)}", flush=True)
    if log is not None:
        log.close()
    print(f"done, {errors} errors", flush=True)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
