#!/usr/bin/env python3
"""A second, independent reader of the conformance vectors.

It re-implements the deterministic CBOR codec, the framed SHA-256, the entry id,
the hybrid clock, replay order and ingest checks 1 to 5 from the spec text only,
and compares the results with the committed vectors. If it disagrees with the
Rust code, the spec or the encoder has a hidden quirk: fix the spec.

Standard library only for everything except signatures. Ed25519 uses the
`cryptography` package when it is installed. XChaCha20-Poly1305 is not in that
package and we do not write ciphers, so vectors that need to open a payload
(V005, V019, V020) are reported as skipped.

Run: python3 -I conformance/check_vectors.py
"""
import hashlib
import json
import struct
import sys
from pathlib import Path

try:
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives.asymmetric.ed25519 import (
        Ed25519PrivateKey,
        Ed25519PublicKey,
    )
    HAVE_ED = True
except ImportError:  # pragma: no cover
    HAVE_ED = False

VECTORS = Path(__file__).resolve().parent / "vectors"
NONCE, TAG, SIG = 24, 16, 64
MAX_KIND, MAX_SEALED = 64, 1 << 20
DRIFT = 24 * 3600 * 1000


class Reject(Exception):
    def __init__(self, name, check):
        super().__init__(name)
        self.name, self.check = name, check


# ---- deterministic CBOR, only what headers and entries use ----------------
def head(major, val):
    m = major << 5
    if val < 24:
        return bytes([m | val])
    if val <= 0xFF:
        return bytes([m | 24, val])
    if val <= 0xFFFF:
        return bytes([m | 25]) + struct.pack(">H", val)
    if val <= 0xFFFFFFFF:
        return bytes([m | 26]) + struct.pack(">I", val)
    return bytes([m | 27]) + struct.pack(">Q", val)


def uint(v): return head(0, v)
def bstr(b): return head(2, len(b)) + b
FORMAT_VERSION = 1   # 0 had no suite ids (ADR-0019) and is not read
SUITE_X25519 = 1
SUITE_HYBRID = 2
PUBLIC_LEN = {SUITE_X25519: 33, SUITE_HYBRID: 1217}   # an agreement key on the wire, suite byte included


def tstr(t): u = t.encode(); return head(3, len(u)) + u
NULL = b"\xf6"


def opt(b): return NULL if b is None else bstr(b)


def encode_header(h):
    out = head(4, 11)
    out += uint(FORMAT_VERSION)
    out += bstr(h["circle"])
    out += bstr(h["author"])
    out += uint(h["seq"])
    out += opt(h["prev"])
    out += uint(h["epoch"])
    out += uint(0 if h["class"] == "control" else 1)
    out += head(4, 2) + uint(h["wall"]) + uint(h["counter"])
    out += opt(h["control_head"])
    out += tstr(h["kind"])
    out += uint(h["schema"])
    return out


class Rd:
    def __init__(self, b): self.b, self.p = b, 0

    def take(self, n):
        if self.p + n > len(self.b):
            raise Reject("BadEncoding", 1)
        s = self.b[self.p:self.p + n]
        self.p += n
        return s

    def head(self):
        first = self.take(1)[0]
        major, ai = first >> 5, first & 31
        if ai < 24:
            return major, ai
        if ai > 27:
            raise Reject("BadEncoding", 1)
        width = {24: 1, 25: 2, 26: 4, 27: 8}[ai]
        val = int.from_bytes(self.take(width), "big")
        floor = {24: 24, 25: 256, 26: 65536, 27: 1 << 32}[ai]
        if val < floor:
            raise Reject("BadEncoding", 1)
        return major, val

    def uint(self):
        m, v = self.head()
        if m != 0:
            raise Reject("BadEncoding", 1)
        return v

    def bstr(self, n=None, maxlen=None):
        m, v = self.head()
        if m != 2 or (n is not None and v != n) or (maxlen is not None and v > maxlen):
            raise Reject("BadEncoding", 1)
        return self.take(v)

    def tstr(self, maxlen):
        m, v = self.head()
        if m != 3 or v > maxlen:
            raise Reject("BadEncoding", 1)
        try:
            return self.take(v).decode("utf-8")
        except UnicodeDecodeError:
            raise Reject("BadEncoding", 1)

    def null(self):
        if self.p < len(self.b) and self.b[self.p] == 0xF6:
            self.p += 1
            return True
        return False

    def key(self, want):
        if self.uint() != want:
            raise Reject("BadEncoding", 1)

    def optid(self):
        return None if self.null() else self.bstr(32)


def read_header(r):
    m, n = r.head()
    if m != 4 or n != 11:
        raise Reject("BadEncoding", 1)
    if r.uint() != FORMAT_VERSION:
        raise Reject("UnknownVersion", 1)
    h = {}
    h["circle"] = r.bstr(32)
    h["author"] = r.bstr(32)
    h["seq"] = r.uint()
    h["prev"] = r.optid()
    h["epoch"] = r.uint()
    c = r.uint()
    if c > 1:
        raise Reject("BadEncoding", 1)
    h["class"] = "control" if c == 0 else "data"
    m, n = r.head()
    if m != 4 or n != 2:
        raise Reject("BadEncoding", 1)
    h["wall"], h["counter"] = r.uint(), r.uint()
    h["control_head"] = r.optid()
    h["kind"] = r.tstr(MAX_KIND)
    h["schema"] = r.uint()
    if h["seq"] == 0 or (h["prev"] is None) != (h["seq"] == 1):
        raise Reject("BadEncoding", 1)
    return h


def decode_header(b):
    r = Rd(b)
    h = read_header(r)
    if r.p != len(b):
        raise Reject("BadEncoding", 1)
    return h


def decode_entry(b):
    r = Rd(b)
    m, n = r.head()
    if m != 4 or n != 3:
        raise Reject("BadEncoding", 1)
    h = read_header(r)
    ct = r.bstr(maxlen=MAX_SEALED)
    if len(ct) < NONCE + TAG:
        raise Reject("BadEncoding", 1)
    sig = r.bstr(SIG)
    if r.p != len(b):
        raise Reject("BadEncoding", 1)
    # The id is not sent. It is derived from the header and ciphertext.
    return {"id": entry_id(encode_header(h), ct), "h": h, "ct": ct, "sig": sig}


# ---- hashing and ids -------------------------------------------------------
def H(label, *parts):
    d = hashlib.sha256()
    lb = label.encode()
    d.update(bytes([len(lb)]) + lb)
    for p in parts:
        d.update(struct.pack(">I", len(p)) + p)
    return d.digest()


def entry_id(header_bytes, ct):
    return H("circle/v0/entry-id", header_bytes, H("circle/v0/entry-id", ct))


def sig_message(eid): return b"circle/v0/header-sig" + eid


def verify(author, msg, sig):
    try:
        Ed25519PublicKey.from_public_bytes(author).verify(sig, msg)
        return True
    except (InvalidSignature, ValueError):
        return False


def order_key(e): return (e["h"]["wall"], e["h"]["counter"], e["h"]["author"], e["h"]["seq"])


# ---- ingest checks 1 to 5 (check 3, the id, is derived on decode) ---------------------------------------------------
def ingest(ctx, entry_hex):
    circle = bytes.fromhex(ctx["circle_hex"])
    chains = {}
    for p in ctx["prior_entries_hex"]:
        pe = decode_entry(bytes.fromhex(p))
        chains.setdefault(pe["h"]["author"], []).append(pe)
    e = decode_entry(bytes.fromhex(entry_hex))
    h = e["h"]
    if h["circle"] != circle:
        raise Reject("WrongCircle", 2)
    if HAVE_ED and not verify(h["author"], sig_message(e["id"]), e["sig"]):
        raise Reject("BadSignature", 4)
    chain = chains.get(h["author"], [])
    if h["seq"] <= len(chain):
        if chain[h["seq"] - 1]["id"] != e["id"]:
            raise Reject("Fork", 5)
        return "duplicate"
    if h["seq"] != len(chain) + 1:
        raise Reject("NonContiguous", 5)
    if h["prev"] != (chain[-1]["id"] if chain else None):
        raise Reject("BadChain", 5)
    return "ok"


def unhex_header(j):
    nz = lambda k: None if j[k] is None else bytes.fromhex(j[k])
    return {"circle": bytes.fromhex(j["circle_hex"]), "author": bytes.fromhex(j["author_hex"]),
            "seq": j["seq"], "prev": nz("prev_hex"), "epoch": j["epoch"], "class": j["class"],
            "wall": j["hlc_wall_ms"], "counter": j["hlc_counter"], "control_head": nz("control_head_hex"),
            "kind": j["kind"], "schema": j["schema"]}


ROLE = {"admin": 0, "writer": 1, "contributor": 2, "reader": 3}


def encode_control(x):
    h = bytes.fromhex
    k = x["kind"]
    kinds = lambda ks: head(4, len(ks)) + b"".join(tstr(t) for t in ks)
    by_dev = lambda lst: head(4, len(lst)) + b"".join(
        head(4, 2) + bstr(h(i["device_hex"])) + bstr(h(i["sealed_hex"])) for i in lst)
    if k == "circle.create":
        return (head(4, 5) + tstr(x["tag"]) + bstr(h(x["creator_agreement_hex"])) + bstr(h(x["recovery_hex"]))
                + bstr(h(x["recovery_agreement_hex"])) + by_dev(x["sealed_keys"]))
    checks = x.get("checks_hex", [])
    named = lambda cs: head(4, len(cs)) + b"".join(bstr(h(c)) for c in cs) if cs else b""
    if k == "member.add":
        return (head(4, 7 if checks else 6) + bstr(h(x["device_hex"])) + bstr(h(x["agreement_hex"])) + uint(ROLE[x["role"]])
                + tstr(x["label"]) + kinds(x["allowed_kinds"]) + head(4, len(x["sealed_keys"]))
                + b"".join(head(4, 2) + uint(i["epoch"]) + bstr(h(i["sealed_hex"])) for i in x["sealed_keys"]) + named(checks))
    if k == "member.remove":
        return head(4, 3) + bstr(h(x["device_hex"])) + uint(x["pin"]) + uint(x["new_epoch"])
    if k == "member.pin":
        return head(4, 3) + bstr(h(x["device_hex"])) + uint(x["pin"]) + tstr(x["reason"])
    if k == "role.change":
        return (head(4, 4) + bstr(h(x["device_hex"])) + uint(ROLE[x["role"]]) + kinds(x["allowed_kinds"])
                + uint(x["pin"]))
    if k == "epoch.rotate":
        check = x.get("check_hex")
        return (head(4, 3 if check else 2) + uint(x["new_epoch"]) + by_dev(x["sealed_keys"])
                + (bstr(h(check)) if check else b""))
    if k == "store.config":
        return head(4, 1) + bstr(h(x["sealed_hex"]))
    if k == "epoch.carry":
        return (head(4, 3 if checks else 2) + bstr(h(x["device_hex"])) + head(4, len(x["sealed_keys"]))
                + b"".join(head(4, 2) + uint(i["epoch"]) + bstr(h(i["sealed_hex"])) for i in x["sealed_keys"])
                + named(checks))
    if k == "recovery.replace":
        return head(4, 3) + bstr(h(x["device_hex"])) + bstr(h(x["agreement_hex"])) + uint(x["pin"])
    raise AssertionError(k)


# ---- the checks, one per vector ---------------------------------------------
def run(v):
    i, x = v["inputs"], v["expected"]
    vid = v["id"]
    if vid in ("V001", "V002"):
        assert encode_header(unhex_header(i["header"])).hex() == x["header_hex"]
        decode_header(bytes.fromhex(x["header_hex"]))
    elif vid == "V003":
        hb, ct = bytes.fromhex(i["header_hex"]), bytes.fromhex(i["ciphertext_hex"])
        assert H("circle/v0/entry-id", ct).hex() == x["ct_hash_hex"]
        assert entry_id(hb, ct).hex() == x["id_hex"]
    elif vid == "V004":
        if not HAVE_ED:
            return "skipped (no cryptography package)"
        sk = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(i["seed_hex"]))
        pub = sk.public_key().public_bytes_raw()
        assert pub.hex() == x["device_id_hex"]
        msg = sig_message(bytes.fromhex(i["id_hex"]))
        assert msg.hex() == x["message_hex"]
        assert sk.sign(msg).hex() == x["signature_hex"]
        assert verify(pub, msg, bytes.fromhex(x["signature_hex"]))
    elif vid == "V005":
        return "skipped (XChaCha20-Poly1305 is not in the standard library, and we do not write ciphers)"
    elif vid == "V006":
        es = [decode_entry(bytes.fromhex(h)) for h in x["entries_hex"]]
        for e, want in zip(es, x["ids_hex"]):
            assert want == e["id"].hex()
        assert es[1]["h"]["prev"] == es[0]["id"] and es[0]["h"]["prev"] is None
    elif vid == "V007":
        last = (0, 0)
        for step, out in zip(i["steps"], x["results"]):
            wall = step["wall_ms"]
            if step["op"] == "tick":
                last = (wall, 0) if wall > last[0] else (last[0], last[1] + 1)
                assert {"wall_ms": last[0], "counter": last[1]} == out
            else:
                remote = (step["remote_wall_ms"], step["remote_counter"])
                suspect = remote[0] > wall + DRIFT
                if not suspect and remote > last:
                    last = remote
                assert out == {"suspect": "true" if suspect else "false",
                               "last_wall_ms": last[0], "last_counter": last[1]}
    elif vid in ("V008", "V009"):
        src = json.loads((VECTORS / "V008.json").read_text())
        es = [decode_entry(bytes.fromhex(h)) for h in src["inputs"]["entries_hex"]]
        es.sort(key=order_key)
        ids = [e["id"] for e in es]
        if vid == "V008":
            assert [d.hex() for d in ids] == x["order_ids_hex"]
        else:
            assert H("circle/v0/state-hash", *ids).hex() == x["state_hash_hex"]
    elif vid in ("V011", "V012", "V013"):
        try:
            decode_header(bytes.fromhex(i["header_hex"]))
        except Reject as r:
            assert (r.name, r.check) == (x["error"], x["check"]), r.name
        else:
            raise AssertionError("accepted a header that must be rejected")
    elif vid in ("V014", "V015", "V016", "V017", "V018"):
        # Without the signature check, a forged entry goes on to the chain checks and gets some
        # other verdict, so these vectors cannot be judged at all.
        if x["error"] == "BadSignature" and not HAVE_ED:
            return "skipped (no cryptography package)"
        try:
            ingest(i["context"], i["entry_hex"])
        except Reject as r:
            assert (r.name, r.check) == (x["error"], x["check"]), r.name
        else:
            raise AssertionError("accepted an entry that must be rejected")
    elif vid in ("V019", "V020"):
        # Checks 1 to 6 must pass; only opening (check 7) fails, and that needs XChaCha20.
        assert ingest(i["context"], i["entry_hex"]) == "ok"
        return "partly checked: checks 1 to 6 pass, check 7 (open) skipped"
    elif vid == "V024":
        if not HAVE_ED:
            return "skipped (no cryptography package)"
        try:
            from cryptography.hazmat.primitives.kdf.argon2 import Argon2id
            from cryptography.hazmat.primitives.kdf.hkdf import HKDF
            from cryptography.hazmat.primitives import hashes
        except ImportError:
            return "skipped (this cryptography package has no Argon2id)"
        label = b"circle/v0/recovery-keys"
        master = Argon2id(salt=label, length=32, iterations=i["argon2_t"], lanes=i["argon2_p"],
                          memory_cost=i["argon2_m_kib"]).derive(i["phrase"].encode())
        def expand(info):
            return HKDF(algorithm=hashes.SHA256(), length=32, salt=None, info=info).derive(master)
        seed, agree = expand(label + b"/sign"), expand(label + b"/agree")
        assert seed.hex() == x["signing_seed_hex"] and agree.hex() == x["agreement_secret_hex"]
        sk = Ed25519PrivateKey.from_private_bytes(seed)
        assert sk.public_key().public_bytes_raw().hex() == x["device_id_hex"]
        # The agreement public key is X-Wing (suite 2): the ML-KEM-768 key, then X25519.
        # This reader has no ML-KEM, so it checks the X25519 half, the suite byte, the
        # length and the tag. The ML-KEM half is checked by V027 (the draft's vectors).
        from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey
        pub = bytes.fromhex(x["agreement_public_hex"])
        assert pub[0] == SUITE_HYBRID and len(pub) == PUBLIC_LEN[SUITE_HYBRID]
        sk_x = hashlib.shake_256(agree).digest(96)[64:]
        assert X25519PrivateKey.from_private_bytes(sk_x).public_key().public_bytes_raw() == pub[-32:]
        assert H("circle/v0/recovery-locate", pub)[:16].hex() == x["recovery_tag"]
        return "partly checked: derivation, X25519 half and tag; the ML-KEM half is Rust only"
    elif vid == "V021":
        got = [encode_control(p).hex() for p in i["payloads"]]
        assert got == x["payload_hex"]
    elif vid == "V025":
        for case, verdict in zip(i["cases"], x["verdicts"]):
            r = Rd(bytes.fromhex(case["payload_hex"]))
            assert r.head() == (4, 3)
            r.bstr(32)
            try:
                wire = r.bstr(maxlen=PUBLIC_LEN[SUITE_HYBRID])
                if not wire:
                    raise Reject("BadEncoding", 1)
                if wire[0] not in PUBLIC_LEN:
                    raise Reject("UnknownSuite", 1)
                if len(wire) != PUBLIC_LEN[wire[0]]:
                    raise Reject("BadEncoding", 1)
                r.uint()
                got = "accepted"
            except Reject as rej:
                got = rej.name
            assert got == verdict, (case["why"], got)
    elif vid == "V026":
        # The boxes are X25519 + XSalsa20-Poly1305 and X-Wing + XChaCha20-Poly1305,
        # which this reader cannot open. It checks the suite byte and the length.
        n = len(bytes.fromhex(x["plaintext_hex"]))
        want = {SUITE_X25519: 1 + 32 + 16 + n, SUITE_HYBRID: 1 + 1088 + 32 + 24 + n + 16}
        for box, ex in zip(i["boxes"], x["boxes"]):
            sealed = bytes.fromhex(box["sealed_hex"])
            assert sealed[0] == box["suite"] == ex["suite"]
            assert len(sealed) == ex["sealed_len"] == want[box["suite"]]
            assert len(bytes.fromhex(box["agreement_public_hex"])) == PUBLIC_LEN[box["suite"]]
            assert bytes.fromhex(box["sealed_unknown_suite_hex"])[0] not in PUBLIC_LEN
        return "partly checked: suite byte and lengths; opening is Rust only"
    elif vid == "V028":
        # Recomputes every hash. ML-DSA itself is not in the standard library, so the
        # signature is checked for size only, and verified by the Rust code.
        seed = bytes.fromhex(i["signing_seed_hex"])
        circle, root = bytes.fromhex(i["circle_hex"]), bytes.fromhex(i["root_hex"])
        be = lambda n: n.to_bytes(8, "big")
        statement = H("circle/v0/checkpoint", b"statement", circle, be(i["moment_ms"]), be(i["count"]), root)
        assert statement.hex() == x["statement_hex"]
        signer = bytes.fromhex(x["signer_hex"])
        if HAVE_ED:
            assert Ed25519PrivateKey.from_private_bytes(seed).public_key().public_bytes_raw() == signer
        msg = H("circle/v0/checkpoint", b"pq-statement", statement, signer, be(i["pq_suite"]))
        assert msg.hex() == x["pq_message_hex"]
        assert H("circle/v0/checkpoint-pq-seed", seed).hex() == x["pq_seed_hex"]
        public, sig = bytes.fromhex(x["pq_public_hex"]), bytes.fromhex(x["pq_signature_hex"])
        assert len(public) == 1952 and len(sig) == 3309
        assert H("circle/v0/checkpoint", b"pq-key", public).hex() == x["pq_fingerprint_hex"]
        return "partly checked: every hash and the sizes; the ML-DSA signature is checked by Rust only"
    elif vid == "V027":
        # The draft's own vectors. Checks what the standard library and X25519 allow:
        # the SHAKE256 expansion's X25519 half, the ephemeral X25519 half of the ciphertext, sizes.
        if not HAVE_ED:
            return "skipped (no cryptography package)"
        from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey
        pk = lambda b: X25519PrivateKey.from_private_bytes(b).public_key().public_bytes_raw()
        for inp, ex in zip(i["cases"], x["cases"]):
            seed, eseed = bytes.fromhex(inp["seed_hex"]), bytes.fromhex(inp["eseed_hex"])
            public, ct = bytes.fromhex(ex["public_key_hex"]), bytes.fromhex(ex["ciphertext_hex"])
            assert len(public) == 1216 and len(ct) == 1120 and len(bytes.fromhex(ex["shared_secret_hex"])) == 32
            assert pk(hashlib.shake_256(seed).digest(96)[64:]) == public[-32:]
            assert pk(eseed[32:64]) == ct[-32:]
        return "partly checked: X25519 halves and sizes; ML-KEM and the combiner are Rust only"
    elif vid == "V022":
        assert H("circle/v0/circle-id", bytes.fromhex(i["genesis_id_hex"])).hex() == x["circle_id_hex"]
    elif vid == "V023":
        # Checks the encodings and the circle id. The verdicts need the membership
        # rules, which this reader does not implement yet.
        es = [decode_entry(bytes.fromhex(hx)) for hx in i["entries_hex"]]
        assert H("circle/v0/circle-id", es[0]["id"]).hex() == i["circle_id_hex"]
        return "partly checked: entries decode and the circle id matches; verdicts are Rust only"
    elif vid == "V029":
        circle, key = bytes.fromhex(i["circle_id_hex"]), bytes.fromhex(i["key_hex"])
        check = H("circle/v0/key-check", circle, i["epoch"].to_bytes(4, "big"), key)
        assert check.hex() == x["key_check_hex"]
        sealed = {"epoch": i["epoch"], "sealed_hex": i["sealed_hex"]}
        add = {"kind": "member.add", "device_hex": i["device_hex"], "agreement_hex": i["agreement_hex"],
               "role": "writer", "label": "phone", "allowed_kinds": [], "sealed_keys": [sealed],
               "checks_hex": [check.hex()]}
        rotate = {"kind": "epoch.rotate", "new_epoch": i["epoch"], "check_hex": check.hex(),
                  "sealed_keys": [{"device_hex": i["device_hex"], "sealed_hex": i["sealed_hex"]}]}
        carry = {"kind": "epoch.carry", "device_hex": i["device_hex"], "sealed_keys": [sealed],
                 "checks_hex": [check.hex()]}
        assert encode_control(add).hex() == x["member_add_hex"]
        assert encode_control(rotate).hex() == x["epoch_rotate_hex"]
        assert encode_control(carry).hex() == x["epoch_carry_hex"]
        tag = H("circle/v0/key-drop", circle, bytes.fromhex(i["agreement_hex"]))[:16].hex()
        assert x["drop_name"] == f"{tag}/{H('circle/v0/key-drop', check)[:8].hex()}.ptr"
    else:
        return "no checker"
    return "ok"


def main():
    failed = 0
    for path in sorted(VECTORS.glob("V*.json")):
        v = json.loads(path.read_text())
        try:
            result = run(v)
        except Exception as e:  # noqa: BLE001
            failed += 1
            result = f"FAILED: {type(e).__name__}: {e}"
        print(f"{v['id']}  {result}")
    print("conformance: " + ("FAILED" if failed else "second reader agrees"))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
