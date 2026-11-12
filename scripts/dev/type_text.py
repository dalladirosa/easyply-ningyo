#!/usr/bin/env python3
"""Dev only: type TEXT into one process, then optionally press Return.

Usage: type_text.py PID TEXT [--return]
Events go to PID only (CGEventPostToPid), never to the frontmost app.
"""
import ctypes
import ctypes.util
import sys
import time

cg = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreGraphics"))
cf = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreFoundation"))
cg.CGEventCreateKeyboardEvent.restype = ctypes.c_void_p
cg.CGEventCreateKeyboardEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint16, ctypes.c_bool]
cg.CGEventKeyboardSetUnicodeString.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_wchar_p]
cg.CGEventPostToPid.argtypes = [ctypes.c_int, ctypes.c_void_p]
cf.CFRelease.argtypes = [ctypes.c_void_p]

# US layout virtual key codes; the unicode string is set too, so the layout cannot change the text.
DIGITS = {"0": 29, "1": 18, "2": 19, "3": 20, "4": 21, "5": 23, "6": 22, "7": 26, "8": 28, "9": 25, ".": 47}
RETURN = 36


def key(pid, code, char=None):
    for down in (True, False):
        event = cg.CGEventCreateKeyboardEvent(None, code, down)
        if not event:
            sys.exit("cannot create key event")
        if char:
            cg.CGEventKeyboardSetUnicodeString(event, len(char), char)
        cg.CGEventPostToPid(pid, event)
        cf.CFRelease(event)
        time.sleep(0.03)


def main():
    if len(sys.argv) not in (3, 4) or (len(sys.argv) == 4 and sys.argv[3] != "--return"):
        sys.exit(__doc__)
    pid, text = int(sys.argv[1]), sys.argv[2]
    unknown = [c for c in text if c not in DIGITS]
    if unknown:
        sys.exit(f"unsupported characters: {unknown}")
    for c in text:
        key(pid, DIGITS[c], c)
    if len(sys.argv) == 4:
        key(pid, RETURN, "\r")


main()
