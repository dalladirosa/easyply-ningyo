#!/usr/bin/env python3
"""Dev only: left-click once at screen point X Y (points, top-left origin).

Usage: click_at.py X Y --within RX RY RW RH
       click_at.py --selftest

The click goes through the HID event tap (CGEventPost), so it lands on whatever window is
under the point. The caller MUST have just confirmed with a screenshot that the ningyo popover
covers the rectangle RX RY RW RH; the script refuses any point outside that rectangle.
"""
import math
import sys


class Refused(Exception):
    pass


def number(text, name):
    try:
        value = float(text)
    except ValueError:
        raise Refused(f"{name} is not a number: {text!r}")
    if not math.isfinite(value) or value < 0:
        raise Refused(f"{name} must be finite and non-negative, got {text!r}")
    return value


def parse(argv):
    """Returns (x, y) or raises Refused."""
    if len(argv) != 7 or argv[2] != "--within":
        raise Refused("usage: click_at.py X Y --within RX RY RW RH")
    x, y = number(argv[0], "X"), number(argv[1], "Y")
    rx, ry, rw, rh = (number(v, n) for v, n in zip(argv[3:], ("RX", "RY", "RW", "RH")))
    if rw <= 0 or rh <= 0:
        raise Refused("the --within rectangle must have a positive size")
    if not (rx <= x <= rx + rw and ry <= y <= ry + rh):
        raise Refused(f"point ({x}, {y}) is outside the --within rectangle")
    return x, y


def click(x, y):
    import ctypes
    import ctypes.util
    import time

    class CGPoint(ctypes.Structure):
        _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]

    cg = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreGraphics"))
    cf = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreFoundation"))
    cg.CGEventCreateMouseEvent.restype = ctypes.c_void_p
    cg.CGEventCreateMouseEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, CGPoint, ctypes.c_uint32]
    cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
    cf.CFRelease.argtypes = [ctypes.c_void_p]
    left_down, left_up, hid_tap = 1, 2, 0
    for kind in (left_down, left_up):
        event = cg.CGEventCreateMouseEvent(None, kind, CGPoint(x, y), 0)
        if not event:
            raise Refused("cannot create mouse event")
        cg.CGEventPost(hid_tap, event)
        cf.CFRelease(event)
        time.sleep(0.05)


def selftest():
    within = ["--within", "500", "40", "720", "500"]
    assert parse(["1005", "132", *within]) == (1005.0, 132.0)
    for bad in (
        ["1005", "132"],
        ["nan", "132", *within],
        ["inf", "132", *within],
        ["-1", "132", *within],
        ["abc", "132", *within],
        ["100", "132", *within],  # left of the rectangle
        ["1005", "600", *within],  # below it
        ["1005", "132", "--within", "500", "40", "0", "500"],
    ):
        try:
            parse(bad)
        except Refused:
            continue
        raise AssertionError(f"accepted {bad}")
    print("click_at selftest ok (no events posted)")


def main(argv):
    if argv == ["--selftest"]:
        selftest()
        return
    try:
        click(*parse(argv))
    except Refused as e:
        sys.exit(f"click_at: refused: {e}")


if __name__ == "__main__":
    main(sys.argv[1:])
