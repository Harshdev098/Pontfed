#!/usr/bin/env python3
"""Records a command in a pty as an asciinema v2 cast (real timing, real output).
usage: scripts/record.py docs/demo-A.cast scripts/demo.sh A"""
import json, os, pty, sys, time

out, cmd = sys.argv[1], sys.argv[2:]
start = time.time()
events = []
pid, fd = pty.fork()
if pid == 0:
    os.environ["TERM"] = "xterm-256color"
    os.execvp(cmd[0], cmd)
while True:
    try:
        data = os.read(fd, 4096)
    except OSError:
        break
    if not data:
        break
    events.append([round(time.time() - start, 3), "o", data.decode("utf8", "replace")])
os.waitpid(pid, 0)
with open(out, "w") as f:
    f.write(json.dumps({"version": 2, "width": 140, "height": 50, "timestamp": int(start),
                        "title": " ".join(cmd), "env": {"SHELL": "/bin/bash", "TERM": "xterm-256color"}}) + "\n")
    for e in events:
        f.write(json.dumps(e) + "\n")
print(f"wrote {out}: {len(events)} events, {events[-1][0]:.0f}s")
