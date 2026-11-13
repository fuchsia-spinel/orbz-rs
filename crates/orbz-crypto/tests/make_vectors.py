"""Makes prim_vectors.txt: random inputs and what pyca/cryptography computes for them (python3 make_vectors.py > prim_vectors.txt)."""
import os
import random
from cryptography.hazmat.primitives import hashes, hmac, poly1305
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.kdf.hkdf import HKDF

rnd = random.Random(20261108)
h = lambda b: b.hex() if b else "-"


def rb(n):
    return bytes(rnd.getrandbits(8) for _ in range(n))


lens = [0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 255, 256, 1000, 1400]
for i in range(80):
    n = lens[i % len(lens)] if i < 54 else rnd.randrange(0, 700)
    key, nonce, ctr, pt = rb(32), rb(12), rnd.choice([0, 1, 2, 0xfffffffe, rnd.getrandbits(32)]), rb(n)
    if ctr + (len(pt) + 63) // 64 > 2 ** 32:   # pyca refuses to wrap the block counter
        ctr = 1
    c = Cipher(algorithms.ChaCha20(key, ctr.to_bytes(4, "little") + nonce), mode=None).encryptor()
    print("chacha", key.hex(), nonce.hex(), ctr, h(pt), h(c.update(pt)))
for i in range(80):
    n = lens[i % len(lens)] if i < 54 else rnd.randrange(0, 700)
    key, msg = rb(32), rb(n)
    if i % 7 == 0:   # keys with extreme r / s values
        key = bytes([0xff] * 32) if i % 14 == 0 else bytes([0] * 32)
    print("poly", key.hex(), h(msg), poly1305.Poly1305.generate_tag(key, msg).hex())
for i in range(80):
    n = lens[i % len(lens)] if i < 54 else rnd.randrange(0, 700)
    key, nonce, aad, pt = rb(32), rb(12), rb(rnd.choice([0, 1, 12, 16, 33])), rb(n)
    print("aead", key.hex(), nonce.hex(), h(aad), h(pt), ChaCha20Poly1305(key).encrypt(nonce, pt, aad).hex())
for i in range(120):
    sk, pk = rb(32), rb(32)
    if i % 10 == 0:
        pk = bytes([0xff] * 31 + [0x7f])      # u = 2^255 - 1 (non-canonical)
    if i % 10 == 1:
        pk = bytes([0xed] + [0xff] * 30 + [0x7f])  # u = p - 18
    try:
        out = X25519PrivateKey.from_private_bytes(sk).exchange(X25519PublicKey.from_public_bytes(pk))
    except ValueError:                           # low-order input: pyca refuses, so there is nothing to compare with
        continue
    print("x25519", sk.hex(), pk.hex(), out.hex())
for i in range(60):
    key, msg = rb(rnd.choice([0, 5, 32, 64, 65, 131])), rb(rnd.randrange(0, 300))
    m = hmac.HMAC(key, hashes.SHA256())
    m.update(msg)
    print("hmac", h(key), h(msg), m.finalize().hex())
for i in range(60):
    salt, ikm, info, n = rb(rnd.choice([0, 12, 32, 64])), rb(rnd.randrange(1, 80)), rb(rnd.choice([0, 3, 20])), rnd.choice([16, 32, 42, 64, 100])
    print("hkdf", h(salt), h(ikm), h(info), n, HKDF(hashes.SHA256(), n, salt or None, info).derive(ikm).hex())
