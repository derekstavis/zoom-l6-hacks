#!/usr/bin/env python3
"""Prepare and check a short, real-signal l6dbg probe of the native firmware patch."""

import argparse
import array
import json
import math
import statistics
import struct
import sys
import wave
from pathlib import Path

MICROFRAMES_PER_MS = 8
MIXER_HZ = 48000
USB_RATES = (48000, 44100)
CAPTURE_HZ = 731
PLAYBACK_HZ = 1291
PREROLL_HZ = 1499
PREROLL_MS = 120
RECORD_TRIGGER_MS = 230
RECORDING_TONES = {48000: CAPTURE_HZ, 44100: 887}
RECORDING_SPLIT_SECONDS = 4


def prepare(root, model, milliseconds, record=False, during_usb=False):
    frames = milliseconds * MICROFRAMES_PER_MS
    root.mkdir(parents=True, exist_ok=False)
    steps = []

    def toml(value):
        if isinstance(value, dict):
            return "{ " + ", ".join(f"{key} = {toml(item)}" for key, item in value.items()) + " }"
        return json.dumps(value)

    def step(action, **fields):
        steps.append(
            "[[step]]\n"
            + "\n".join(f"{key} = {toml(value)}" for key, value in
                        {"action": action, **fields}.items())
        )

    def wait(ms):
        step("wait", guest_ms=ms)

    def press(control):
        step("press", control=control)

    def control(name, setup, payload=None):
        fields = dict(name=name, setup=setup)
        if payload is not None:
            fields["payload"] = payload
        step("usb-control", **fields)

    def set_rate(rate, name):
        control(name, [33, 1, 0, 1, 0, 40, 4, 0], list(struct.pack("<I", rate)))

    def get_rate(name):
        control(name, [161, 1, 0, 1, 0, 40, 4, 0])

    def alt(rate, enabled):
        for interface, direction in [(1, "playback"), (2, "capture")]:
            name = "open" if enabled else "close"
            control(f"{name}-{direction}-{rate}", [1, 11, int(enabled), 0, interface, 0, 0, 0])

    main_confirm = "ch4-mono" if model == "l6" else "recorder.confirm"
    wait(5000 if model == "l6" else 15000)
    press(main_confirm)
    wait(2000)
    press(main_confirm)
    if model == "l6max":
        wait(5000)
    step("usb-descriptors", name="normal")
    if model == "l6max":
        # The Editor switches L6max to the stereo audio configuration.
        step("usb-midi", name="identity", cable=2, send=[240, 126, 0, 6, 1, 247])
        step("usb-midi", name="global-dump", cable=2, send=[240, 82, 0, 0, 43, 247],
             listen_ms=2000)
        step("usb-midi", name="audio-if-mode", cable=2, send=[240, 82, 0, 0, 49, 24, 1, 247],
             listen_ms=3000)
        step("usb-descriptors", name="audio-if")
    press("mode.level")
    step("encoder", channel=1, steps=32)
    step("encoder", channel=5 if model == "l6" else 7, steps=32)
    if model == "l6":
        press("ch5-usb-1-2")
        wait(500)
    else:
        wait(500)
        press("ch7-mode")

    control("clock-range", [161, 2, 0, 1, 0, 40, 26, 0])
    for rate in USB_RATES:
        if rate != MIXER_HZ:
            set_rate(rate, f"set-{rate}")
        get_rate(f"clock-{rate}")
        offset = RECORDING_SPLIT_SECONDS * 1000 if record and rate != MIXER_HZ else 0
        step("audio-input-transport", command="seek", position_ms=offset)
        step("audio-input-transport", command="play")
        wait(100)
        if record and not during_usb:
            press("rec-record")
            wait(300)
        alt(rate, True)
        packets = root / f"playback-{rate}.bin"
        data = bytearray()
        for frame in range(frames):
            start = frame * rate // 8000
            end = (frame + 1) * rate // 8000
            data += struct.pack("<H", (end - start) * 8)
            for i in range(start, end):
                hz = PREROLL_HZ if during_usb and i * 1000 < rate * PREROLL_MS else PLAYBACK_HZ
                value = round(24576 * math.sin(math.tau * hz * i / rate)) << 8
                data += struct.pack("<ii", value, value)
        packets.write_bytes(data)
        args = dict(frames=frames, input=129, max_in=56)
        if record:
            if during_usb:
                args["press"] = dict(control="rec-record", after_ms=RECORD_TRIGGER_MS)
            step("usb-iso", name=f"capture-{rate}", output=2, out_packets=str(packets), **args)
            if during_usb:
                # Keep recording briefly after the USB burst so the finished
                # WAV is over a second, even though the USB tone is shorter.
                wait(450)
            press("rec-record" if model == "l6" else "rec-play-stop")
            # A card can still contain finalized WAVs in Work briefly after
            # Stop. Leave time for the firmware to publish the whole take.
            wait(2000)
            alt(rate, False)
            get_rate(f"clock-after-recording-{rate}")
            continue
        step("usb-iso", name=f"capture-{rate}", **args)
        step("audio-input-transport", command="pause")
        wait(50)
        step("usb-iso", name=f"duplex-{rate}", output=2, out_packets=str(packets), **args)
        wait(50)
        alt(rate, False)

    set_rate(MIXER_HZ, "restore-48000")
    get_rate("clock-restored")
    wav = root / "input.wav"
    with wave.open(str(wav), "wb") as stream:
        stream.setparams((1, 2, MIXER_HZ, 0, "NONE", "not compressed"))
        def wave_bytes(hz, seconds):
            return b"".join(
                struct.pack("<h", round(120 * math.sin(math.tau * hz * i / MIXER_HZ)))
                for i in range(seconds * MIXER_HZ)
            )
        if record:
            # A different tone proves which SD take belongs to which USB rate
            # independently of the project directory timestamps.
            for rate in USB_RATES:
                stream.writeframes(wave_bytes(RECORDING_TONES[rate], RECORDING_SPLIT_SECONDS))
        else:
            stream.writeframes(wave_bytes(CAPTURE_HZ, milliseconds // 1000 + 2))
    (root / "config.toml").write_text(
        f"version = 1\n\n[emulator.{model}.input_patch]\n1 = {json.dumps(str(wav))}\n"
    )
    (root / "recipe.toml").write_text(
        f'version = 1\nmodel = "{model}"\nwall_timeout_s = 300\n\n'
        + "\n\n".join(steps) + "\n"
    )


def require(predicate, message):
    if not predicate:
        raise SystemExit(message)


def pitch(signal, rate, expected, width):
    size = len(signal)
    weighted = [sample * (0.5 - 0.5 * math.cos(math.tau * i / size))
                for i, sample in enumerate(signal)]
    norm = sum(abs(x) for x in weighted)
    if norm == 0:
        return 0, 0
    def score(hz):
        w = math.tau * hz / rate
        re = sum(x * math.cos(w * i) for i, x in enumerate(weighted))
        im = sum(x * math.sin(w * i) for i, x in enumerate(weighted))
        return math.hypot(re, im) / norm

    best = max(range(expected - width, expected + width + 1), key=score)
    return best, round(score(best), 3)


def dominant_regions(signal, hz, min_peak=200000):
    # A longer run can have analog input and USB output in adjacent windows.
    # Find regions by correlation with the playback tone, not merely by level.
    size = MIXER_HZ // 100
    weights = [0.5 - 0.5 * math.cos(math.tau * i / size) for i in range(size)]
    cos = [w * math.cos(math.tau * hz * i / MIXER_HZ) for i, w in enumerate(weights)]
    sin = [w * math.sin(math.tau * hz * i / MIXER_HZ) for i, w in enumerate(weights)]
    regions = []
    for start in range(0, len(signal) - size + 1, size):
        block = signal[start:start + size]
        if max(map(abs, block)) <= min_peak:
            continue
        norm = sum(abs(x) * w for x, w in zip(block, weights))
        if not norm:
            continue
        real = sum(a * b for a, b in zip(block, cos))
        imag = sum(a * b for a, b in zip(block, sin))
        if math.hypot(real, imag) / norm < 0.6:
            continue
        if regions and start - regions[-1][1] <= size:
            regions[-1][1] = start + size
        else:
            regions.append([start, start + size])
    return regions


def steady_tone(signal, rate, expected):
    # Use the interior of long bursts to exclude endpoint and ring priming.
    trim = rate // 20
    signal = signal[trim:-trim]
    window = rate // 50
    rms = [math.sqrt(sum(x * x for x in signal[i:i + window]) / window)
           for i in range(0, len(signal) - window + 1, window)]
    require(min(rms) >= 0.9 * statistics.median(rms), f"{expected} Hz signal dropped out")
    window = rate // 10
    for i in range(0, len(signal) - window + 1, window):
        hz, strength = pitch(signal[i:i + window], rate, expected, 12)
        require(abs(hz - expected) <= 2 and strength > 0.65,
                f"{expected} Hz tone drifted at sample {i}: {hz} Hz, correlation {strength}")


def read_usb_report(logs):
    report = json.loads((logs / "diagnostic.json").read_text())
    require(report["error"] is None, report["error"])
    events = {e["observation"]["name"]: e for e in report["events"]
              if "name" in e["observation"]}
    for event in events.values():
        obs = event["observation"]
        if obs["action"] == "usb-control":
            require(obs["error"] is None, f'{obs["name"]}: {obs["error"]}')

    def clock(name):
        return bytes(events[name]["observation"]["data"])

    expect_range = struct.pack("<HIIIIII", 2, 48000, 48000, 0, 44100, 44100, 0)
    require(clock("clock-range") == expect_range, "GET_RANGE did not advertise both rates")
    require(clock("clock-restored") == struct.pack("<I", MIXER_HZ), "48 kHz restore failed")

    for rate in USB_RATES:
        require(clock(f"clock-{rate}") == struct.pack("<I", rate), f"{rate} was not selected")
    return report, events, clock


def verify_capture(logs, obs, rate, nframes, expected):
    result = obs["frame_results"]
    require(len(result) == nframes, f"{rate} received the wrong number of microframes")
    lengths = [n for _, n in result if n > 0]
    legal = {48} if rate == MIXER_HZ else {40, 48}
    require(set(lengths) == legal and len(lengths) >= nframes - 2, f"{rate}: wrong USB cadence")
    blob = (logs / obs["capture_file"]).read_bytes()
    require(sum(lengths) == len(blob), f"{rate}: incomplete capture")
    signal = [left for left, _ in struct.iter_unpack("<ii", blob)]
    hz, strength = pitch(signal[:rate // 10], rate, expected, 85)
    require(abs(hz - expected) <= 2 and strength > 0.65,
            f"{rate}: wrong capture pitch ({hz} Hz, correlation {strength})")
    if nframes >= 2400:
        steady_tone(signal, rate, expected)
    return len(signal), hz


def verify(logs, raw):
    report, events, _ = read_usb_report(logs)
    stereo = array.array("i", raw.read_bytes())
    if sys.byteorder != "little":
        stereo.byteswap()
    left = stereo[::2]
    nframes = len(events["capture-48000"]["observation"]["frame_results"])
    seconds = nframes / 8000
    long = seconds >= 0.3
    tones = []
    for start, end in dominant_regions(left, PLAYBACK_HZ):
        duration = (end - start) / MIXER_HZ
        if abs(duration - seconds) <= max(0.02, seconds * 0.05):
            region = left[start:end]
            sample = region[: MIXER_HZ // 10]
            hz, strength = pitch(sample, MIXER_HZ, PLAYBACK_HZ, 120)
            if abs(hz - PLAYBACK_HZ) <= 2 and strength > 0.65:
                require(max(map(abs, region)) < 0x7fff0000, "playback clipped")
                if long:
                    steady_tone(region, MIXER_HZ, PLAYBACK_HZ)
                tones.append((start / MIXER_HZ, hz))
    require(len(tones) == 2, f"expected two isolated {PLAYBACK_HZ} Hz bursts, got {tones}")
    expected_gap = (events["duplex-44100"]["guest_ms"] - events["duplex-48000"]["guest_ms"]) / 1000
    # l6dbg's step clock comes from the separately emulated panel, not SAI.
    require(abs(tones[1][0] - tones[0][0] - expected_gap) < max(0.075, seconds * 0.4),
            "playback bursts do not match USB event timing")

    print(f'{report["model"]} MAIN {report["main_sha256"]}')
    for rate, (position, playback) in zip(USB_RATES, tones, strict=True):
        obs = events[f"capture-{rate}"]["observation"]
        duplex = events[f"duplex-{rate}"]["observation"]["frame_results"]
        require(len(duplex) == nframes and sum(out != 0 for out, _ in duplex) <= 2,
                f"{rate}: too many unsuccessful playback packets")
        count, hz = verify_capture(logs, obs, rate, nframes, CAPTURE_HZ)
        print(f"{rate} Hz USB: {count} capture frames at {hz} Hz, "
              f"SAI playback {playback} Hz at {position:.3f}s")


def read_recorded_wav(path):
    raw = path.read_bytes()
    require(raw[:4] == b"RIFF" and raw[8:12] == b"WAVE", f"{path}: not a RIFF WAVE")
    require(len(raw) == struct.unpack_from("<I", raw, 4)[0] + 8, f"{path}: incomplete RIFF")
    chunks = {}
    pos = 12
    while pos + 8 <= len(raw):
        key, size = struct.unpack_from("<4sI", raw, pos)
        pos += 8
        require(pos + size <= len(raw), f"{path}: truncated {key!r} chunk")
        chunks[key] = raw[pos:pos + size]
        pos += size + (size % 2)
    fmt, channels, rate, _, align, width = struct.unpack_from("<HHIIHH", chunks[b"fmt "])
    require(fmt == 3 and width == 32 and channels in (1, 2) and align == channels * 4,
            f"{path}: not mono or stereo 32-bit float")
    samples = chunks[b"data"]
    require(rate == MIXER_HZ and len(samples) % align == 0 and len(samples) >= rate * align,
            f"{path}: expected at least one second of aligned 48 kHz audio")
    return rate, samples, channels


def verify_recording(logs, recorder):
    report, events, clock = read_usb_report(logs)
    take_files = {}
    for path in sorted(recorder.rglob("*")):
        if path.is_file() and path.suffix.lower() == ".wav":
            take_files.setdefault(path.parent, []).append(path)
    require(len(take_files) == 2, f"expected two SD takes, got {list(take_files)}")
    l6 = report["model"] == "l6"
    tracks_per_take = 7 if l6 else 9
    usb_track = "track05_st" if l6 else "track07_st_01"
    print(f'{report["model"]} MAIN {report["main_sha256"]}')
    for usb_rate, (take, paths) in zip(USB_RATES, sorted(take_files.items()), strict=True):
        hz = RECORDING_TONES[usb_rate]
        require(len(paths) == tracks_per_take, f"{take}: expected {tracks_per_take} WAV files")
        require(clock(f"clock-after-recording-{usb_rate}") == struct.pack("<I", usb_rate),
                f"{usb_rate} changed during the take")
        obs = events[f"capture-{usb_rate}"]["observation"]
        press = obs.get("press")
        if press:
            begin = obs["burst_start_main_ms"]
            end = obs["burst_end_main_ms"]
            require(press["control"] == "rec-record" and press["ack"]["state"] == "applied",
                    "Record key was not acknowledged")
            require(RECORD_TRIGGER_MS <= press["sent_main_ms"] - begin
                    <= press["observed_main_ms"] - begin < end - begin - 350,
                    "Record key was not acknowledged inside the requested USB window")
        count, captured_hz = verify_capture(logs, obs, usb_rate, 8000, hz)
        require(sum(out != 0 for out, _ in obs["frame_results"]) <= 2,
                f"{usb_rate}: too many unsuccessful playback packets")
        for path in paths:
            rate, blob, channels = read_recorded_wav(path)
            if path.stem.lower() in ("track01", "track01_01"):
                require(channels == 1, f"{path}: track 1 should be mono")
                signal = [s for (s,) in struct.iter_unpack("<f", blob)]
                steady_tone(signal, rate, hz)
            elif path.stem.lower() == usb_track:
                require(channels == 2, f"{path}: expected a stereo USB track")
                for lane in range(channels):
                    stream = [frame[lane] for frame in struct.iter_unpack("<ff", blob)]
                    regions = dominant_regions(stream, PLAYBACK_HZ, min_peak=0.0001)
                    require(len(regions) == 1, f"{path}: expected a single USB playback tone")
                    start, end = regions[0]
                    duration = (end - start) / rate
                    if press:
                        markers = dominant_regions(stream, PREROLL_HZ, min_peak=0.0001)
                        require(not any(stop - first >= rate * 3 // 100 for first, stop in markers),
                                f"{path}: found a sustained USB marker sent before Record")
                        require(0.50 <= duration <= 0.86,
                                f"{path}: expected only the latter portion of the USB tone")
                    else:
                        require(0.95 <= duration <= 1.08,
                                f"{path}: expected one second of USB playback")
                    steady_tone(stream[start:end], rate, PLAYBACK_HZ)
        require(sum(path.stem.lower() in ("track01", "track01_01") for path in paths) == 1,
                f"{take}: missing track 1")
        require(sum(path.stem.lower() == usb_track for path in paths) == 1,
                f"{take}: missing USB-routed track")
        print(f"{usb_rate} Hz USB: {count} capture frames at {captured_hz} Hz. "
              f"{take.name}: {len(paths)} files at 48000 Hz, analog {hz} Hz, "
              f"USB {PLAYBACK_HZ} Hz on {usb_track}.")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    sub = cli.add_subparsers(dest="mode", required=True)
    mk = sub.add_parser("prepare")
    mk.add_argument("model", choices=["l6", "l6max"])
    mk.add_argument("root", type=Path)
    window = mk.add_mutually_exclusive_group()
    window.add_argument("--milliseconds", type=int, default=30, choices=range(30, 1001),
                    metavar="30..1000")
    window.add_argument("--record", action="store_true", help="prepare SD takes across one-second USB bursts")
    window.add_argument("--record-during-usb", action="store_true",
                        help="start each SD take partway through a USB burst")
    check = sub.add_parser("verify")
    check.add_argument("logs", type=Path)
    check.add_argument("raw", type=Path)
    sd = sub.add_parser("verify-recording")
    sd.add_argument("logs", type=Path)
    sd.add_argument("recorder", type=Path, help="extracted RECORDER folder")
    args = cli.parse_args()
    if args.mode == "prepare":
        record = args.record or args.record_during_usb
        prepare(args.root.resolve(), args.model, 1000 if record else args.milliseconds,
                record=record, during_usb=args.record_during_usb)
    elif args.mode == "verify":
        verify(args.logs, args.raw)
    else:
        verify_recording(args.logs, args.recorder)


if __name__ == "__main__":
    main()
