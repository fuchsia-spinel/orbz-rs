"""Noise_NK_25519_ChaChaPoly_SHA256 transcripts from an independent implementation written from the Noise spec
(rev 34) on top of pyca/cryptography.  python3 make_noise_vectors.py > noise_vectors.txt"""
import hashlib, hmac, os, random
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives import serialization as ser

rnd = random.Random(8112026)
H = lambda b: b.hex() if b else "-"
pub = lambda sk: X25519PrivateKey.from_private_bytes(sk).public_key().public_bytes(ser.Encoding.Raw, ser.PublicFormat.Raw)
dh = lambda sk, pk: X25519PrivateKey.from_private_bytes(sk).exchange(X25519PublicKey.from_public_bytes(pk))
hm = lambda k, d: hmac.new(k, d, hashlib.sha256).digest()


def hkdf2(ck, ikm):
    t = hm(ck, ikm)
    o1 = hm(t, b"\x01")
    o2 = hm(t, o1 + b"\x02")
    return o1, o2


class Sym:
    def __init__(self, name):
        self.h = name.ljust(32, b"\0") if len(name) <= 32 else hashlib.sha256(name).digest()
        self.ck, self.k, self.n = self.h, None, 0

    def mix_hash(self, d): self.h = hashlib.sha256(self.h + d).digest()

    def mix_key(self, ikm):
        self.ck, self.k = hkdf2(self.ck, ikm)
        self.n = 0

    def nonce(self): return b"\0\0\0\0" + self.n.to_bytes(8, "little")

    def enc(self, pt):
        if self.k is None:
            self.mix_hash(pt)
            return pt
        ct = ChaCha20Poly1305(self.k).encrypt(self.nonce(), pt, self.h)
        self.n += 1
        self.mix_hash(ct)
        return ct

    def dec(self, ct):
        if self.k is None:
            self.mix_hash(ct)
            return ct
        pt = ChaCha20Poly1305(self.k).decrypt(self.nonce(), ct, self.h)
        self.n += 1
        self.mix_hash(ct)
        return pt


def rb(n): return bytes(rnd.getrandbits(8) for _ in range(n))


for i in range(40):
    rs, e_i, e_r = rb(32), rb(32), rb(32)
    rs_pub = pub(rs)
    prologue = rb(rnd.choice([0, 8, 20]))
    p1, p2 = rb(rnd.choice([0, 1, 30, 200])), rb(rnd.choice([0, 5, 64]))
    # initiator
    s = Sym(b"Noise_NK_25519_ChaChaPoly_SHA256")
    s.mix_hash(prologue); s.mix_hash(rs_pub)
    ei_pub = pub(e_i)
    s.mix_hash(ei_pub)
    s.mix_key(dh(e_i, rs_pub))
    msg1 = b"\x01" + ei_pub + s.enc(p1)
    # responder
    r = Sym(b"Noise_NK_25519_ChaChaPoly_SHA256")
    r.mix_hash(prologue); r.mix_hash(rs_pub)
    r.mix_hash(msg1[1:33])
    r.mix_key(dh(rs, msg1[1:33]))
    assert r.dec(msg1[33:]) == p1
    er_pub = pub(e_r)
    r.mix_hash(er_pub)
    r.mix_key(dh(e_r, msg1[1:33]))
    msg2 = b"\x02" + er_pub + r.enc(p2)
    # initiator reads msg2
    s.mix_hash(msg2[1:33])
    s.mix_key(dh(e_i, msg2[1:33]))
    assert s.dec(msg2[33:]) == p2
    k1, k2 = hkdf2(s.ck, b"")
    assert (k1, k2) == hkdf2(r.ck, b"")
    print("noise", rs.hex(), e_i.hex(), e_r.hex(), H(prologue), H(p1), H(p2), msg1.hex(), msg2.hex(), k1.hex(), k2.hex())
