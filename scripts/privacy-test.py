#!/usr/bin/env python3
"""Nothing leaves a device except to the circle's own devices (ADR-0050, G-680).

Two engines run as the apps run them (`kibiina engine run`, over a pipe), one
as the keeper and one as a phone that joins it. Each sits in its own network
namespace on a pretend home Wi-Fi with a gateway and a name server, so a try to
reach the internet or to look up a name really leaves the device and is seen.
Every packet is captured and checked:

* to the other device: fine,
* broadcast on the room's network: only the 32 byte question that looks for a
  moved keeper (ADR-0052),
* anything else (the gateway, the internet, a name server): a failure,
* no record text, device name, circle name, words or link secret in any packet.

It first sends a few packets that must be caught, so a quiet capture cannot pass
by mistake. It proves nothing about what Android, macOS or Windows themselves
send, or about a real router.

Needs Linux, root, `ip` and `tcpdump`:

    sudo python3 -I scripts/privacy-test.py [path to the kibiina command]
"""

import json
import os
import queue
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HUB_PORT = 8787
ASK_LEN = 32
HOME_NET = ("192.168.77.1", "192.168.77.2", "192.168.77.254")
HOTSPOT = ("10.55.0.7", "10.55.0.23", "10.55.0.254")
CANARIES = [
    "Canarycircle",
    "Canarykeeper",
    "Canaryphone",
    "canary-record-from-the-keeper",
    "canary-record-from-the-phone",
]

PID = os.getpid()
KEEPER, PHONE, GATEWAY = f"kib-k-{PID}", f"kib-p-{PID}", f"kib-g-{PID}"


def run(*args):
    subprocess.run(args, check=True)


def ns(name, *args, **kw):
    return subprocess.run(["ip", "netns", "exec", name, *args], check=True, **kw)


class Network:
    def __init__(self):
        self.addresses = HOME_NET

    def up(self):
        for name in (KEEPER, PHONE, GATEWAY):
            run("ip", "netns", "add", name)
            run("ip", "-n", name, "link", "set", "lo", "up")
        run("ip", "-n", GATEWAY, "link", "add", "br0", "type", "bridge")
        for name, port in ((KEEPER, "vk"), (PHONE, "vp")):
            run("ip", "link", "add", "wlan0", "netns", name, "type", "veth",
                "peer", "name", port, "netns", GATEWAY)
            run("ip", "-n", GATEWAY, "link", "set", port, "master", "br0")
            run("ip", "-n", GATEWAY, "link", "set", port, "up")
            run("ip", "-n", name, "link", "set", "wlan0", "up")
        run("ip", "-n", GATEWAY, "link", "set", "br0", "up")
        # A router, as at home: it answers when there is no way to an address.
        # Set here because a new namespace takes it from the machine (G-689).
        ns(GATEWAY, "sh", "-c", "echo 1 > /proc/sys/net/ipv4/ip_forward")
        self.move(HOME_NET)

    def move(self, addresses):
        """Both devices and the gateway onto another network."""
        self.addresses = addresses
        keeper, phone, gateway = addresses
        for name, dev, ip in ((KEEPER, "wlan0", keeper), (PHONE, "wlan0", phone),
                              (GATEWAY, "br0", gateway)):
            run("ip", "-n", name, "-4", "addr", "flush", "dev", dev)
            run("ip", "-n", name, "addr", "add", f"{ip}/24", "broadcast", "+", "dev", dev)
        for name in (KEEPER, PHONE):
            run("ip", "-n", name, "route", "add", "default", "via", gateway)
            # A name server, so that a lookup is a packet we can see.
            etc = Path("/etc/netns") / name
            etc.mkdir(parents=True, exist_ok=True)
            (etc / "resolv.conf").write_text(f"nameserver {gateway}\n")

    def down(self):
        for name in (KEEPER, PHONE, GATEWAY):
            subprocess.run(["ip", "netns", "del", name], stderr=subprocess.DEVNULL)
            shutil.rmtree(Path("/etc/netns") / name, ignore_errors=True)


class Capture:
    def __init__(self, folder, label):
        self.files, self.procs = [], []
        for name, role in ((KEEPER, "keeper"), (PHONE, "phone")):
            for dev in ("wlan0", "lo"):
                path = folder / f"{label}-{role}-{dev}.pcap"
                proc = subprocess.Popen(
                    ["ip", "netns", "exec", name, "tcpdump", "-i", dev, "-n", "-s", "0",
                     "-U", "--immediate-mode", "-Z", "root", "-w", str(path)],
                    stderr=subprocess.PIPE, text=True)
                # "listening on" means nothing sent from now on is missed.
                while True:
                    line = proc.stderr.readline()
                    if "listening on" in line:
                        break
                    if not line:
                        raise SystemExit(f"tcpdump did not start on {role} {dev}")
                self.files.append((role, dev, path))
                self.procs.append(proc)

    def stop(self):
        time.sleep(1)
        for p in self.procs:
            p.terminate()
        for p in self.procs:
            p.wait(timeout=10)


def packets(path):
    data = path.read_bytes()
    if len(data) < 24:
        return
    magic = struct.unpack("<I", data[:4])[0]
    if magic not in (0xA1B2C3D4, 0xA1B23C4D):
        raise SystemExit(f"{path}: not a capture this reads")
    if struct.unpack("<I", data[20:24])[0] != 1:
        raise SystemExit(f"{path}: not an Ethernet capture")
    at = 24
    while at + 16 <= len(data):
        _, _, n, full = struct.unpack("<IIII", data[at:at + 16])
        if n != full:
            raise SystemExit(f"{path}: a packet was cut short")
        yield data[at + 16:at + 16 + n]
        at += 16 + n


def parse(frame):
    """(kind, source, destination, protocol, source port, destination port, payload)"""
    ethertype = struct.unpack("!H", frame[12:14])[0]
    ip = frame[14:]
    if ethertype == 0x0806:
        return ("arp", None, None, None, None, None, b"")
    if ethertype == 0x0800:
        ihl = (ip[0] & 15) * 4
        total = struct.unpack("!H", ip[2:4])[0]
        proto, body = ip[9], ip[ihl:total]
        src, dst = socket.inet_ntoa(ip[12:16]), socket.inet_ntoa(ip[16:20])
    elif ethertype == 0x86DD:
        length = struct.unpack("!H", ip[4:6])[0]
        proto, body = ip[6], ip[40:40 + length]
        if proto == 0 and body:  # hop by hop, as MLD reports carry
            proto, body = body[0], body[(body[1] + 1) * 8:]
        src = socket.inet_ntop(socket.AF_INET6, ip[8:24])
        dst = socket.inet_ntop(socket.AF_INET6, ip[24:40])
    else:
        return ("other", None, None, ethertype, None, None, b"")
    sport = dport = None
    payload = body
    if proto in (6, 17) and len(body) >= 8:
        sport, dport = struct.unpack("!HH", body[:4])
        payload = body[(body[12] >> 4) * 4:] if proto == 6 else body[8:]
    return ("ip6" if ethertype == 0x86DD else "ip4", src, dst, proto, sport, dport, payload)


class Addresses:
    """Every address each side has had during a capture."""

    def __init__(self):
        self.of = {"keeper": set(), "phone": set()}
        self.broadcast = {"255.255.255.255"}

    def note(self, net):
        keeper, phone, _ = net.addresses
        self.of["keeper"].add(keeper)
        self.of["phone"].add(phone)
        self.broadcast.add(keeper.rsplit(".", 1)[0] + ".255")


def judge(files, addresses, secrets):
    """Every packet that should not have left, as lines."""
    bad, sent, asks = [], {"keeper": 0, "phone": 0}, 0
    for role, dev, path in files:
        peer = "phone" if role == "keeper" else "keeper"
        for frame in packets(path):
            for secret in secrets:
                if secret in frame:
                    bad.append(f"{role} {dev}: {secret[:40]!r} is readable in a packet")
            kind, src, dst, proto, sport, dport, payload = parse(frame)
            if kind == "arp":
                continue
            if kind == "other":
                bad.append(f"{role} {dev}: a frame of type {proto:#06x}")
                continue
            what = {6: "TCP", 17: "UDP"}.get(proto, f"protocol {proto}")
            line = f"{role} {dev}: {what} {src}:{sport} -> {dst}:{dport}, {len(payload)} bytes"
            if dev == "lo":
                if not (dst.startswith("127.") or dst == "::1"):
                    bad.append(line)
                continue
            if kind == "ip6":
                # The system's own neighbour and group messages.
                if proto == 58 and payload[:1] and payload[0] in (133, 134, 135, 136, 143):
                    continue
                if (dst == "ff02::1" and proto == 17 and dport == HUB_PORT
                        and len(payload) == ASK_LEN):
                    asks += 1
                    continue
                if dst.startswith("fe80:") and proto in (6, 17, 58):
                    continue
                bad.append(line)
                continue
            if src in addresses.of[peer] or dst in addresses.of[role]:
                # Arriving, so it did not leave this device. What the peer sends
                # is checked where it left. A router's "no way there" comes back
                # the same way, after a send to the keeper's old address.
                continue
            if dst in addresses.of[peer]:
                sent[role] += len(payload)
                continue
            if (dst in addresses.broadcast and proto == 17 and dport == HUB_PORT
                    and len(payload) == ASK_LEN):
                asks += 1
                continue
            bad.append(line)
    return bad, sent, asks


class Engine:
    """One engine, driven as an app drives it."""

    def __init__(self, netns, command, home):
        self.log = home.with_suffix(".log")
        self.proc = subprocess.Popen(
            ["ip", "netns", "exec", netns, command, "engine", "run", "--home", str(home)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(self.log, "w"), text=True)
        self.lines = queue.Queue()
        self.events = []
        self.replies = {}
        self.next = 0
        threading.Thread(target=self._read, daemon=True).start()
        self.wait(lambda: self.event("engine.ready"))
        self.ask("engine.unlock", wrap_key=os.urandom(32).hex())
        self.ask("engine.hello", protocol=1, app_version="privacy-test")

    def _read(self):
        for line in self.proc.stdout:
            self.lines.put(json.loads(line))

    def _take(self, timeout):
        try:
            m = self.lines.get(timeout=timeout)
        except queue.Empty:
            return
        if "event" in m:
            self.events.append(m)
        else:
            self.replies[m.get("re")] = m

    def wait(self, ready, seconds=90):
        end = time.time() + seconds
        while True:
            got = ready()
            if got:
                return got
            if time.time() > end or self.proc.poll() is not None:
                raise SystemExit("the engine did not answer in time")
            self._take(0.1)

    def event(self, name):
        return next((e for e in self.events if e["event"] == name), None)

    def send(self, cmd, **params):
        self.next += 1
        self.proc.stdin.write(json.dumps({"v": 1, "id": self.next, "cmd": cmd, "params": params}) + "\n")
        self.proc.stdin.flush()
        return self.next

    def reply(self, number, seconds=120):
        return self.wait(lambda: self.replies.get(number), seconds)

    def ask(self, cmd, may_fail=False, **params):
        r = self.reply(self.send(cmd, **params))
        if r["ok"]:
            return r["result"]
        if may_fail:
            return None
        sys.stderr.write(self.log.read_text()[-3000:])
        raise SystemExit(f"{cmd} failed: {r['error']}")

    def stop(self):
        if self.proc.poll() is None:
            try:
                self.ask("engine.shutdown")
            except (SystemExit, BrokenPipeError):
                pass
            try:
                self.proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self.proc.kill()


def join(keeper, phone):
    """By a scanned code where the engine has it, or by the long codes."""
    invite = keeper.ask("invite.start", may_fail=True, role="writer")
    if invite is None:
        code = phone.ask("join.request_code", device_name="Canaryphone")["join_code"]
        number = keeper.ask("invite.check_code", join_code=code)["check_number"]
        back = keeper.ask("invite.with_code", join_code=code, role="writer", check_number=number)
        phone.ask("join.with_invite", invite_code=back["invite_code"])
        return "long codes"
    scanned = phone.send("join.start", ticket=invite["ticket"], device_name="Canaryphone")
    asked = keeper.wait(lambda: keeper.event("pair.request"))
    phone.wait(lambda: phone.event("pair.check_number"))
    phone.ask("join.confirm", target=scanned, same=True)
    keeper.ask("invite.approve", request_id=asked["params"]["request_id"])
    if not phone.reply(scanned)["ok"]:
        raise SystemExit("the pairing failed")
    return "a scanned code"


def journey(command, work, net, addresses):
    """What two people do with the app in an evening, and the next morning."""
    keeper = Engine(KEEPER, command, work / "keeper")
    phone = Engine(PHONE, command, work / "phone")
    try:
        words = keeper.ask("circle.create", device_name="Canarykeeper",
                           circle_name="Canarycircle")["words"]
        keeper.ask("words.confirmed")
        link = keeper.ask("keeper.start", lan=True)["link"]
        how = join(keeper, phone)
        # The keeper must answer a device it let in a moment ago.
        if not phone.ask("link.set", link=link)["reachable"]:
            raise SystemExit("the keeper did not answer the device it had just let in")
        keeper.ask("records.add", text="canary-record-from-the-keeper")
        phone.ask("records.add", text="canary-record-from-the-phone")
        phone.ask("sync.now")
        keeper.ask("sync.now")
        phone.ask("sync.now")
        phone.ask("doctor.run", keeper=True)
        phone.ask("report.build")
        phone.ask("words.test", words=words)

        # The router restarts, or everyone moves to a phone's hotspot.
        net.move(HOTSPOT)
        addresses.note(net)
        phone.ask("records.add", text="canary-record-from-the-phone after the move")
        phone.wait(lambda: phone.ask("sync.now", may_fail=True) is not None, 120)
        total = keeper.wait(lambda: keeper.ask("records.list", limit=10)["total"] >= 3 and 3, 60)

        # Left alone for a while: background rounds, and nothing else.
        time.sleep(float(os.environ.get("KIBIINA_PRIVACY_IDLE", "75")))
        # The keeper is gone: the phone looks for it, and nowhere far.
        keeper.ask("keeper.stop")
        phone.ask("sync.now", may_fail=True)
        phone.ask("words.test", may_fail=True, words=words)
    finally:
        phone.stop()
        keeper.stop()
    secret_hex = link.split("@")[0].rsplit(":", 1)[1]
    secrets = [c.encode() for c in CANARIES]
    secrets += [secret_hex.encode(), bytes.fromhex(secret_hex)]
    secrets += [" ".join(words[i:i + 3]).encode() for i in range(len(words) - 2)]
    print(f"joined by {how}; {total} records reached the keeper")
    return secrets


def self_test(work, net):
    """Packets that must be caught."""
    addresses = Addresses()
    addresses.note(net)
    capture = Capture(work, "self-test")
    probe = (
        "import socket\n"
        "s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)\n"
        "s.sendto(b'canary-leak', ('203.0.113.9', 443))\n"
        f"s.sendto(b'lookup', ('{net.addresses[2]}', 53))\n"
        "s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)\n"
        f"s.sendto(b'hello room', ('255.255.255.255', {HUB_PORT}))\n"
    )
    ns(PHONE, sys.executable, "-I", "-c", probe)
    capture.stop()
    bad, _, _ = judge(capture.files, addresses, [b"canary-leak"])
    wanted = ["203.0.113.9:443", ":53,", "255.255.255.255", "readable in a packet"]
    missed = [w for w in wanted if not any(w in b for b in bad)]
    if missed:
        raise SystemExit(f"the capture does not catch {missed}: {bad}")


def main():
    command = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/kibiina").resolve()
    if not command.is_file():
        print(f"no kibiina command at {command}: cargo build -p kibiina-cli", file=sys.stderr)
        return 2
    if os.geteuid() != 0 or not shutil.which("ip") or not shutil.which("tcpdump"):
        print("needs root, iproute2 (ip) and tcpdump", file=sys.stderr)
        return 2
    work = Path(tempfile.mkdtemp(prefix="kib-privacy-"))
    net = Network()
    try:
        net.up()
        time.sleep(2)  # IPv6 addresses settle.
        self_test(work, net)
        addresses = Addresses()
        addresses.note(net)
        capture = Capture(work, "app")
        try:
            secrets = journey(str(command), work, net, addresses)
        finally:
            capture.stop()
        bad, sent, asks = judge(capture.files, addresses, secrets)
        print(f"sent to the other device: keeper {sent['keeper']} bytes, phone {sent['phone']} bytes; "
              f"{asks} questions broadcast to find a moved keeper")
        if not (sent["keeper"] and sent["phone"] and asks):
            bad.append("the capture saw too little to prove anything")
        if bad:
            print(f"\nFAIL: {len(bad)} packets that should not have left:", file=sys.stderr)
            print("\n".join(sorted(set(bad))[:40]), file=sys.stderr)
            return 1
        print("privacy: nothing left either device except to the other one")
        return 0
    finally:
        net.down()
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
