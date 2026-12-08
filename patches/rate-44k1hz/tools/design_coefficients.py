#!/usr/bin/env python3
"""Generate the patch's symmetric, exact-phase delta-packed Q15 FIR coefficient banks."""

import argparse
import math
from pathlib import Path
import struct

TAPS = 56
BETA = 5.4


def i0(value):
    term = total = 1.0
    for k in range(1, 30):
        term *= (value / (2 * k)) ** 2
        total += term
    return total


def bank(input_hz, cutoff_hz, phases):
    norm = i0(BETA)
    omega = math.tau * cutoff_hz / input_hz
    values = bytearray()
    previous = [0] * TAPS
    # Delay = (TAPS - 2) / 2 + p/phases samples from the newest input.
    # The phase 1-p has the same coefficients in reverse tap order.
    for p in range(phases // 2 + 1):
        center = (TAPS - 2) / 2 + p / phases
        weights = []
        for k in range(TAPS):
            x = k - center
            window = i0(BETA * math.sqrt(max(0, 1 - (2 * x / TAPS) ** 2))) / norm
            sinc = math.sin(omega * x) / x if x else omega
            weights.append(window * sinc)
        total = sum(weights)
        row = [round(32768 * weight / total) for weight in weights]
        if p == 0:
            values += struct.pack(f"<{TAPS}h", *row)
        else:
            for before, after in zip(previous, row, strict=True):
                delta = after - before
                if -127 <= delta <= 127:
                    values.append(delta & 0xff)
                else:
                    values += b"\x80" + struct.pack("<h", after)
        previous = row
    return bytes(values)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--check", action="store_true")
    args = cli.parse_args()
    src = Path(__file__).resolve().parents[1] / "src" / "usb_host"
    for name, fs, fc, phases in [
        ("capture", 48000, 20600, 147),
        ("playback", 44100, 21000, 160),
    ]:
        path = src / f"{name}-coefficients.q15"
        result = bank(fs, fc, phases)
        if args.check:
            if not path.is_file() or path.read_bytes() != result:
                raise SystemExit(f"{path.name} is stale")
        else:
            path.write_bytes(result)


if __name__ == "__main__":
    main()
