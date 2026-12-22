"""Runs CustomLightMode's effect code from mui.dll in Unicorn (x86) on a fake object.
usage: python3 -I driver_fx_emu.py mui.dll layout.xml MODE STEPS [out.json]"""
import sys,struct,json,re
import pefile
from unicorn import *
from unicorn.x86_const import *
dll,xml,mode,steps=sys.argv[1],sys.argv[2],int(sys.argv[3]),int(sys.argv[4])
pe=pefile.PE(dll); base=pe.OPTIONAL_HEADER.ImageBase
uc=Uc(UC_ARCH_X86,UC_MODE_32)
img=bytes(pe.get_memory_mapped_image()); size=(len(img)+0x1fff)&~0xfff
uc.mem_map(base,size); uc.mem_write(base,img)
STUB=0x20000000; uc.mem_map(STUB,0x10000); HEAP=0x30000000; uc.mem_map(HEAP,0x100000); STK=0x40000000; uc.mem_map(STK,0x100000)
imps={}; n=0
for d in pe.DIRECTORY_ENTRY_IMPORT:
    for i in d.imports:
        a=STUB+n*16; n+=1; nm=(i.name or b'?').decode(); imps[a]=nm
        uc.mem_write(i.address,struct.pack('<I',a)); uc.mem_write(a,b'\xc3')
# image base relocation not needed (loaded at preferred base)
rng=[1]
STD={'EnterCriticalSection':4,'LeaveCriticalSection':4}
def hook(u,a,s,_):
    nm=imps.get(a)
    if nm is None: return
    esp=u.reg_read(UC_X86_REG_ESP); ret=struct.unpack('<I',u.mem_read(esp,4))[0]
    pop=0
    if nm in STD: pop=STD[nm]
    elif nm=='srand': rng[0]=struct.unpack('<I',u.mem_read(esp+4,4))[0]
    elif nm=='rand':
        rng[0]=(rng[0]*214013+2531011)&0xffffffff; u.reg_write(UC_X86_REG_EAX,(rng[0]>>16)&0x7fff)
    else: raise SystemExit('import '+nm)
    u.reg_write(UC_X86_REG_ESP,esp+4+pop); u.reg_write(UC_X86_REG_EIP,ret)
uc.hook_add(UC_HOOK_CODE,hook,begin=STUB,end=STUB+0xffff)
END=STUB+0xf000
def call(addr,this,*args):
    esp=STK+0xf0000
    for v in reversed(args): esp-=4; uc.mem_write(esp,struct.pack('<I',v&0xffffffff))
    esp-=4; uc.mem_write(esp,struct.pack('<I',END))
    uc.reg_write(UC_X86_REG_ESP,esp); uc.reg_write(UC_X86_REG_ECX,this)
    uc.emu_start(addr,END)
S=lambda n:next(e.address+base for e in pe.DIRECTORY_ENTRY_EXPORT.symbols if e.name and e.name.startswith(('?'+n+'@CustomLightMode').encode()))
keys=[]
for m in re.finditer(r'<key code="(0x[0-9a-fA-F]+)".*?light_index="(\d+)".*?row_col="(\d+)#(\d+)"',open(xml,encoding='utf-8').read()):
    keys.append((int(m[1],16),int(m[2]),int(m[3]),int(m[4])))
obj=HEAP; items=HEAP+0x8000; vec=HEAP+0x7000; kmap=HEAP+0x6000
w=lambda a,v:uc.mem_write(a,struct.pack('<I',v&0xffffffff)); r=lambda a:struct.unpack('<I',uc.mem_read(a,4))[0]
for i,k in enumerate(keys):
    p=items+i*0x100; w(vec+4*i,p); w(p+4,k[0]); w(p+0x40,mode); w(p+0x48,0xff); w(p+0x4c,1)
w(obj+0x178,vec); w(obj+0x17c,vec+4*len(keys)); w(obj+0x180,vec+4*len(keys))
w(obj+0x1a8,0xff); w(obj+0x1ac,0xf); w(obj+0x250,1); w(obj+0x254,1); w(obj+0x244,0); w(obj+0x248,0x40); w(obj+0x24c,0x80); w(obj+0x214,0)
m=bytearray(1024)
for c,l,ro,co in keys: m[co*8+ro]=c&0xff
# SetKeyMap reads 64 dwords through a stride seen in the disassembly; rep movsd => plain copy
uc.mem_write(kmap,bytes(m)); call(S('SetKeyMap'),obj,kmap,6,17)
out=[]
def snap():
    f=[]
    for i,k in enumerate(keys):
        p=items+i*0x100; c=r(p+0x30); b=r(p+0x48); f.append([k[1],c&255,c>>8&255,c>>16&255,b&0xff])
    return f
print('cols',r(obj+0x35c),r(obj+0x358),'n',r(obj+0xf5c),file=sys.stderr)
out.append(snap())
for _ in range(steps): call(S('UpdateLightEffect'),obj); out.append(snap())
json.dump(out,open(sys.argv[5],'w') if len(sys.argv)>5 else sys.stdout)
