"""A battlefield with a castle for the siege benches (`castle_*.py`): not a bench itself.

The geometry of the field (34db60), its cells (183560), the lists of what stands in a cell
(163870, 163910, 183720) and round footprints (1fc340) are the exe's own. Objects are fixtures
with the fields and virtual answers the executed functions read. Supplied in every bench:
- dynamic_cast (8ed444) answers by the kind a fixture object was made with;
- the footprint cache (1fc590, a std::map) returns footprints built by the real 1fc340;
- registering destructors of lazy statics (atexit, 4ed013) does nothing.
"""
import importlib.util
import struct
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import UC_X86_REG_EAX, UC_X86_REG_ECX, UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('h4_reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

BASE = reference.BASE
ROWS = 102
MAX_SIZE = 17
GATE, TOWER, WALL = 0x22, 0x23, 0x24
# What a dynamic_cast is asked for, by the address of the RTTI type.
OBSTACLE_TYPE, CREATURE_TYPE = 0xa592d8, 0xa583a8
BIG_ARENA, BIG_ARENA_SIZE = 0x10000000, 0x8000000

_service = reference.Original.service
ACTIVE = []


def service(self, uc, address, size, user):
    """dynamic_cast is one of compare.py's guarded services: the active bench answers it."""
    if address == 0x8ed444 and ACTIVE:
        return ACTIVE[0].guarded(ACTIVE[0].cast)
    if address == 0x8643a0 and ACTIVE:
        return None  # the record of a spell: the bench that needs it has a hook of its own
    return _service(self, uc, address, size, user)


reference.Original.service = service


class SiegeBench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.uc = self.o.uc
        self.uc.mem_map(BIG_ARENA, BIG_ARENA_SIZE)
        reference.ARENA, reference.ARENA_SIZE = BIG_ARENA, BIG_ARENA_SIZE
        self.o.arena_next = BIG_ARENA
        ACTIVE[:] = [self]
        self.error = None
        self.returned = None
        self.kinds = {}
        self.stubs = {}
        self.code = self.alloc(0x10000)
        self.code_next = self.code
        self.footprints = self.alloc(0x100 * MAX_SIZE)
        for size in range(MAX_SIZE):
            self.o.call(0x1fc340, (size,), this=self.footprints + 0x100 * size)
        self.hook(0x1fc590, lambda this, arg: self.footprint(arg(1)), pop=0)
        self.hook(0x4ed013, lambda this, arg: 0, pop=0)
        self.o.call(0x208570)  # (1180, 1024), the point the geometry is built for
        self.geometry = self.alloc(0x40)
        self.o.call(0x34db60, (ROWS, 16, 0xaaad38), this=self.geometry)
        table = self.o.read_word(self.o.read_word(self.geometry + 0x14) + 8)
        self.bounds = [struct.unpack('<iii', self.uc.mem_read(table + 12 * x, 12)) for x in range(ROWS)]
        self.count = max(offset + end for offset, _, end in self.bounds)
        self.mark = self.o.arena_next

    # --- plumbing ---------------------------------------------------------
    def alloc(self, size):
        result = self.o.arena_next
        self.o.arena_next += (size + 15) & ~15
        if self.o.arena_next > BIG_ARENA + BIG_ARENA_SIZE:
            raise RuntimeError('fixture arena exhausted')
        self.uc.mem_write(result, bytes(size))
        return result

    def guarded(self, action):
        # An exception escaping a Unicorn hook aborts the process; stop and report instead.
        try:
            return action()
        except Exception as error:  # noqa: BLE001 - reported by `call`
            self.error = error
            return self.uc.emu_stop()

    def hook(self, rva, handler, pop):
        """Replace a function: `handler(this, arg)` returns EAX; arg(1) is the first argument.
        `pop` is how many bytes of arguments the function takes off the stack."""
        def run(uc, address, size, _):
            sp = uc.reg_read(UC_X86_REG_ESP)
            result = self.guarded(lambda: handler(uc.reg_read(UC_X86_REG_ECX), lambda i: self.o.read_word(sp + 4 * i)))
            if self.error is None and not self.stopped:
                self.ret(result, pop)
        self.uc.hook_add(UC_HOOK_CODE, run, begin=BASE + rva, end=BASE + rva)

    def leave_at(self, rva, answer):
        """End the executed function at this address: `call` returns `answer`."""
        def run(uc, address, size, _):
            self.stopped = answer
            uc.emu_stop()
        self.uc.hook_add(UC_HOOK_CODE, run, begin=BASE + rva, end=BASE + rva)

    def ret(self, value, pop):
        sp = self.uc.reg_read(UC_X86_REG_ESP)
        self.uc.reg_write(UC_X86_REG_EAX, (value or 0) & 0xffffffff)
        self.uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        self.uc.reg_write(UC_X86_REG_ESP, sp + 4 + pop)

    stopped = None

    def call(self, rva, args=(), this=0):
        """Run a function to its return, or to a `leave_at`; EAX as an unsigned number."""
        uc = self.uc
        sp = reference.STACK + 0xe000 - 4 * (len(args) + 1)
        uc.mem_write(sp, struct.pack('<%dI' % (len(args) + 1), reference.STOP, *(a & 0xffffffff for a in args)))
        uc.reg_write(UC_X86_REG_ESP, sp)
        uc.reg_write(UC_X86_REG_ECX, this)
        self.o.word(0, 0xffffffff)
        self.error = self.stopped = None
        try:
            uc.emu_start(BASE + rva, reference.STOP)
        except Exception as error:
            raise RuntimeError('{:x} failed at RVA {:x}: {}'.format(
                rva, uc.reg_read(UC_X86_REG_EIP) - BASE, error)) from None
        if self.error:
            raise self.error
        if self.stopped is not None:
            return self.stopped
        if uc.reg_read(UC_X86_REG_EIP) != reference.STOP:
            raise RuntimeError('{:x} did not return'.format(rva))
        return uc.reg_read(UC_X86_REG_EAX)

    def asks(self, rva, args=(), this=0):
        """A function that returns an x86 bool: only AL is its answer."""
        return self.call(rva, args, this) & 0xff

    def answer(self, value, pop=0):
        """A virtual method that returns a constant."""
        key = (value, pop)
        if key not in self.stubs:
            self.stubs[key] = self.code_next
            self.uc.mem_write(self.code_next, b'\xb8' + struct.pack('<I', value & 0xffffffff)
                              + b'\xc2' + struct.pack('<H', pop))
            self.code_next += 16
        return self.stubs[key]

    def asked(self, numbers):
        """A virtual method `bool(number)`: whether the number is one of these."""
        key = frozenset(numbers)
        if key not in self.stubs:
            table = self.code_next
            self.uc.mem_write(table, bytes(int(i in key) for i in range(256)))
            code = table + 256
            self.uc.mem_write(code, b'\x8b\x44\x24\x04\x0f\xb6\x80' + struct.pack('<I', table) + b'\xc2\x04\x00')
            self.code_next = code + 16
            self.stubs[key] = code
        return self.stubs[key]

    def footprint(self, size):
        if not 0 <= size < MAX_SIZE:
            raise RuntimeError('unexpected footprint size {}'.format(size))
        return self.footprints + 0x100 * size

    def cast(self):
        sp = self.uc.reg_read(UC_X86_REG_ESP)
        pointer, wanted = self.o.read_word(sp + 4), self.o.read_word(sp + 16)
        kind = self.kinds.get(pointer)
        if kind is None or wanted not in (OBSTACLE_TYPE, CREATURE_TYPE):
            raise RuntimeError('unexpected dynamic_cast of {:x} to {:x}'.format(pointer, wanted))
        self.ret(pointer if (kind == 'creature') == (wanted == CREATURE_TYPE) else 0, 0)

    def point(self, *values):
        result = self.alloc(4 * len(values))
        self.uc.mem_write(result, struct.pack('<%di' % len(values), *values))
        return result

    def list_head(self):
        head = self.alloc(16)
        self.o.word(head, head)
        self.o.word(head + 4, head)
        return head

    # --- the field --------------------------------------------------------
    def new_field(self, level):
        """An empty field of grass; whatever was made before is forgotten."""
        self.o.arena_next = self.mark
        self.kinds = {}
        o, uc = self.o, self.uc
        field = self.field = self.alloc(0x600)
        uc.mem_write(field + 0x68, bytes(uc.mem_read(self.geometry, 0x14 + 4)))
        o.word(field + 0x60, level)
        self.cells = self.alloc(self.count * 0x1c)
        heads = self.alloc(self.count * 16)
        # What 183560 leaves, with a list head of its own for each cell.
        image, lists = bytearray(self.count * 0x1c), bytearray(self.count * 16)
        for x, (offset, start, end) in enumerate(self.bounds):
            for y in range(start, end):
                i = offset + y
                struct.pack_into('<BBxxIII', image, i * 0x1c, 1, 0, 0, heads + 16 * i, 0)
                struct.pack_into('<II', lists, 16 * i, heads + 16 * i, heads + 16 * i)
        uc.mem_write(self.cells, bytes(image))
        uc.mem_write(heads, bytes(lists))
        o.word(field + 0x88, self.cells)
        return field

    def on_field(self, x, y):
        return 0 <= x < ROWS and self.bounds[x][1] <= y < self.bounds[x][2]

    def cell(self, x, y):
        if not self.on_field(x, y):
            raise RuntimeError('cell {},{} is off the field'.format(x, y))
        return self.cells + (self.bounds[x][0] + y) * 0x1c

    def cells_with(self, test):
        """The cells for which test(terrain byte, flags) holds."""
        data = bytes(self.uc.mem_read(self.cells, self.count * 0x1c))
        return [(x, y) for x, (offset, start, end) in enumerate(self.bounds) for y in range(start, end)
                if test(data[(offset + y) * 0x1c], data[(offset + y) * 0x1c + 1])]

    def obstacle(self, kind, corner, size, blocks=1, height=0):
        """A piece of a wall, a gate, a tower or scenery, put into the cells of its footprint.
        +0 vtable (+0x10 blocks, +0x48/+0x58/+0x60 marks on the cell, +0x5c passed by),
        +4 references, +8 base (+8 size, +0x10 never moves), +0xc place, +0xa0 model (+0x88 type)."""
        o = self.o
        obj = self.alloc(0x400)
        vt, base, model = obj + 0x200, obj + 0x280, obj + 0x300
        for slot in range(0, 0x80, 4):
            o.word(vt + slot, self.answer(0))
        o.word(vt + 0x10, self.answer(blocks))
        o.word(vt + 0x30, self.answer(height))
        o.word(obj, vt)
        o.word(obj + 4, 1000)
        o.word(obj + 8, base)
        o.word(base + 4, self.answer(0))
        o.word(base + 8, self.answer(size))
        o.word(base + 0xc, self.answer(0))
        o.word(base + 0x10, self.answer(1))
        self.uc.mem_write(obj + 0xc, struct.pack('<iii', corner[0] * 16, corner[1] * 16, 0))
        o.word(obj + 0xa0, model)
        o.word(model + 0x88, kind)
        self.kinds[obj] = 'obstacle'
        self.place(obj, corner, size)
        return obj

    def creature(self, corner, size, alive=1, abilities=(), effects=()):
        """A creature (or hero) of a battle, in the cells of its footprint. +0x98 what it is
        (+0x40 how many are left, +0x68 abilities), +0xe9c its effects (+8)."""
        o = self.o
        obj = self.alloc(0x1400)
        vt, base, traits, virtual, lasting = (obj + k for k in (0x1000, 0x1080, 0x1100, 0x1200, 0x1280))
        for slot in range(0, 0x80, 4):
            o.word(vt + slot, self.answer(0))
        o.word(vt + 0x68, self.answer(0, pop=4))  # told that it has moved
        o.word(vt + 0x10, self.answer(alive))
        o.word(obj, vt)
        o.word(obj + 4, 1000)
        o.word(obj + 8, base)
        o.word(base + 4, self.answer(0))
        o.word(base + 8, self.answer(size))
        o.word(base + 0xc, self.answer(0))
        o.word(base + 0x10, self.answer(0))
        self.uc.mem_write(obj + 0xc, struct.pack('<iii', corner[0] * 16, corner[1] * 16, 0))
        o.word(obj + 0x98, traits)
        o.word(traits + 0x40, self.answer(alive))
        o.word(traits + 0x68, self.asked(abilities))
        o.word(obj + 0x9c, virtual)
        o.word(virtual + 8, 0xe00)
        o.word(obj + 0x9c + 0xe00, lasting)
        o.word(lasting + 8, self.asked(effects))
        o.word(obj + 0xa18, self.field)
        self.kinds[obj] = 'creature'
        self.place(obj, corner, size)
        return obj

    def place(self, obj, corner, size):
        self.call(0x163870, (obj, self.footprint(size), self.point(*corner)), this=self.field)
