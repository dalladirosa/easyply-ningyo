#!/usr/bin/env python3
"""Dev only: type TEXT into the running career-island binary, then optionally press Return.

Usage: type_text.py PID TEXT [--return]
       type_text.py --selftest

Events go to PID only (CGEventPostToPid), never to the frontmost app, and the script refuses
any PID whose process is not `career-island`.
"""
import os
import subprocess
import sys

TARGET = "career-island"
# US layout virtual key codes; the unicode string is set too, so the layout cannot change the text.
DIGITS = {"0": 29, "1": 18, "2": 19, "3": 20, "4": 21, "5": 23, "6": 22, "7": 26, "8": 28, "9": 25, ".": 47}
RETURN = 36


class Refused(Exception):
    pass


def command_name(pid):
    out = subprocess.run(["ps", "-p", str(pid), "-o", "comm="], capture_output=True, text=True)
    return os.path.basename(out.stdout.strip()) if out.returncode == 0 else None


def parse(argv, name_of=command_name):
    """Returns (pid, text, press_return) or raises Refused."""
    if len(argv) not in (2, 3) or (len(argv) == 3 and argv[2] != "--return"):
        raise Refused("usage: type_text.py PID TEXT [--return]")
    if not argv[0].isdigit() or int(argv[0]) <= 0:
        raise Refused(f"PID must be a positive integer, got {argv[0]!r}")
    pid, text = int(argv[0]), argv[1]
    if not text:
        raise Refused("TEXT is empty")
    unknown = sorted({c for c in text if c not in DIGITS})
    if unknown:
        raise Refused(f"unsupported characters: {unknown}")
    name = name_of(pid)
    if name != TARGET:
        raise Refused(f"process {pid} is {name!r}, not {TARGET!r}")
    return pid, text, len(argv) == 3


def post(pid, text, press_return):
    import ctypes
    import ctypes.util
    import time

    cg = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreGraphics"))
    cf = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreFoundation"))
    cg.CGEventCreateKeyboardEvent.restype = ctypes.c_void_p
    cg.CGEventCreateKeyboardEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint16, ctypes.c_bool]
    cg.CGEventKeyboardSetUnicodeString.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_wchar_p]
    cg.CGEventPostToPid.argtypes = [ctypes.c_int, ctypes.c_void_p]
    cf.CFRelease.argtypes = [ctypes.c_void_p]

    def key(code, char):
        for down in (True, False):
            event = cg.CGEventCreateKeyboardEvent(None, code, down)
            if not event:
                raise Refused("cannot create key event")
            cg.CGEventKeyboardSetUnicodeString(event, len(char), char)
            cg.CGEventPostToPid(pid, event)
            cf.CFRelease(event)
            time.sleep(0.03)

    for c in text:
        key(DIGITS[c], c)
    if press_return:
        key(RETURN, "\r")


def selftest():
    fake = {4242: TARGET}.get
    assert parse(["4242", "18000000"], fake) == (4242, "18000000", False)
    assert parse(["4242", "1.5", "--return"], fake) == (4242, "1.5", True)
    for bad in (
        ["0", "1"],
        ["-5", "1"],
        ["abc", "1"],
        ["4242", ""],
        ["4242", "1a"],
        ["4242", "1", "--enter"],
        ["4343", "1"],  # not career-island
    ):
        try:
            parse(bad, fake)
        except Refused:
            continue
        raise AssertionError(f"accepted {bad}")
    # The real lookup: this python process is not career-island.
    try:
        parse([str(os.getpid()), "1"])
        raise AssertionError("accepted own pid")
    except Refused:
        pass
    print("type_text selftest ok (no events posted)")


def main(argv):
    if argv == ["--selftest"]:
        selftest()
        return
    try:
        post(*parse(argv))
    except Refused as e:
        sys.exit(f"type_text: refused: {e}")


if __name__ == "__main__":
    main(sys.argv[1:])
