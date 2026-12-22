"""Runs the music palette code of DeviceDriver.exe (0x45D290) in Unicorn.

usage: driver_music_palettes.py DeviceDriver.exe
Prints the colours the 6 key rows and 17 key columns read. Modes that call the
maths library report an error.
"""
import struct
import sys

from unicorn import *
from unicorn.x86_const import *
d=open(sys.argv[1],'rb').read()
pe=struct.unpack_from('<I',d,0x3c)[0];n=struct.unpack_from('<H',d,pe+6)[0];o=pe+24+struct.unpack_from('<H',d,pe+20)[0]
u=Uc(UC_ARCH_X86,UC_MODE_32); u.mem_map(0x400000,0x400000)
for i in range(n):
    vs,va,rs,rp=struct.unpack_from('<IIII',d,o+40*i+8); u.mem_write(0x400000+va,d[rp:rp+min(rs,max(vs,rs))])
u.mem_map(0x10000000,0x200000); u.mem_map(0x20000000,0x100000); u.mem_map(0x30000000,0x1000)
u.reg_write(UC_X86_REG_CR4,u.reg_read(UC_X86_REG_CR4)|0x600)
def run(mode,ang=0.0,br=100):
    obj=0x10000000; out=0x10100000; sp=0x200f0000
    u.mem_write(obj+0x504bc,struct.pack('<f',ang))
    u.mem_write(sp,struct.pack('<IIII',0x30000000,mode,br,out)); u.reg_write(UC_X86_REG_ESP,sp); u.reg_write(UC_X86_REG_ECX,obj)
    u.emu_start(0x45d290,0x30000000,0,5000000)
    return struct.unpack('<16384I',u.mem_read(out,65536))
rows=[7,17,27,37,47,57]; cols=[15*c for c in range(17)]
h=lambda v:'%02X%02X%02X'%(v&255,v>>8&255,v>>16&255)
for m in range(21):
    try:
        c=run(m)
        if len(set(c))==1: print(m,'solid',h(c[0]))
        else:
            print(m,'col0 top..bottom',[h(c[r*256+15]) for r in rows],'| row3',[h(c[37*256+x]) for x in cols])
    except UcError as e: print(m,'err',e,hex(u.reg_read(UC_X86_REG_EIP)))
