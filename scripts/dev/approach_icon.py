import ctypes, ctypes.util, sys, time
cg = ctypes.CDLL(ctypes.util.find_library("ApplicationServices"))
class P(ctypes.Structure): _fields_=[("x",ctypes.c_double),("y",ctypes.c_double)]
cg.CGEventCreateMouseEvent.restype = ctypes.c_void_p
cg.CGEventCreateMouseEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, P, ctypes.c_uint32]
cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
def move(x,y):
    cg.CGEventPost(0, cg.CGEventCreateMouseEvent(None, 5, P(x,y), 0))
x, y = float(sys.argv[1]), float(sys.argv[2])
for i in range(40):            # slow approach from 160pt below
    move(x, y+160-4*i); time.sleep(0.02)
for i in range(10):            # then wiggle on the icon
    move(x+(i%3)-1, y); time.sleep(0.05)
