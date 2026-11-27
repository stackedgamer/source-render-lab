"""Asks a Source server for its rules (A2S_RULES) and prints sv_downloadurl.

Usage: python3 -I measure/a2s_rules.py <ip> <port>
"""
import socket
import struct
import sys

addr = (sys.argv[1], int(sys.argv[2]))
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.settimeout(4)
s.sendto(b"\xff\xff\xff\xffV\xff\xff\xff\xff", addr)
data = s.recv(65535)
if data[4:5] == b"A":  # challenge
    s.sendto(b"\xff\xff\xff\xffV" + data[5:9], addr)
    data = s.recv(65535)
if data[:4] == b"\xfe\xff\xff\xff":  # split packet: gather all parts
    parts, total = {}, None
    while True:
        _, req_id, total, num, size = struct.unpack("<iiBBh", data[:12])
        parts[num] = data[12:]
        if len(parts) == total:
            break
        data = s.recv(65535)
    data = b"".join(parts[i] for i in range(total))
body = data[5:]
count = struct.unpack("<h", body[:2])[0]
items = body[2:].split(b"\0")
rules = dict(zip(items[0::2], items[1::2]))
print(rules.get(b"sv_downloadurl", b"(no sv_downloadurl)").decode(errors="replace"))
