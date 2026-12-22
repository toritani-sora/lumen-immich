"""Test photos with a known answer: python pairs.py OUT PHOTO... [--iso 3200 12800 51200] [--size 3000]

Takes the middle of low-ISO Bayer RAWs, adds the noise of higher ISOs to the sensor
values and writes DNGs with the camera's colours: NAME_clean.dng and NAME_iso12800.dng.
Develop both with the same settings and compare the results.
"""
import argparse, struct
from pathlib import Path

import numpy as np
import rawpy

BLACK, WHITE = 512, 16383
SIZES = {1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 10: 8}


def dng(path, cells, neutral, matrix):
    """An uncompressed DNG of an RGGB mosaic. `matrix` takes XYZ to camera colours."""
    h, w = cells.shape
    ratio = lambda values: [x for v in values for x in (round(float(v) * 10000), 10000)]
    tags = [
        (254, 4, [0]), (256, 4, [w]), (257, 4, [h]), (258, 3, [16]), (259, 3, [1]), (262, 3, [32803]),
        (271, 2, b"Lumen\0"), (272, 2, b"Test\0"), (273, 4, [0]), (274, 3, [1]), (277, 3, [1]), (278, 4, [h]),
        (279, 4, [2 * h * w]), (284, 3, [1]), (33421, 3, [2, 2]), (33422, 1, bytes([0, 1, 1, 2])),
        (50706, 1, bytes([1, 4, 0, 0])), (50707, 1, bytes([1, 1, 0, 0])), (50708, 2, b"Lumen Test\0"),
        (50714, 4, [BLACK]), (50717, 4, [WHITE]), (50721, 10, ratio(np.ravel(matrix))), (50728, 5, ratio(neutral)),
        (50778, 3, [21]),
    ]  # fmt: skip

    def packed(kind, values):
        if kind in (1, 2):
            return bytes(values)
        return struct.pack(f"<{len(values)}{ {3: 'H', 4: 'I', 5: 'I', 10: 'i'}[kind] }", *values)

    even = lambda b: b + b"\0" * (len(b) % 2)
    at = 8 + 2 + 12 * len(tags) + 4
    pixels = at + sum(len(even(b)) for b in (packed(k, v) for _, k, v in tags) if len(b) > 4)
    entries, extra = b"", b""
    for tag, kind, values in tags:
        b = packed(kind, [pixels] if tag == 273 else values)
        entries += struct.pack("<HHI", tag, kind, len(b) // SIZES[kind])
        if len(b) > 4:
            entries += struct.pack("<I", at + len(extra))
            extra += even(b)
        else:
            entries += b.ljust(4, b"\0")
    head = b"II*\0" + struct.pack("<IH", 8, len(tags))
    Path(path).write_bytes(head + entries + b"\0" * 4 + extra + cells.astype("<u2").tobytes())


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out", type=Path)
    p.add_argument("photos", nargs="+", type=Path)
    p.add_argument("--iso", nargs="+", type=int, default=[3200, 12800, 51200])
    p.add_argument("--size", type=int, default=3000)
    a = p.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    for i, photo in enumerate(a.photos):
        with rawpy.imread(str(photo)) as raw:
            colours, cells = raw.raw_colors_visible, raw.raw_image_visible.astype(np.float64)
            # Start on a red cell of a pattern R G / G B.
            y, x = next((y, x) for y in (0, 1) for x in (0, 1) if colours[y, x] == 0 and colours[y + 1, x + 1] == 2)
            black = np.array(raw.black_level_per_channel, np.float64)[colours]
            z = ((cells - black) / (raw.white_level - black))[y:, x:]
            wb, matrix = np.array(raw.camera_whitebalance[:3]), raw.rgb_xyz_matrix[:3]
        h, w = (min(n, a.size) // 2 * 2 for n in z.shape)
        top, left = ((z.shape[k] - n) // 4 * 2 for k, n in enumerate((h, w)))
        z = z[top : top + h, left : left + w].clip(0, 1)
        write = lambda name, v: dng(
            a.out / f"{photo.stem}_{name}.dng", np.clip(np.round(v * (WHITE - BLACK) + BLACK), 0, WHITE), wb[1] / wb, matrix
        )
        write("clean", z)
        rng = np.random.default_rng(i)
        for iso in a.iso:
            # The signal of one electron, and 2 electrons of read noise, as in noise.py.
            gain = 5e-6 * iso / 25
            write(f"iso{iso}", (rng.poisson(z / gain) + rng.normal(0, 2, z.shape)) * gain)
        print(photo.name, f"{w} x {h}")


if __name__ == "__main__":
    main()
