"""Regression check for fractional-scale plugin dialogs.

Open a disposable design with an existing profile operation. Enter the CAM
workspace and double-click the operation to open its Tool page. Run this test with a connected
SolidCraft control client, or specify its port and SOLIDCRAFT_CONTROL_TOKEN.
The test sends only ui.move, ui.at and ui.handles. It does not click or edit.
"""
import json
import os
import socket
import sys
import time

FIELDS = (
    "dialog:title", "dialog:close", "dialog:row:Operation", "dialog:Operation",
    "dialog:Setup", "dialog:Name", "dialog:Cutter", "dialog:ok",
)


def verify(call):
    x, y = call("ui.at", handle="dialog:Operation")
    edge, _ = call("ui.at", handle="dialog:close")
    # Include the window edge, popup trigger, labels, scroll gutter, and
    # motion across an empty portion of the viewport. Hold still at the end.
    sweeps = [
        (650, 450, 12), (x, y, 28), (x - 0.15, y + 32, 28),
        (x - 155, y, 24), (x - 45, y + 185, 30), (x, y + 322, 34),
        (x, y + 322, 14), (650, 500, 14), (edge + 8, y + 155, 24),
    ]
    positions = []
    for group, (left, top, frames) in enumerate(sweeps):
        for frame in range(frames):
            if group != 6:
                call("ui.move", x=left + frame % 9 - 4, y=top + frame % 5)
            elif not frame:
                call("ui.move", x=left, y=top)
            coords = {v["name"]: v["x"] for v in call("ui.handles", prefix="dialog:")}
            positions.append([coords[name] for name in FIELDS])
            time.sleep(0.005)
    movement = dict(zip(FIELDS, (round(max(c) - min(c), 4) for c in zip(*positions))))
    print(f"{len(positions)} samples. Horizontal movement in UI points")
    print(json.dumps(movement, indent=2))
    if max(movement.values()) > 0.05:
        raise AssertionError("The editor moved while hovering")
    return movement


def main():
    token = os.environ["SOLIDCRAFT_CONTROL_TOKEN"]
    with socket.create_connection(("127.0.0.1", int(sys.argv[1])), timeout=10) as link:
        with link.makefile(encoding="utf-8") as replies:
            def call(method, **params):
                query = dict(id=1, token=token, method=method, params=params)
                link.sendall((json.dumps(query) + "\n").encode())
                response = json.loads(replies.readline())
                if not response["ok"]:
                    raise RuntimeError(response["error"])
                return response["result"]

            verify(call)


if __name__ == "__main__":
    main()
