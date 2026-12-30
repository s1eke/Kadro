"""Makes the sound of a film in two languages, as television in Japan has it: every packet
holds two channels that are none of a pair, and has no number for them.

    languages.py join ONE TWO BOTH      makes one stream of two, with a number still
    languages.py unsay WITH WITHOUT     takes that out of a transport stream
"""

import sys


def packets(data):
    at = 0
    while at + 7 <= len(data):
        assert data[at] == 0xFF and data[at + 1] == 0xF1
        end = at + ((data[at + 3] & 3) << 11 | data[at + 4] << 3 | data[at + 5] >> 5)
        yield data[at : at + 7], data[at + 7 : end]
        at = end


def channel(block, number):
    """The one channel of a block, given a number to tell it by. None if there is something else in it."""
    bits = "".join(f"{byte:08b}" for byte in block)
    end = bits.rindex("1") - 2
    assert bits[end : end + 3] == "111"
    return bits[:3] + f"{number:04b}" + bits[7:end] if bits.startswith("000") else None


def join(one, two, both):
    made = bytearray()
    for (head, first), (_, second) in zip(packets(open(one, "rb").read()), packets(open(two, "rb").read())):
        channels = channel(first, 0), channel(second, 1)
        if None in channels:
            continue
        bits = "".join(channels) + "111"
        bits += "0" * (-len(bits) % 8)
        block = int(bits, 2).to_bytes(len(bits) // 8, "big")
        length = len(block) + 7
        head = bytearray(head)
        head[2] &= ~1
        head[3] = 0x80 | head[3] & 0x3C | length >> 11
        head[4] = length >> 3 & 0xFF
        head[5] = (length & 7) << 5 | head[5] & 0x1F
        made += head + block
    open(both, "wb").write(made)


def unsay(path, without):
    film = bytearray(open(path, "rb").read())
    sound, places = None, []
    for at in range(0, len(film), 188):
        stream = (film[at + 1] & 31) << 8 | film[at + 2]
        begins, holds = film[at + 1] & 0x40, film[at + 3] >> 4 & 3
        data = at + 4 + (1 + film[at + 4] if holds & 2 else 0)
        if not holds & 1 or data >= at + 188:
            continue
        if begins and film[data : data + 3] == b"\0\0\1" and 0xC0 <= film[data + 3] < 0xE0:
            sound = stream
            data += 9 + film[data + 8]
        if stream == sound:
            places += range(data, at + 188)
    at = 0
    for head, block in packets(bytes(film[place] for place in places)):
        film[places[at + 2]] &= ~1
        film[places[at + 3]] &= 0x3F
        at += len(head) + len(block)
    open(without, "wb").write(film)


{"join": join, "unsay": unsay}[sys.argv[1]](*sys.argv[2:])
