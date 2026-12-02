"""Exercise the installed, previously Defender-scanned mGBA core with original test ROMs.

No commercial games or BIOS files are used. This tests emulated input registers,
not a physical controller, keyboard event delivery, or commercial compatibility.
Usage: python scripts/test-handheld-cores.py local/cores/mgba_libretro.dll
"""
import ctypes as c
import json
from pathlib import Path
import struct
import sys
import tempfile


def rom(system):
    data = bytearray(32768)
    if system in ("gb", "gbc"):
        data[0x100:0x104] = bytes.fromhex("00 c3 50 01")
        # The cartridge identification logo is hardware header data.
        data[0x104:0x134] = bytes.fromhex(
            "ce ed 66 66 cc 0d 00 0b 03 73 00 83 00 0c 00 0d"
            "00 08 11 1f 88 89 00 0e dc cc 6e e6 dd dd d9 99"
            "bb bb 67 63 6e 0e ec cc dd dc 99 9f bb b9 33 3e")
        data[0x134:0x13c] = b"MCPADCHK"
        data[0x143] = 0x80 if system == "gbc" else 0
        data[0x14d] = (-sum(data[0x134:0x14d]) - 25) & 255
        # DI; select direction row -> C000; button row -> C001; repeat.
        code = bytes.fromhex("f3 3e 20 e0 00 f0 00 ea 00 c0 3e 10 e0 00 f0 00 ea 01 c0 c3 51 01")
        data[0x150:0x150 + len(code)] = code
        checksum = (sum(data[:0x14e]) + sum(data[0x150:])) & 65535
        data[0x14e:0x150] = struct.pack(">H", checksum)
    else:
        struct.pack_into("<I", data, 0, 0xea00002e)  # branch to ARM code at C0
        data[0xa0:0xac] = b"MCPADCHK    "
        data[0xb2] = 0x96
        data[0xbd] = (-sum(data[0xa0:0xbd]) - 0x19) & 255
        # Read KEYINPUT and store it in EWRAM; repeat. No firmware calls.
        words = [0xe59f0010, 0xe59f1010, 0xe1d020b0, 0xe1c120b0,
                 0xeafffffc, 0xe1a00000, 0x04000130, 0x02000000]
        struct.pack_into("<8I", data, 0xc0, *words)
    return data


def run(core_path):
    core = c.CDLL(str(core_path.resolve()))
    env_type = c.CFUNCTYPE(c.c_bool, c.c_uint, c.c_void_p)
    video_type = c.CFUNCTYPE(None, c.c_void_p, c.c_uint, c.c_uint, c.c_size_t)
    audio_type = c.CFUNCTYPE(None, c.c_int16, c.c_int16)
    batch_type = c.CFUNCTYPE(c.c_size_t, c.c_void_p, c.c_size_t)
    poll_type = c.CFUNCTYPE(None)
    input_type = c.CFUNCTYPE(c.c_int16, c.c_uint, c.c_uint, c.c_uint, c.c_uint)
    pressed = set()
    directory = str(core_path.resolve().parent).encode()

    @env_type
    def env(command, pointer):
        if command in (9, 31):  # system/save directory
            c.cast(pointer, c.POINTER(c.c_char_p))[0] = directory
            return True
        if command == 15:  # no option overrides: use core defaults
            return False
        if command == 17:  # variable update
            c.cast(pointer, c.POINTER(c.c_bool))[0] = False
            return True
        return command in (10, 11, 16, 18)  # pixel format, descriptors/options/support-no-game

    callbacks = [env, video_type(lambda *_: None), audio_type(lambda *_: None),
                 batch_type(lambda _, frames: frames), poll_type(lambda: None),
                 input_type(lambda port, device, index, button: int(port == 0 and device == 1 and index == 0 and button in pressed))]
    for name, callback in zip(("environment", "video_refresh", "audio_sample", "audio_sample_batch", "input_poll", "input_state"), callbacks):
        setter = getattr(core, "retro_set_" + name)
        setter.argtypes = [type(callback)]
        setter(callback)

    class Game(c.Structure):
        _fields_ = [("path", c.c_char_p), ("data", c.c_void_p), ("size", c.c_size_t), ("meta", c.c_char_p)]

    core.retro_load_game.argtypes = [c.POINTER(Game)]
    core.retro_load_game.restype = c.c_bool
    core.retro_get_memory_data.argtypes = [c.c_uint]
    core.retro_get_memory_data.restype = c.c_void_p
    core.retro_get_memory_size.argtypes = [c.c_uint]
    core.retro_get_memory_size.restype = c.c_size_t
    core.retro_init()
    evidence = []
    try:
        with tempfile.TemporaryDirectory(prefix="multiconsole-handheld-") as folder:
            for system in ("gb", "gbc", "gba"):
                content = bytes(rom(system))
                path = Path(folder) / ("input-test." + system)
                path.write_bytes(content)
                buf = c.create_string_buffer(content)
                game = Game(str(path).encode(), c.cast(buf, c.c_void_p), len(content), None)
                if not core.retro_load_game(c.byref(game)):
                    raise RuntimeError(f"{system}: core rejected the original input test ROM")
                try:
                    pressed.clear()
                    core.retro_run()  # mGBA allocates RAM in deferred first-frame setup
                    assert core.retro_get_memory_size(2) >= 2
                    address = core.retro_get_memory_data(2)
                    assert address
                    checks = [(None, 0, 0), (8, 0, 1), (0, 0, 2), (7, 1, 0), (4, 4, 0)]
                    if system == "gba":
                        checks = [(None, 0, 0), (8, 1, 0), (0, 2, 0), (7, 16, 0), (4, 64, 0), (10, 512, 0), (11, 256, 0)]
                    for button, first, second in checks:
                        pressed.clear()
                        if button is not None:
                            pressed.add(button)
                        for _ in range(8):
                            core.retro_run()
                        memory = c.string_at(address, 2)
                        if system == "gba":
                            actual = (~int.from_bytes(memory, "little")) & 0x3ff
                            assert actual == first, (system, button, actual, first)
                        else:
                            actual = ((~memory[0]) & 15, (~memory[1]) & 15)
                            assert actual == (first, second), (system, button, actual, first, second)
                    evidence.append({"system": system, "input_register_checks": len(checks), "passed": True})
                finally:
                    core.retro_unload_game()
    finally:
        core.retro_deinit()
    print(json.dumps(evidence, indent=2))


if __name__ == "__main__":
    run(Path(sys.argv[1]))
