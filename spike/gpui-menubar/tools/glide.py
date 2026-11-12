import ctypes, ctypes.util, time, sys
cg = ctypes.CDLL(ctypes.util.find_library("ApplicationServices"))
class P(ctypes.Structure): _fields_=[("x",ctypes.c_double),("y",ctypes.c_double)]
cg.CGEventCreateMouseEvent.restype = ctypes.c_void_p
cg.CGEventCreateMouseEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, P, ctypes.c_uint32]
cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
def mv(x,y): cg.CGEventPost(0, cg.CGEventCreateMouseEvent(None,5,P(x,y),0))
x0,y0,x1,y1 = map(float, sys.argv[1:5]); n=30
for i in range(n+1): mv(x0+(x1-x0)*i/n, y0+(y1-y0)*i/n); time.sleep(0.02)
