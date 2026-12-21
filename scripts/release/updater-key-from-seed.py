#!/usr/bin/env python3
"""scripts/release/updater-key-from-seed.py — wrap the updater seed as a Tauri signing key.

The release secret `UPDATER_PRIVATE_KEY` holds the raw 32-byte Ed25519 **seed**
(64 hex chars, or base64 of those bytes). `cargo tauri build` cannot consume a
seed: tauri-cli's `updater_signature::secret_key` base64-decodes the env value
and parses the result as an rsign **secret-key box**, then decrypts that box with
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Handing it a seed fails with:

    error failed to decode base64 secret key: failed to decode base64 key:
    Invalid symbol 46, offset 22.

(measured 2026-12-14 against tauri-cli 2.12.6). A path to a key file fails the
same way — this version reads the variable as inline base64, never as a filename.

This script builds that box from the seed, so the repository keeps ONE secret
(the seed) instead of two. Because the box is built around the **committed**
public key, the seed and the published `plugins.updater.pubkey` must belong to
the same keypair — and a mismatched seed still produces a structurally valid
box whose signatures carry the committed keyid but fail minisign verification.
So this script derives the Ed25519 public key from the seed (RFC 8032, pure
stdlib) and refuses to write a key unless the derived key equals the pubkey
file AND the pubkey file equals `tauri.conf.json::plugins.updater.pubkey`.
Comparing the printed keyid does NOT discriminate: the box always carries the
committed key's keyid.

Box format (rsign / minisign, 158 bytes, all of it XORed with an scrypt stream
after the salt and limits):

    [0:2]    sig_alg   "Ed"                    (Ed25519)
    [2:4]    kdf_alg   "Sc"                    (scrypt)
    [4:6]    chk_alg   "B2"                    (BLAKE2b-256)
    [6:38]   salt      32 random bytes
    [38:46]  opslimit  u64 LE                  (scrypt cost)
    [46:54]  memlimit  u64 LE
    [54:62]  keynum    8 bytes                 (masked; becomes the signature keyid)
    [62:126] sk        64 bytes = seed || pubkey   (masked)
    [126:158] chk      32 bytes = BLAKE2b-256("Ed" || keynum || sk)  (masked)

The keyid written into every signature comes from this box, and minisign-verify
rejects a signature whose keyid differs from the pubkey's, so the box must carry
the keyid of the committed public key (not a slice of the seed-derived key).

The whole text wrapper ("untrusted comment: ...\n<base64 blob>\n") is then
base64-encoded once more — that outer base64 is the value tauri expects in
`TAURI_SIGNING_PRIVATE_KEY`.

The password is the empty string. That is not a weaker default chosen for
convenience: the box lives only in a workflow environment variable for the
duration of one build, and tauri-cli defaults to an empty password under CI
anyway (`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` unset + ci=true). Pass
`--password` to use a real one, and set the same value in
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.

Usage:
    UPDATER_PRIVATE_KEY=<hex> python scripts/release/updater-key-from-seed.py --pubkey-file kasirmu-updater.key.pub --out /tmp/tauri.key
    python scripts/release/updater-key-from-seed.py --self-test

Exit codes: 0 = key written, 1 = bad input, 2 = usage/environment problem.

Requires Python 3.6+ with hashlib.scrypt (OpenSSL), the same floor as the
updater-seed extraction script beside this one.
"""

import argparse
import base64
import hashlib
import json
import os
import struct
import sys

MAGIC = b"EdScB2"
SALTBYTES = 32
KEYNUMBYTES = 8
SECRETKEYBYTES = 64
BYTES = 32  # BLAKE2b-256 digest size
STREAM_LEN = KEYNUMBYTES + SECRETKEYBYTES + BYTES  # 104

# rsign's OPSLIMIT_SENSITIVE / MEMLIMIT_SENSITIVE, i.e. what
# `cargo tauri signer generate` writes today (measured 2026-12-14).
DEFAULT_OPSLIMIT = 1 << 20
DEFAULT_MEMLIMIT = 1 << 25

TAURI_CONF = "apps/desktop-tauri/tauri.conf.json"
PUBKEY_DEFAULT = "kasirmu-updater.key.pub"


class KeyError_(Exception):
    """Raised for malformed seeds, pubkeys, or key material."""


def pickparams(opslimit, memlimit):
    """Port of libsodium pickparams() — returns (N, r, p)."""
    if opslimit < 32768:
        opslimit = 32768
    r = 8
    if opslimit < memlimit // 32:
        p = 1
        maxN = opslimit // (r * 4)
        n_log2 = 1
        while n_log2 < 63 and (1 << n_log2) <= maxN // 2:
            n_log2 += 1
    else:
        maxN = memlimit // (r * 128)
        n_log2 = 1
        while n_log2 < 63 and (1 << n_log2) <= maxN // 2:
            n_log2 += 1
        maxrp = (opslimit // 4) // (1 << n_log2)
        maxrp = min(maxrp, 0x3FFFFFFF)
        p = maxrp // r
    return (1 << n_log2), r, p


def scrypt_stream(password, salt, opslimit, memlimit):
    """Derive the 104-byte XOR stream exactly as libsodium would."""
    n, r, p = pickparams(opslimit, memlimit)
    if not hasattr(hashlib, "scrypt"):
        raise KeyError_(
            "hashlib.scrypt is unavailable in this interpreter (OpenSSL too old); "
            "use python3.12 as the repository pins for gate scripts"
        )
    maxmem = 128 * n * r * 2 + 4096
    return hashlib.scrypt(
        password, salt=salt, n=n, r=r, p=p, dklen=STREAM_LEN, maxmem=maxmem
    )


def parse_seed(value):
    """Accept the seed as 64 hex chars or base64 of exactly 32 bytes."""
    text = (value or "").strip()
    if not text:
        raise KeyError_("empty seed")
    try:
        raw = bytes.fromhex(text)
        if len(raw) == 32:
            return raw
    except ValueError:
        pass
    try:
        raw = base64.b64decode(text, validate=True)
    except Exception as exc:
        raise KeyError_(f"seed is neither 64 hex chars nor base64: {exc}")
    if len(raw) != 32:
        raise KeyError_(
            f"seed decodes to {len(raw)} bytes; expected 32 (a raw Ed25519 seed)"
        )
    return raw


def parse_minisign_pubkey(value):
    """Return (keyid8, raw32) from a base64 minisign public-key box."""
    try:
        outer = base64.b64decode(value.strip(), validate=True)
    except Exception as exc:
        raise KeyError_(f"pubkey is not valid base64: {exc}")
    text = outer.decode("utf-8", "replace")
    if "untrusted comment" in text:
        lines = [l.strip() for l in text.splitlines() if l.strip()]
        if not lines:
            raise KeyError_("pubkey box has no key line")
        try:
            inner = base64.b64decode(lines[-1], validate=True)
        except Exception as exc:
            raise KeyError_(f"pubkey key line is not valid base64: {exc}")
    else:
        inner = outer
    if len(inner) == 42 and inner[0] == 0x45:
        return inner[2:10], inner[10:42]
    if len(inner) == 33 and inner[0] == 0x45:
        return b"\x00" * 8, inner[1:]
    if len(inner) == 32:
        raise KeyError_(
            "pubkey is a raw 32-byte key with no keyid; pass the minisign .pub box "
            "instead so the signature keyid matches what minisign-verify expects"
        )
    raise KeyError_(f"unsupported public key encoding ({len(inner)} bytes)")


# ── Ed25519 public-key derivation (RFC 8032 section 5.1.5, pure stdlib) ──
# The rsign box stores `seed || pubkey`, with the pubkey bytes copied from the
# committed pubkey file, not derived from the seed. Nothing in tauri-cli or
# minisign checks that the two form one keypair during signing, so without the
# check below a wrong seed builds successfully on every platform and only fails
# at publish, when --verify-pubkey rejects the first signature.

_P = 2**255 - 19
_D = -121665 * pow(121666, _P - 2, _P) % _P
_I = pow(2, (_P - 1) // 4, _P)
_BY = 4 * pow(5, _P - 2, _P) % _P


def _x_recover(y):
    xx = (y * y - 1) * pow(_D * y * y + 1, _P - 2, _P) % _P
    x = pow(xx, (_P + 3) // 8, _P)
    if (x * x - xx) % _P != 0:
        x = (x * _I) % _P
    if x % 2 != 0:
        x = _P - x
    return x


_B = (_x_recover(_BY), _BY)


def _edwards_add(p, q):
    x1, y1 = p
    x2, y2 = q
    dxy = _D * x1 * x2 * y1 * y2 % _P
    x3 = (x1 * y2 + x2 * y1) * pow(1 + dxy, _P - 2, _P) % _P
    y3 = (y1 * y2 + x1 * x2) * pow(1 - dxy, _P - 2, _P) % _P
    return x3, y3


def _scalar_mult(p, e):
    q = (0, 1)
    while e:
        if e & 1:
            q = _edwards_add(q, p)
        p = _edwards_add(p, p)
        e >>= 1
    return q


def derive_public_key(seed):
    """Derive the raw 32-byte Ed25519 public key from a 32-byte seed."""
    if len(seed) != 32:
        raise KeyError_("seed must be 32 bytes")
    h = bytearray(hashlib.sha512(seed).digest())
    h[0] &= 248
    h[31] &= 127
    h[31] |= 64
    a = int.from_bytes(h[:32], "little")
    x, y = _scalar_mult(_B, a)
    return (y | ((x & 1) << 255)).to_bytes(32, "little")


def ensure_seed_matches_pubkey(seed, pubkey):
    """Raise KeyError_ unless `seed` derives the raw 32-byte `pubkey`."""
    derived = derive_public_key(seed)
    if derived != pubkey:
        raise KeyError_(
            "the UPDATER_PRIVATE_KEY seed derives a different public key "
            f"({derived.hex()}) than the committed updater pubkey ({pubkey.hex()}) — "
            "the seed and the committed pubkey are not one keypair; refusing to "
            "build a signing key that could never produce a verifiable signature"
        )
    return derived


def load_committed_pubkey(path):
    """Return the raw 32-byte pubkey from tauri.conf.json's minisign key box."""
    with open(path, "r", encoding="utf-8") as f:
        conf = json.load(f)
    try:
        b64 = conf["plugins"]["updater"]["pubkey"]
    except (KeyError, TypeError):
        raise KeyError_(f"{path} has no plugins.updater.pubkey")
    _keyid, raw = parse_minisign_pubkey(b64)
    return raw


def build_box(seed, pubkey, keyid, password=b"", opslimit=None, memlimit=None, salt=None):
    """Build the base64 outer text-box that TAURI_SIGNING_PRIVATE_KEY expects."""
    if len(seed) != 32:
        raise KeyError_("seed must be 32 bytes")
    if len(pubkey) != 32:
        raise KeyError_("pubkey must be 32 bytes")
    if len(keyid) != 8:
        raise KeyError_("keyid must be 8 bytes")
    opslimit = DEFAULT_OPSLIMIT if opslimit is None else opslimit
    memlimit = DEFAULT_MEMLIMIT if memlimit is None else memlimit
    salt = os.urandom(SALTBYTES) if salt is None else salt

    sk = seed + pubkey
    chk = hashlib.blake2b(MAGIC[0:2] + keyid + sk, digest_size=BYTES).digest()
    stream = scrypt_stream(password, salt, opslimit, memlimit)

    def xor(src, offset):
        return bytes(a ^ b for a, b in zip(src, stream[offset:offset + len(src)]))

    blob = (
        MAGIC
        + salt
        + struct.pack("<Q", opslimit)
        + struct.pack("<Q", memlimit)
        + xor(keyid, 0)
        + xor(sk, KEYNUMBYTES)
        + xor(chk, KEYNUMBYTES + SECRETKEYBYTES)
    )
    wrapper = "untrusted comment: rsign encrypted secret key\n" + (
        base64.b64encode(blob).decode("ascii")
    ) + "\n"
    return base64.b64encode(wrapper.encode("utf-8")).decode("ascii")


def decrypt_box(box_b64, password=b""):
    """Inverse of build_box — used by --self-test and to re-read the result."""
    outer = base64.b64decode(box_b64, validate=True)
    text = outer.decode("utf-8", "replace")
    blob = None
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("untrusted comment"):
            continue
        try:
            cand = base64.b64decode(line, validate=True)
        except Exception:
            continue
        if len(cand) == 158 and cand[:6] == MAGIC:
            blob = cand
            break
    if blob is None:
        raise KeyError_("no rsign binary blob found in the built key")
    salt = blob[6:38]
    opslimit = struct.unpack("<Q", blob[38:46])[0]
    memlimit = struct.unpack("<Q", blob[46:54])[0]
    stream = scrypt_stream(password, salt, opslimit, memlimit)

    def unmask(src, offset):
        return bytes(a ^ b for a, b in zip(src, stream[offset:offset + len(src)]))

    keyid = unmask(blob[54:62], 0)
    sk = unmask(blob[62:126], KEYNUMBYTES)
    chk = unmask(blob[126:158], KEYNUMBYTES + SECRETKEYBYTES)
    expected = hashlib.blake2b(MAGIC[0:2] + keyid + sk, digest_size=BYTES).digest()
    if expected != chk:
        raise KeyError_("built key fails its own checksum (bug in build_box)")
    return keyid, sk[0:32], sk[32:64]


def load_pubkey(path):
    with open(path, "r", encoding="utf-8") as f:
        return parse_minisign_pubkey(f.read())


def self_test():
    # A real Ed25519 keypair is not needed to exercise the BOX format: the
    # checksum and the scrypt mask are independent of whether pubkey is a valid
    # curve point. Correspondence between seed and pubkey is proven separately,
    # by signing a probe with tauri-cli and verifying it against the pubkey.
    seed = bytes(range(32))
    pubkey = bytes(range(100, 132))
    keyid = bytes.fromhex("4E88178F7DBEF821")

    box = build_box(seed, pubkey, keyid, salt=bytes(range(32)), opslimit=1 << 15, memlimit=1 << 24)
    got_keyid, got_seed, got_pub = decrypt_box(box)
    assert got_keyid == keyid, "keyid round-trip failed"
    assert got_seed == seed, "seed round-trip failed"
    assert got_pub == pubkey, "pubkey round-trip failed"

    # The wrapper must be the rsign text form, base64d once more.
    inner = base64.b64decode(box).decode("utf-8")
    assert inner.startswith("untrusted comment: rsign encrypted secret key\n"), inner[:40]
    assert base64.b64decode(inner.splitlines()[1])[:6] == MAGIC, "blob magic missing"

    # A non-empty password must produce a different stream (and still round-trip).
    box_pw = build_box(seed, pubkey, keyid, password=b"pw", salt=bytes(range(32)),
                       opslimit=1 << 15, memlimit=1 << 24)
    assert box_pw != box, "password did not change the mask"
    assert decrypt_box(box_pw, b"pw")[1] == seed, "password round-trip failed"
    try:
        decrypt_box(box_pw, b"")
    except KeyError_:
        pass
    else:
        raise KeyError_("self-test: empty password unexpectedly opened a masked key")

    # Seed parsing accepts both documented spellings and rejects everything else.
    assert parse_seed(seed.hex()) == seed
    assert parse_seed(base64.b64encode(seed).decode()) == seed
    for bad in ("", "zz", "00" * 16, base64.b64encode(b"x" * 31).decode()):
        try:
            parse_seed(bad)
        except KeyError_:
            continue
        raise KeyError_(f"self-test: {bad!r} unexpectedly parsed as a seed")

    # RFC 8032 section 7.1 test vectors (TEST 1, TEST 2, TEST 3) — independently
    # published values, not derived by a copy of the code under test.
    vectors = [
        ("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
         "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"),
        ("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
         "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c"),
        ("c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
         "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025"),
    ]
    for seed_hex, expected_hex in vectors:
        assert derive_public_key(bytes.fromhex(seed_hex)).hex() == expected_hex, (
            f"RFC 8032 derivation mismatch for seed {seed_hex[:8]}..."
        )
    # A wrong seed must be refused against the committed-shaped pubkey, not
    # accepted because the box still carries the committed keyid.
    other_seed = bytes([0x24] * 32)
    assert derive_public_key(other_seed) != derive_public_key(seed)
    try:
        ensure_seed_matches_pubkey(other_seed, derive_public_key(seed))
    except KeyError_:
        pass
    else:
        raise KeyError_("self-test: a mismatched seed was accepted")
    assert ensure_seed_matches_pubkey(seed, derive_public_key(seed)) == derive_public_key(seed)

    print("self-test OK: box build/decrypt round-trip, password mask, seed parsing, "
          "RFC 8032 seed→pubkey derivation and mismatch refusal")
    return 0


def main():
    ap = argparse.ArgumentParser(
        description="Wrap the updater Ed25519 seed as a TAURI_SIGNING_PRIVATE_KEY value"
    )
    ap.add_argument("--pubkey-file", default=PUBKEY_DEFAULT,
                    help=f"minisign public key box (default: {PUBKEY_DEFAULT})")
    ap.add_argument("--tauri-conf", default=TAURI_CONF,
                    help=f"tauri.conf.json carrying plugins.updater.pubkey (default: {TAURI_CONF})")
    ap.add_argument("--out", help="write the key here instead of stdout")
    ap.add_argument("--password", default="",
                    help="box password; must equal TAURI_SIGNING_PRIVATE_KEY_PASSWORD (default: empty)")
    ap.add_argument("--opslimit", type=int, default=DEFAULT_OPSLIMIT)
    ap.add_argument("--memlimit", type=int, default=DEFAULT_MEMLIMIT)
    ap.add_argument("--self-test", action="store_true",
                    help="exercise the box format without needing the real seed")
    args = ap.parse_args()

    if args.self_test:
        return self_test()

    seed_env = os.environ.get("UPDATER_PRIVATE_KEY", "")
    if not seed_env.strip():
        print("error: UPDATER_PRIVATE_KEY is not set", file=sys.stderr)
        return 2
    try:
        seed = parse_seed(seed_env)
    except KeyError_ as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    if not os.path.exists(args.pubkey_file):
        print(f"error: pubkey file not found: {args.pubkey_file}", file=sys.stderr)
        return 2
    try:
        keyid, pubkey = load_pubkey(args.pubkey_file)
    except KeyError_ as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    # The pubkey file is what the box embeds; it must be the same key the
    # clients embed in tauri.conf.json, or the release signs with one key and
    # advertises another.
    if not os.path.exists(args.tauri_conf):
        print(f"error: tauri.conf.json not found: {args.tauri_conf}", file=sys.stderr)
        return 2
    try:
        committed = load_committed_pubkey(args.tauri_conf)
    except KeyError_ as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    if pubkey != committed:
        print(
            "error: pubkey file does not match the committed "
            f"plugins.updater.pubkey in {args.tauri_conf}; refusing to build a key "
            "around a different public key",
            file=sys.stderr,
        )
        return 1

    # Proven locally, before any platform compiles: the seed must derive this
    # public key. tauri-cli does not check this during signing; without it a
    # wrong seed builds and only fails at publish (--verify-pubkey).
    try:
        ensure_seed_matches_pubkey(seed, pubkey)
    except KeyError_ as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    box = build_box(seed, pubkey, keyid, password=args.password.encode("utf-8"),
                    opslimit=args.opslimit, memlimit=args.memlimit)

    # Fail loudly rather than shift the problem downstream: a box that cannot be
    # read back with the same password is a broken box.
    try:
        chk_keyid, chk_seed, _ = decrypt_box(box, args.password.encode("utf-8"))
    except KeyError_ as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    if chk_keyid != keyid or chk_seed != seed:
        print("error: built key does not read back to the same seed/keyid", file=sys.stderr)
        return 1

    if args.out:
        with open(args.out, "w", encoding="utf-8") as f:
            f.write(box)
        print(
            f"wrote Tauri signing key for keyid {keyid.hex().upper()} to {args.out}",
            file=sys.stderr,
        )
    else:
        sys.stdout.write(box)
    return 0


if __name__ == "__main__":
    sys.exit(main())
