#!/usr/bin/env python3
"""Dev only: left-click once at screen point X Y (points, top-left origin).

Usage: click_at.py X Y
Only use it after a screenshot shows the ningyo popover under that point.
"""
import ctypes
import ctypes.util
import sys
import time

cg = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreGraphics"))


class CGPoint(ctypes.Structure):
    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]


cg.CGEventCreateMouseEvent.restype = ctypes.c_void_p
cg.CGEventCreateMouseEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, CGPoint, ctypes.c_uint32]
cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
cg.CFRelease = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreFoundation")).CFRelease
cg.CFRelease.argtypes = [ctypes.c_void_p]

LEFT_DOWN, LEFT_UP, HID_TAP = 1, 2, 0


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    point = CGPoint(float(sys.argv[1]), float(sys.argv[2]))
    for kind in (LEFT_DOWN, LEFT_UP):
        event = cg.CGEventCreateMouseEvent(None, kind, point, 0)
        if not event:
            sys.exit("cannot create mouse event")
        cg.CGEventPost(HID_TAP, event)
        cg.CFRelease(event)
        time.sleep(0.05)


main()
