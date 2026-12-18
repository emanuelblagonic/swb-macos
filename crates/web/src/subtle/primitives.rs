//! The byte-level algorithms of `crypto.subtle` (ADR 0059), without the engine: SHA-1 and
//! SHA-2 (FIPS 180-4), HMAC (RFC 2104), AES-CTR, AES-CBC (NIST SP 800-38A) and AES-GCM
//! (NIST SP 800-38D) over the `RustCrypto` crates `sha1`, `sha2`, `hmac`, `aes`, `cbc` and
//! `ghash`.
//!
//! GCM is built here from the AES block cipher and `ghash`, not taken from `aes-gcm`: Web
//! Crypto accepts an IV of any length and the tag lengths 32, 64 and 96 to 128 bits, which
//! the generic parameters of `aes-gcm` cannot give at run time. The construction follows
//! the algorithm of SP 800-38D section 7 and is tested against the vectors of the GCM
//! specification and against Chromium's answers. AES-CTR is built here too: Web Crypto's
//! counter wraps inside the low `length` bits, which `ctr` has only for 32, 64 and 128.
//!
//! Every function works through the data in slices of [`SLICE`] bytes and calls `tick` between
//! two of them, so that the caller can check the time limit and the end of a worker during
//! one big call. A `tick` error ends the work and is the result.

use aes::cipher::{
    Array, BlockCipherEncrypt, BlockModeDecrypt, BlockModeEncrypt, InnerIvInit, KeyInit,
};
use aes::{Aes128, Aes256};
use ghash::GHash;
use ghash::universal_hash::UniversalHash;
use hmac::{EagerHash, Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};

/// The bytes between two calls of `tick`.
pub(super) const SLICE: usize = 4 << 20;

/// The size of an AES block.
const BLOCK: usize = 16;

/// A hash function of Web Crypto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    /// The name that the standard gives it (`SHA-256`).
    pub(super) fn name(self) -> &'static str {
        match self {
            Hash::Sha1 => "SHA-1",
            Hash::Sha256 => "SHA-256",
            Hash::Sha384 => "SHA-384",
            Hash::Sha512 => "SHA-512",
        }
    }

    /// The hash of the name `name`, ignoring case.
    pub(super) fn from_name(name: &str) -> Option<Hash> {
        [Hash::Sha1, Hash::Sha256, Hash::Sha384, Hash::Sha512]
            .into_iter()
            .find(|h| h.name().eq_ignore_ascii_case(name))
    }
}

/// The digest of `data`.
pub(super) fn digest<E>(
    hash: Hash,
    data: &[u8],
    mut tick: impl FnMut() -> Result<(), E>,
) -> Result<Vec<u8>, E> {
    fn run<D: Digest, E2>(
        data: &[u8],
        tick: &mut impl FnMut() -> Result<(), E2>,
    ) -> Result<Vec<u8>, E2> {
        let mut state = D::new();
        for part in data.chunks(SLICE) {
            state.update(part);
            tick()?;
        }
        Ok(state.finalize().to_vec())
    }
    match hash {
        Hash::Sha1 => run::<Sha1, E>(data, &mut tick),
        Hash::Sha256 => run::<Sha256, E>(data, &mut tick),
        Hash::Sha384 => run::<Sha384, E>(data, &mut tick),
        Hash::Sha512 => run::<Sha512, E>(data, &mut tick),
    }
}

/// The HMAC of `data` under `key`.
pub(super) fn hmac<E>(
    hash: Hash,
    key: &[u8],
    data: &[u8],
    mut tick: impl FnMut() -> Result<(), E>,
) -> Result<Vec<u8>, E> {
    fn run<D: EagerHash, E2>(
        key: &[u8],
        data: &[u8],
        tick: &mut impl FnMut() -> Result<(), E2>,
    ) -> Result<Vec<u8>, E2> {
        // HMAC takes a key of any length (RFC 2104 section 2).
        let mut state = <Hmac<D> as KeyInit>::new_from_slice(key)
            .unwrap_or_else(|_| unreachable!("HMAC takes any key length"));
        for part in data.chunks(SLICE) {
            state.update(part);
            tick()?;
        }
        Ok(state.finalize().into_bytes().to_vec())
    }
    match hash {
        Hash::Sha1 => run::<Sha1, E>(key, data, &mut tick),
        Hash::Sha256 => run::<Sha256, E>(key, data, &mut tick),
        Hash::Sha384 => run::<Sha384, E>(key, data, &mut tick),
        Hash::Sha512 => run::<Sha512, E>(key, data, &mut tick),
    }
}

/// True if `a` and `b` are equal; the time does not depend on where they differ.
pub(super) fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && std::hint::black_box(a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y))) == 0
}

/// An AES key of 128 or 256 bits (Chromium rejects 192 bits).
#[derive(Clone)]
pub(super) enum AesKey {
    Aes128(Aes128),
    Aes256(Aes256),
}

impl AesKey {
    /// The key for 16 or 32 bytes of key data.
    pub(super) fn new(key: &[u8]) -> Option<AesKey> {
        match key.len() {
            16 => Aes128::new_from_slice(key).ok().map(AesKey::Aes128),
            32 => Aes256::new_from_slice(key).ok().map(AesKey::Aes256),
            _ => None,
        }
    }

    /// The encryption of one block.
    fn encrypt_block(&self, block: [u8; BLOCK]) -> [u8; BLOCK] {
        let mut array = Array::from(block);
        match self {
            AesKey::Aes128(c) => c.encrypt_block(&mut array),
            AesKey::Aes256(c) => c.encrypt_block(&mut array),
        }
        array.into()
    }

    /// Encrypts the blocks in place.
    fn encrypt_blocks(&self, blocks: &mut [Array<u8, aes::cipher::consts::U16>]) {
        match self {
            AesKey::Aes128(c) => c.encrypt_blocks(blocks),
            AesKey::Aes256(c) => c.encrypt_blocks(blocks),
        }
    }
}

/// XORs the keystream blocks into `data` (the last block may be partial).
fn xor_blocks(data: &mut [u8], blocks: &[Array<u8, aes::cipher::consts::U16>]) {
    for (part, block) in data.chunks_mut(BLOCK).zip(blocks) {
        for (byte, key) in part.iter_mut().zip(block.iter()) {
            *byte ^= key;
        }
    }
}

/// The counter block after `blocks` increments of its low `bits` bits (`1..=128`); the bits
/// above stay (Web Crypto AES-CTR: the counter wraps inside `length`).
fn counter_at(start: u128, bits: u32, blocks: u128) -> u128 {
    if bits >= 128 {
        return start.wrapping_add(blocks);
    }
    let mask = (1u128 << bits) - 1;
    (start & !mask) | (start.wrapping_add(blocks) & mask)
}

/// Encrypts or decrypts `data` in place with the keystream of AES in counter mode: block `i` is
/// `AES(counter_at(counter, bits, i))`. The caller makes sure that the data has at most
/// 2^bits blocks.
fn ctr_apply<E>(
    key: &AesKey,
    counter: u128,
    bits: u32,
    data: &mut [u8],
    tick: &mut impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    const PARALLEL: usize = 32;
    let mut index: u128 = 0;
    let mut since_tick = 0;
    for part in data.chunks_mut(PARALLEL * BLOCK) {
        let n = part.len().div_ceil(BLOCK);
        let mut blocks = [Array::<u8, aes::cipher::consts::U16>::default(); PARALLEL];
        for (k, block) in blocks.iter_mut().take(n).enumerate() {
            *block = Array::from(counter_at(counter, bits, index + k as u128).to_be_bytes());
        }
        if let Some(used) = blocks.get_mut(..n) {
            key.encrypt_blocks(used);
            xor_blocks(part, used);
        }
        index += n as u128;
        since_tick += part.len();
        if since_tick >= SLICE {
            since_tick = 0;
            tick()?;
        }
    }
    Ok(())
}

/// AES-CTR (Web Crypto "AES-CTR"): the data under the counter block `counter` whose low `bits`
/// bits count. `None` if the data has more than 2^bits blocks.
pub(super) fn aes_ctr<E>(
    key: &AesKey,
    counter: [u8; BLOCK],
    bits: u32,
    mut data: Vec<u8>,
    mut tick: impl FnMut() -> Result<(), E>,
) -> Result<Option<Vec<u8>>, E> {
    let blocks = data.len().div_ceil(BLOCK) as u128;
    if bits < 128 && blocks > (1u128 << bits) {
        return Ok(None);
    }
    ctr_apply(
        key,
        u128::from_be_bytes(counter),
        bits,
        &mut data,
        &mut tick,
    )?;
    Ok(Some(data))
}

/// The padding length of PKCS #7 for `length` bytes (RFC 5652 section 6.3).
fn padding(length: usize) -> usize {
    BLOCK - length % BLOCK
}

/// AES-CBC with PKCS #7 padding: the encryption of `data`.
pub(super) fn aes_cbc_encrypt<E>(
    key: &AesKey,
    iv: &[u8; BLOCK],
    mut data: Vec<u8>,
    mut tick: impl FnMut() -> Result<(), E>,
) -> Result<Vec<u8>, E> {
    let pad = padding(data.len());
    data.extend(std::iter::repeat_n(pad as u8, pad));
    let iv = Array::from(*iv);
    macro_rules! run {
        ($cipher:expr) => {{
            let mut mode = cbc::Encryptor::inner_iv_init($cipher.clone(), &iv);
            for part in data.chunks_mut(SLICE) {
                let (blocks, _) = Array::slice_as_chunks_mut(part);
                mode.encrypt_blocks(blocks);
                tick()?;
            }
        }};
    }
    match key {
        AesKey::Aes128(c) => run!(c),
        AesKey::Aes256(c) => run!(c),
    }
    Ok(data)
}

/// AES-CBC with PKCS #7 padding: the decryption of `data`, `None` if the length or the padding
/// is wrong.
pub(super) fn aes_cbc_decrypt<E>(
    key: &AesKey,
    iv: &[u8; BLOCK],
    mut data: Vec<u8>,
    mut tick: impl FnMut() -> Result<(), E>,
) -> Result<Option<Vec<u8>>, E> {
    if data.is_empty() || !data.len().is_multiple_of(BLOCK) {
        return Ok(None);
    }
    let iv = Array::from(*iv);
    macro_rules! run {
        ($cipher:expr) => {{
            let mut mode = cbc::Decryptor::inner_iv_init($cipher.clone(), &iv);
            for part in data.chunks_mut(SLICE) {
                let (blocks, _) = Array::slice_as_chunks_mut(part);
                mode.decrypt_blocks(blocks);
                tick()?;
            }
        }};
    }
    match key {
        AesKey::Aes128(c) => run!(c),
        AesKey::Aes256(c) => run!(c),
    }
    let Some(&pad) = data.last() else {
        return Ok(None);
    };
    let pad_len = usize::from(pad);
    let valid = (1..=BLOCK).contains(&pad_len)
        && data
            .get(data.len().saturating_sub(pad_len)..)
            .is_some_and(|tail| tail.iter().all(|&b| b == pad));
    if !valid {
        return Ok(None);
    }
    data.truncate(data.len() - pad_len);
    Ok(Some(data))
}

/// The state of the GCM construction for one key and one IV: the hash key, the first counter
/// block and the mask of the tag.
struct Gcm<'a> {
    key: &'a AesKey,
    hash_key: [u8; BLOCK],
    /// `J0` of SP 800-38D section 7.1, step 2.
    j0: u128,
}

impl<'a> Gcm<'a> {
    fn new(key: &'a AesKey, iv: &[u8]) -> Gcm<'a> {
        let hash_key = key.encrypt_block([0; BLOCK]);
        let j0 = if iv.len() == 12 {
            let mut block = [0u8; BLOCK];
            block[..12].copy_from_slice(iv);
            block[15] = 1;
            u128::from_be_bytes(block)
        } else {
            // J0 = GHASH(IV padded || 0^64 || [len(IV) in bits]_64).
            let mut hash = GHash::new(&Array::from(hash_key));
            hash.update_padded(iv);
            hash.update_padded(&length_block(0, iv.len() as u64));
            u128::from_be_bytes(hash.finalize().into())
        };
        Gcm { key, hash_key, j0 }
    }

    /// The tag over the associated data and the ciphertext, before the truncation.
    fn tag<E>(
        &self,
        aad: &[u8],
        ciphertext: &[u8],
        tick: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<[u8; BLOCK], E> {
        let mut hash = GHash::new(&Array::from(self.hash_key));
        hash.update_padded(aad);
        for part in ciphertext.chunks(SLICE) {
            // Only the last part is not a multiple of the block size, and its padding is
            // the one of the construction.
            hash.update_padded(part);
            tick()?;
        }
        hash.update_padded(&length_block(aad.len() as u64, ciphertext.len() as u64));
        let mask = self.key.encrypt_block(self.j0.to_be_bytes());
        let mut tag: [u8; BLOCK] = hash.finalize().into();
        for (t, m) in tag.iter_mut().zip(mask) {
            *t ^= m;
        }
        Ok(tag)
    }

    /// The keystream applied to `data` (the counter `inc32(J0)` and on).
    fn apply<E>(&self, data: &mut [u8], tick: &mut impl FnMut() -> Result<(), E>) -> Result<(), E> {
        // `inc32` increments the low 32 bits and keeps the rest.
        ctr_apply(self.key, counter_at(self.j0, 32, 1), 32, data, tick)
    }
}

/// `[bits of a]_64 || [bits of b]_64` for the lengths in bytes.
fn length_block(a: u64, b: u64) -> [u8; BLOCK] {
    let mut block = [0u8; BLOCK];
    block[..8].copy_from_slice(&a.wrapping_mul(8).to_be_bytes());
    block[8..].copy_from_slice(&b.wrapping_mul(8).to_be_bytes());
    block
}

/// AES-GCM encryption: the ciphertext followed by the tag of `tag_bits` bits (a multiple of 8,
/// at most 128). `iv` is not empty.
pub(super) fn aes_gcm_encrypt<E>(
    key: &AesKey,
    iv: &[u8],
    aad: &[u8],
    tag_bits: usize,
    mut data: Vec<u8>,
    mut tick: impl FnMut() -> Result<(), E>,
) -> Result<Vec<u8>, E> {
    let gcm = Gcm::new(key, iv);
    gcm.apply(&mut data, &mut tick)?;
    let tag = gcm.tag(aad, &data, &mut tick)?;
    data.extend_from_slice(tag.get(..tag_bits / 8).unwrap_or(&tag));
    Ok(data)
}

/// AES-GCM decryption of the ciphertext with its tag (`data`): the plaintext, `None` if the tag
/// is wrong or `data` is shorter than the tag.
pub(super) fn aes_gcm_decrypt<E>(
    key: &AesKey,
    iv: &[u8],
    aad: &[u8],
    tag_bits: usize,
    mut data: Vec<u8>,
    mut tick: impl FnMut() -> Result<(), E>,
) -> Result<Option<Vec<u8>>, E> {
    let tag_len = tag_bits / 8;
    let Some(split) = data.len().checked_sub(tag_len) else {
        return Ok(None);
    };
    let gcm = Gcm::new(key, iv);
    let received = data.split_off(split);
    let expected = gcm.tag(aad, &data, &mut tick)?;
    if !equal(expected.get(..tag_len).unwrap_or(&expected), &received) {
        return Ok(None);
    }
    gcm.apply(&mut data, &mut tick)?;
    Ok(Some(data))
}

#[cfg(test)]
mod tests {
    use super::super::vectors;
    use super::*;

    /// The error of a `tick` that never fails.
    type Never = std::convert::Infallible;

    #[allow(clippy::unnecessary_wraps, reason = "the shape of the `tick` argument")]
    fn tick() -> Result<(), Never> {
        Ok(())
    }

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write;
        bytes.iter().fold(String::new(), |mut text, b| {
            let _ = write!(text, "{b:02x}");
            text
        })
    }

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len() / 2)
            .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).expect("hex digits"))
            .collect()
    }

    /// The input of the vectors of `vectors.rs`.
    fn bytes(n: usize, seed: usize) -> Vec<u8> {
        (0..n)
            .map(|i| ((i * 7 + seed * 13 + 3) & 255) as u8)
            .collect()
    }

    fn digest_hex(hash: Hash, data: &[u8]) -> String {
        hex(&digest(hash, data, tick).unwrap())
    }

    fn hash_named(name: &str) -> Hash {
        Hash::from_name(name).expect("a hash name")
    }

    fn key(bytes: &[u8]) -> AesKey {
        AesKey::new(bytes).expect("a key of 16 or 32 bytes")
    }

    #[test]
    fn sha_of_the_examples_of_fips_180_4() {
        let two_blocks = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        let long = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
        let million = vec![b'a'; 1_000_000];
        for (hash, data, expected) in [
            (
                Hash::Sha1,
                &b"abc"[..],
                "a9993e364706816aba3e25717850c26c9cd0d89d",
            ),
            (
                Hash::Sha1,
                two_blocks,
                "84983e441c3bd26ebaae4aa1f95129e5e54670f1",
            ),
            (
                Hash::Sha1,
                &million,
                "34aa973cd4c4daa4f61eeb2bdbad27316534016f",
            ),
            (
                Hash::Sha256,
                b"abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                Hash::Sha256,
                b"",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                Hash::Sha256,
                two_blocks,
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                Hash::Sha256,
                &million,
                "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
            ),
            (
                Hash::Sha384,
                b"abc",
                "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7",
            ),
            (
                Hash::Sha384,
                long,
                "09330c33f71147e83d192fc782cd1b4753111b173b3b05d22fa08086e3b0f712fcc7c71a557e2db966c3e9fa91746039",
            ),
            (
                Hash::Sha512,
                b"abc",
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            ),
            (
                Hash::Sha512,
                long,
                "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909",
            ),
        ] {
            assert_eq!(
                digest_hex(hash, data),
                expected,
                "{hash:?} of {} bytes",
                data.len()
            );
        }
    }

    #[test]
    fn digests_match_chromium_at_the_block_edges() {
        for (hash, n, expected) in vectors::DIGEST {
            assert_eq!(
                digest_hex(hash_named(hash), &bytes(*n, 13)),
                *expected,
                "{hash} {n}"
            );
        }
    }

    #[test]
    fn a_digest_of_several_slices_is_the_digest_of_the_whole() {
        let data = bytes(SLICE * 2 + 5, 1);
        let mut ticks = 0;
        let whole = digest(Hash::Sha256, &data, || {
            ticks += 1;
            Ok::<(), Never>(())
        })
        .unwrap();
        assert_eq!(ticks, 3);
        let mut state = Sha256::new();
        state.update(&data);
        assert_eq!(whole, state.finalize().to_vec());
    }

    #[test]
    fn a_failing_tick_ends_the_work() {
        let data = bytes(SLICE * 3, 1);
        let mut calls = 0;
        let result = digest(Hash::Sha1, &data, || {
            calls += 1;
            if calls == 2 { Err("stop") } else { Ok(()) }
        });
        assert_eq!(result, Err("stop"));
        let aes = key(&[1; 16]);
        let result = aes_ctr(&aes, [0; 16], 128, vec![0; SLICE * 2], || Err("stop"));
        assert_eq!(result.err(), Some("stop"));
    }

    #[test]
    fn hmac_of_the_test_cases_of_rfc_4231() {
        let long_key = [0xaa; 131];
        let cases: [(&[u8], &[u8], [&str; 3]); 6] = [
            (&[0x0b; 20], b"Hi There", [
                "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
                "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6",
                "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cdedaa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854",
            ]),
            (b"Jefe", b"what do ya want for nothing?", [
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
                "af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e8e2240ca5e69e2c78b3239ecfab21649",
                "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737",
            ]),
            (&[0xaa; 20], &[0xdd; 50], [
                "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe",
                "88062608d3e6ad8a0aa2ace014c8a86f0aa635d947ac9febe83ef4e55966144b2a5ab39dc13814b94e3ab6e101a34f27",
                "fa73b0089d56a284efb0f0756c890be9b1b5dbdd8ee81a3655f83e33b2279d39bf3e848279a722c806b485a47e67c807b946a337bee8942674278859e13292fb",
            ]),
            (&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25], &[0xcd; 50], [
                "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b",
                "3e8a69b7783c25851933ab6290af6ca77a9981480850009cc5577c6e1f573b4e6801dd23c4a7d679ccf8a386c674cffb",
                "b0ba465637458c6990e5a8c5f61d4af7e576d97ff94b872de76f8050361ee3dba91ca5c11aa25eb4d679275cc5788063a5f19741120c4f2de2adebeb10a298dd",
            ]),
            (&long_key, b"Test Using Larger Than Block-Size Key - Hash Key First", [
                "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
                "4ece084485813e9088d2c63a041bc5b44f9ef1012a2b588f3cd11f05033ac4c60c2ef6ab4030fe8296248df163f44952",
                "80b24263c7c1a3ebb71493c1dd7be8b49b46d1f41b4aeec1121b013783f8f3526b56d037e05f2598bd0fd2215d6a1e5295e64f73f63f0aec8b915a985d786598",
            ]),
            (&long_key, b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm.", [
                "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2",
                "6617178e941f020d351e2f254e8fd32c602420feb0b8fb9adccebb82461e99c5a678cc31e799176d3860e6110c46523e",
                "e37b6a775dc87dbaa4dfa9f96e5e3ffddebd71f8867289865df5a32d20cdc944b6022cac3c4982b10d5eeb55c3e4de15134676fb6de0446065c97440fa8c6a58",
            ]),
        ];
        for (key, data, expected) in cases {
            for (hash, expected) in [Hash::Sha256, Hash::Sha384, Hash::Sha512]
                .into_iter()
                .zip(expected)
            {
                assert_eq!(
                    hex(&hmac(hash, key, data, tick).unwrap()),
                    expected,
                    "{hash:?}"
                );
            }
        }
    }

    #[test]
    fn hmac_matches_chromium_for_each_hash_and_key_length() {
        for (hash, key_hex, bits, data_len, expected) in vectors::HMAC {
            let mut key = unhex(key_hex);
            if *bits != 0 {
                // What `importKey` makes of a key of `bits` bits.
                key.truncate(bits.div_ceil(8) as usize);
                if bits % 8 != 0
                    && let Some(last) = key.last_mut()
                {
                    *last &= 0xFF << (8 - bits % 8);
                }
            }
            let mac = hmac(hash_named(hash), &key, &bytes(*data_len, 12), tick).unwrap();
            assert_eq!(hex(&mac), *expected, "{hash} {key_hex} {bits}");
        }
    }

    #[test]
    fn equal_compares_all_bytes() {
        assert!(equal(b"abc", b"abc"));
        assert!(!equal(b"abc", b"abd"));
        assert!(!equal(b"abc", b"ab"));
        assert!(equal(b"", b""));
    }

    const NIST_PLAINTEXT: &str = "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710";

    #[test]
    fn aes_cbc_of_sp_800_38a_f_2() {
        let iv: [u8; 16] = unhex("000102030405060708090a0b0c0d0e0f")
            .try_into()
            .unwrap();
        for (key_hex, expected) in [
            (
                "2b7e151628aed2a6abf7158809cf4f3c",
                "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b273bed6b8e3c1743b7116e69e222295163ff1caa1681fac09120eca307586e1a7",
            ),
            (
                "603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4",
                "f58c4c04d6e5f1ba779eabfb5f7bfbd69cfc4e967edb808d679f777bc6702c7d39f23369a9d9bacfa530e26304231461b2eb05e2c39be9fcda6c19078c6a9d1b",
            ),
        ] {
            let aes = key(&unhex(key_hex));
            let encrypted = aes_cbc_encrypt(&aes, &iv, unhex(NIST_PLAINTEXT), tick).unwrap();
            // The standard has no padding; PKCS #7 adds one more block.
            assert_eq!(encrypted.len(), 80);
            assert_eq!(hex(&encrypted[..64]), expected);
            let decrypted = aes_cbc_decrypt(&aes, &iv, encrypted, tick).unwrap();
            assert_eq!(decrypted.map(|d| hex(&d)), Some(NIST_PLAINTEXT.to_owned()));
        }
    }

    #[test]
    fn aes_cbc_matches_chromium_and_rejects_bad_padding() {
        let iv: [u8; 16] = bytes(16, 6).try_into().unwrap();
        for (key_len, data_len, expected) in vectors::CBC {
            let aes = key(&bytes(*key_len, 5));
            let encrypted = aes_cbc_encrypt(&aes, &iv, bytes(*data_len, 7), tick).unwrap();
            assert_eq!(hex(&encrypted), *expected, "{key_len} {data_len}");
            let back = aes_cbc_decrypt(&aes, &iv, encrypted, tick).unwrap();
            assert_eq!(back, Some(bytes(*data_len, 7)));
        }
        let aes = key(&[9; 16]);
        for bad in [vec![], vec![0; 15], vec![0; 17], vec![0; 16], vec![7; 32]] {
            // All-zero blocks decrypt to data whose last byte is no valid padding (with the
            // chosen key): the test only needs "not a panic, and `None` for a bad length".
            let result = aes_cbc_decrypt(&aes, &iv, bad.clone(), tick).unwrap();
            if bad.len() % 16 != 0 || bad.is_empty() {
                assert_eq!(result, None);
            }
        }
        // A valid padding byte that is wrong in the block before it.
        let encrypted = aes_cbc_encrypt(&aes, &iv, vec![1; 16], tick).unwrap();
        let mut broken = encrypted.clone();
        if let Some(last) = broken.last_mut() {
            *last ^= 0x55;
        }
        assert_eq!(aes_cbc_decrypt(&aes, &iv, broken, tick).unwrap(), None);
    }

    #[test]
    fn aes_ctr_of_sp_800_38a_f_5() {
        let counter: [u8; 16] = unhex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff")
            .try_into()
            .unwrap();
        for (key_hex, expected) in [
            (
                "2b7e151628aed2a6abf7158809cf4f3c",
                "874d6191b620e3261bef6864990db6ce9806f66b7970fdff8617187bb9fffdff5ae4df3edbd5d35e5b4f09020db03eab1e031dda2fbe03d1792170a0f3009cee",
            ),
            (
                "603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4",
                "601ec313775789a5b7a7f504bbf3d228f443e3ca4d62b59aca84e990cacaf5c52b0930daa23de94ce87017ba2d84988ddfc9c58db67aada613c2dd08457941a6",
            ),
        ] {
            let aes = key(&unhex(key_hex));
            let encrypted = aes_ctr(&aes, counter, 128, unhex(NIST_PLAINTEXT), tick).unwrap();
            assert_eq!(
                encrypted.as_ref().map(|e| hex(e)),
                Some(expected.to_owned())
            );
            let decrypted = aes_ctr(&aes, counter, 128, unhex(expected), tick).unwrap();
            assert_eq!(decrypted.map(|d| hex(&d)), Some(NIST_PLAINTEXT.to_owned()));
        }
    }

    #[test]
    fn aes_ctr_matches_chromium_with_counters_that_wrap() {
        for (key_len, bits, data_len, counter, expected) in vectors::CTR {
            let counter: [u8; 16] = unhex(counter).try_into().unwrap();
            let result = aes_ctr(
                &key(&bytes(*key_len, 8)),
                counter,
                *bits,
                bytes(*data_len, 10),
                tick,
            )
            .unwrap();
            assert_eq!(
                result.map(|r| hex(&r)),
                Some((*expected).to_owned()),
                "{key_len} {bits} {data_len}"
            );
        }
    }

    #[test]
    fn aes_ctr_refuses_more_blocks_than_the_counter_has() {
        let aes = key(&[3; 16]);
        let run = |bits, len| aes_ctr(&aes, [0; 16], bits, vec![0; len], tick).unwrap();
        assert!(run(1, 32).is_some());
        assert!(run(1, 33).is_none());
        assert!(run(2, 64).is_some());
        assert!(run(2, 65).is_none());
        assert!(run(8, 256 * 16).is_some());
        assert!(run(8, 256 * 16 + 1).is_none());
        assert!(run(128, 1000).is_some());
        assert_eq!(run(1, 0), Some(vec![]));
    }

    /// GCM: the vectors of "The Galois/Counter Mode of Operation" (`McGrew` and Viega, 2005),
    /// test cases 1 to 5, 14 and 16, and the answer of Chromium for an IV of 60 bytes.
    #[test]
    fn aes_gcm_of_the_gcm_specification() {
        let z16 = "00000000000000000000000000000000";
        let k3 = "feffe9928665731c6d6a8f9467308308";
        let p3 = "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255";
        let p4 = &p3[..p3.len() - 8];
        let a4 = "feedfacedeadbeeffeedfacedeadbeefabaddad2";
        let iv12 = "cafebabefacedbaddecaf888";
        let zero_iv = "000000000000000000000000";
        let cases: [(&str, &str, &str, &str, &str); 8] = [
            (z16, zero_iv, "", "", "58e2fccefa7e3061367f1d57a4e7455a"),
            (
                z16,
                zero_iv,
                z16,
                "",
                "0388dace60b6a392f328c2b971b2fe78ab6e47d42cec13bdf53a67b21257bddf",
            ),
            (
                k3,
                iv12,
                p3,
                "",
                "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091473f59854d5c2af327cd64a62cf35abd2ba6fab4",
            ),
            (
                k3,
                iv12,
                p4,
                a4,
                "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e0915bc94fbc3221a5db94fae95ae7121a47",
            ),
            (
                k3,
                "cafebabefacedbad",
                p4,
                a4,
                "61353b4c2806934a777ff51fa22a4755699b2a714fcdc6f83766e5f97b6c742373806900e49f24b22b097544d4896b424989b5e1ebac0f07c23f45983612d2e79e3b0785561be14aaca2fccb",
            ),
            (
                "0000000000000000000000000000000000000000000000000000000000000000",
                zero_iv,
                z16,
                "",
                "cea7403d4d606b6e074ec5d3baf39d18d0d1c8a799996bf0265b98b5d48ab919",
            ),
            (
                "feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308",
                iv12,
                p4,
                a4,
                "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f66276fc6ece0f4e1768cddf8853bb2d551b",
            ),
            (
                k3,
                "9313225df88406e555909c5aff5269aa6a7a9538534f7da1e4c303d2a318a728c3c0c95156809539fcf0e2429a6b525416aedbf5a0de6a57a637b39b534efd8b",
                p4,
                a4,
                "d5a8bc3eab7167590b9907df4eb58ac40b7ce09ac35d53132cf475ced2ee8c9c2303556f97bbacf65297fff5a7f501522ed860ebce6177622c4a7f78bd2295a7ec3293e3923aa67b0fa664a1",
            ),
        ];
        for (n, (key_hex, iv, plaintext, aad, expected)) in cases.into_iter().enumerate() {
            let aes = key(&unhex(key_hex));
            let encrypted =
                aes_gcm_encrypt(&aes, &unhex(iv), &unhex(aad), 128, unhex(plaintext), tick)
                    .unwrap();
            assert_eq!(hex(&encrypted), expected, "case {n}");
            let decrypted =
                aes_gcm_decrypt(&aes, &unhex(iv), &unhex(aad), 128, encrypted, tick).unwrap();
            assert_eq!(
                decrypted.map(|d| hex(&d)),
                Some(plaintext.to_owned()),
                "case {n}"
            );
        }
    }

    #[test]
    fn aes_gcm_matches_chromium_for_each_iv_and_tag_length() {
        for (key_len, iv_len, aad_len, tag, data_len, expected) in vectors::GCM {
            let aes = key(&bytes(*key_len, 1));
            let (iv, aad, data) = (bytes(*iv_len, 2), bytes(*aad_len, 3), bytes(*data_len, 4));
            let encrypted =
                aes_gcm_encrypt(&aes, &iv, &aad, *tag as usize, data.clone(), tick).unwrap();
            assert_eq!(
                hex(&encrypted),
                *expected,
                "{key_len} {iv_len} {aad_len} {tag} {data_len}"
            );
            let decrypted =
                aes_gcm_decrypt(&aes, &iv, &aad, *tag as usize, encrypted, tick).unwrap();
            assert_eq!(decrypted, Some(data));
        }
    }

    #[test]
    fn aes_gcm_refuses_a_changed_message_a_changed_tag_and_short_data() {
        let aes = key(&[5; 32]);
        let (iv, aad) = (vec![1; 12], vec![2; 7]);
        let sealed = aes_gcm_encrypt(&aes, &iv, &aad, 128, vec![9; 40], tick).unwrap();
        for position in [0, 39, 40, 55] {
            let mut broken = sealed.clone();
            broken[position] ^= 1;
            assert_eq!(
                aes_gcm_decrypt(&aes, &iv, &aad, 128, broken, tick).unwrap(),
                None
            );
        }
        assert_eq!(
            aes_gcm_decrypt(&aes, &iv, &[], 128, sealed.clone(), tick).unwrap(),
            None
        );
        assert_eq!(
            aes_gcm_decrypt(&aes, &[1; 13], &aad, 128, sealed.clone(), tick).unwrap(),
            None
        );
        assert_eq!(
            aes_gcm_decrypt(&aes, &iv, &aad, 128, vec![0; 15], tick).unwrap(),
            None
        );
        assert_eq!(
            aes_gcm_decrypt(&aes, &iv, &aad, 32, vec![0; 3], tick).unwrap(),
            None
        );
        // A shorter tag is the start of the full one.
        let short = aes_gcm_encrypt(&aes, &iv, &aad, 32, vec![9; 40], tick).unwrap();
        assert_eq!(short, sealed[..44]);
    }

    #[test]
    fn aes_keys_have_16_or_32_bytes() {
        for n in [0, 1, 15, 17, 24, 31, 33, 64] {
            assert!(AesKey::new(&vec![0; n]).is_none(), "{n}");
        }
        assert!(AesKey::new(&[0; 16]).is_some() && AesKey::new(&[0; 32]).is_some());
    }

    #[test]
    fn big_inputs_cross_the_slices() {
        // Three slices and a part: CTR, CBC and GCM give the same as one pass over the blocks
        // would (the counter and the chain go on across the slices).
        let aes = key(&[7; 16]);
        let data = bytes(SLICE * 2 + 37, 3);
        let ctr = aes_ctr(&aes, [1; 16], 128, data.clone(), tick)
            .unwrap()
            .unwrap();
        let first = aes_ctr(&aes, [1; 16], 128, data[..SLICE].to_vec(), tick)
            .unwrap()
            .unwrap();
        assert_eq!(ctr[..SLICE], first[..]);
        let blocks = (SLICE / 16) as u128;
        let counter = (u128::from_be_bytes([1; 16]).wrapping_add(blocks)).to_be_bytes();
        let second = aes_ctr(&aes, counter, 128, data[SLICE..].to_vec(), tick)
            .unwrap()
            .unwrap();
        assert_eq!(ctr[SLICE..], second[..]);
        let iv = [4; 16];
        let encrypted = aes_cbc_encrypt(&aes, &iv, data.clone(), tick).unwrap();
        assert_eq!(
            aes_cbc_decrypt(&aes, &iv, encrypted, tick).unwrap(),
            Some(data.clone())
        );
        let sealed = aes_gcm_encrypt(&aes, &[3; 12], &[], 128, data.clone(), tick).unwrap();
        assert_eq!(
            aes_gcm_decrypt(&aes, &[3; 12], &[], 128, sealed, tick).unwrap(),
            Some(data)
        );
    }
}
