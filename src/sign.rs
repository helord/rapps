//! Signs an APK in place with APK Signature Scheme v2 (Android 7 and later), using a key made on
//! first use and kept in %APPDATA%\rapps, so repeated exports of one app can update each other.

use rcgen::{PublicKeyData, SigningKey};
use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const MAGIC: &[u8; 16] = b"APK Sig Block 42";
const V2_ID: u32 = 0x7109_871a;
const ECDSA_SHA256: u32 = 0x0201;
/// Must match `ECDSA_SHA256` (rcgen's default is P-384)
static ALG: &rcgen::SignatureAlgorithm = &rcgen::PKCS_ECDSA_P256_SHA256;
const CHUNK: usize = 1 << 20;

pub struct Signer {
    key: rcgen::KeyPair,
    cert: Vec<u8>,
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

impl Signer {
    fn generate() -> io::Result<Self> {
        let key = rcgen::KeyPair::generate_for(ALG).map_err(other)?;
        let mut p = rcgen::CertificateParams::default();
        p.distinguished_name = rcgen::DistinguishedName::new();
        p.distinguished_name.push(rcgen::DnType::CommonName, "rapps");
        let cert = p.self_signed(&key).map_err(other)?.der().to_vec();
        Ok(Signer { key, cert })
    }

    /// The key kept in `dir`, or a new one stored there when there is none. Files that are there
    /// but cannot be used are an error: replacing them would lose the key for good.
    pub fn load(dir: &Path) -> io::Result<Self> {
        let (k, c) = (dir.join("signing-key.der"), dir.join("signing-cert.der"));
        let bad = |why: &str| {
            other(format!(
                "서명 키를 사용할 수 없습니다: {why}\n기존 키를 지키기 위해 새로 만들지 않았습니다. {} 폴더의 signing-key.der와 signing-cert.der를 원래 PC에서 함께 복사해 오세요. 새 키로 시작하려면 남아 있는 파일을 다른 곳으로 옮긴 뒤 다시 시도하세요.",
                dir.display()
            ))
        };
        let read = |p: &Path| match std::fs::read(p) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(bad(&e.to_string())),
        };
        match (read(&k)?, read(&c)?) {
            (Some(key), Some(cert)) => {
                let key = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&key.into(), ALG).map_err(|_| bad("signing-key.der가 손상되었습니다."))?;
                // Only a pair that belongs together gives a valid signature
                let spki = key.subject_public_key_info();
                if !cert.windows(spki.len()).any(|w| w == spki) {
                    return Err(bad("두 파일이 서로 맞지 않습니다."));
                }
                Ok(Signer { key, cert })
            }
            (Some(_), None) => Err(bad("signing-cert.der가 없습니다.")),
            (None, Some(_)) => Err(bad("signing-key.der가 없습니다.")),
            (None, None) => {
                let s = Self::generate()?;
                std::fs::create_dir_all(dir)?;
                write_new(&k, &s.key.serialize_der())?;
                if let Err(e) = write_new(&c, &s.cert) {
                    // Half a pair would be refused next time
                    let _ = std::fs::remove_file(&k);
                    return Err(e);
                }
                Ok(s)
            }
        }
    }
}

/// Writes a file that must not exist yet; leaves nothing behind when that fails.
fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    let r = f.write_all(data).and_then(|_| f.sync_all());
    drop(f);
    if r.is_err() {
        let _ = std::fs::remove_file(path);
    }
    r
}

/// `data` behind its length.
fn lp(data: &[u8]) -> Vec<u8> {
    let mut v = (data.len() as u32).to_le_bytes().to_vec();
    v.extend_from_slice(data);
    v
}

fn with_id(id: u32, data: &[u8]) -> Vec<u8> {
    let mut v = id.to_le_bytes().to_vec();
    v.extend_from_slice(data);
    v
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

struct Layout {
    /// End of the zip entries (start of an old signing block, if there is one)
    entries: u64,
    directory: Vec<u8>,
    eocd: Vec<u8>,
}

fn layout(f: &mut (impl Read + Seek)) -> io::Result<Layout> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "올바른 APK 파일이 아닙니다.");
    let len = f.seek(SeekFrom::End(0))?;
    let tail_len = len.min(22 + 0xFFFF);
    f.seek(SeekFrom::Start(len - tail_len))?;
    let mut tail = Vec::new();
    f.read_to_end(&mut tail)?;
    let at = (0..tail.len().saturating_sub(21)).rev().find(|&i| tail[i..].starts_with(b"PK\x05\x06") && i + 22 + u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize == tail.len()).ok_or_else(bad)?;
    let eocd = tail.split_off(at);
    let (size, start) = (u32_at(&eocd, 12) as u64, u32_at(&eocd, 16) as u64);
    if start + size != len - eocd.len() as u64 {
        return Err(bad());
    }
    f.seek(SeekFrom::Start(start))?;
    let mut directory = vec![0; size as usize];
    f.read_exact(&mut directory)?;
    let mut entries = start;
    if start >= 32 {
        let mut foot = [0u8; 24];
        f.seek(SeekFrom::Start(start - 24))?;
        f.read_exact(&mut foot)?;
        if &foot[8..] == MAGIC {
            let n = u64::from_le_bytes(foot[..8].try_into().unwrap());
            entries = n.checked_add(8).and_then(|n| start.checked_sub(n)).ok_or_else(bad)?;
        }
    }
    Ok(Layout { entries, directory, eocd })
}

/// The first `n` bytes of `b`, which is left with the rest.
fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (first, rest) = b.split_at_checked(n)?;
    *b = rest;
    Some(first)
}

/// What stands behind its own length in `b`.
fn part<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = u32::from_le_bytes(take(b, 4)?.try_into().ok()?);
    take(b, n as usize)
}

/// The certificate in a signing block (v2).
fn certificate(mut block: &[u8]) -> Option<&[u8]> {
    loop {
        let n = u64::from_le_bytes(take(&mut block, 8)?.try_into().ok()?);
        let mut pair = take(&mut block, usize::try_from(n).ok()?)?;
        if take(&mut pair, 4)? != V2_ID.to_le_bytes() {
            continue;
        }
        let mut signer = part(&mut part(&mut pair)?)?;
        let mut signed = part(&mut signer)?;
        part(&mut signed)?;
        return part(&mut part(&mut signed)?);
    }
}

/// Whether rapps signed this APK, with the key of this PC or of another one: they all have a
/// certificate for this name. Such an app was changed or merged.
pub fn by_rapps(f: &mut (impl Read + Seek)) -> io::Result<bool> {
    /// commonName = UTF8String "rapps"
    const NAME: &[u8] = b"\x06\x03\x55\x04\x03\x0c\x05rapps";
    let l = layout(f)?;
    let end = u32_at(&l.eocd, 16) as u64;
    if end < l.entries + 32 {
        return Ok(false);
    }
    f.seek(SeekFrom::Start(l.entries + 8))?;
    let mut block = Vec::new();
    f.take(end - l.entries - 32).read_to_end(&mut block)?;
    Ok(certificate(&block).is_some_and(|c| c.windows(NAME.len()).any(|w| w == NAME)))
}

/// Adds the digest of every 1 MB piece of `r`; returns how many there were.
fn chunk_digests(mut r: impl Read, out: &mut Vec<u8>) -> io::Result<u32> {
    let mut buf = vec![0; CHUNK];
    let mut n = 0;
    loop {
        let mut got = 0;
        while got < CHUNK {
            match r.read(&mut buf[got..])? {
                0 => break,
                k => got += k,
            }
        }
        if got == 0 {
            return Ok(n);
        }
        let mut c = ring::digest::Context::new(&ring::digest::SHA256);
        c.update(&[0xa5]);
        c.update(&(got as u32).to_le_bytes());
        c.update(&buf[..got]);
        out.extend_from_slice(c.finish().as_ref());
        n += 1;
    }
}

pub fn sign(apk: &Path, s: &Signer) -> io::Result<()> {
    let mut f = OpenOptions::new().read(true).write(true).open(apk)?;
    let mut l = layout(&mut f)?;
    // For the digest the directory counts as starting where the signing block will be
    l.eocd[16..20].copy_from_slice(&(l.entries as u32).to_le_bytes());
    let mut all = Vec::new();
    f.seek(SeekFrom::Start(0))?;
    let mut n = chunk_digests((&mut f).take(l.entries), &mut all)?;
    n += chunk_digests(&l.directory[..], &mut all)?;
    n += chunk_digests(&l.eocd[..], &mut all)?;
    let mut top = vec![0x5a];
    top.extend_from_slice(&n.to_le_bytes());
    top.extend_from_slice(&all);
    let digest = ring::digest::digest(&ring::digest::SHA256, &top);

    let digests = lp(&lp(&with_id(ECDSA_SHA256, &lp(digest.as_ref()))));
    let certs = lp(&lp(&s.cert));
    let signed = [digests, certs, lp(&[])].concat();
    let sig = s.key.sign(&signed).map_err(other)?;
    let signer = [lp(&signed), lp(&lp(&with_id(ECDSA_SHA256, &lp(&sig)))), lp(&s.key.subject_public_key_info())].concat();
    let value = with_id(V2_ID, &lp(&lp(&signer)));

    let size = 8 + value.len() as u64 + 24;
    let mut block = size.to_le_bytes().to_vec();
    block.extend_from_slice(&(value.len() as u64).to_le_bytes());
    block.extend_from_slice(&value);
    block.extend_from_slice(&size.to_le_bytes());
    block.extend_from_slice(MAGIC);

    let start = u32::try_from(l.entries + block.len() as u64).map_err(|_| other("APK가 4GB보다 큽니다."))?;
    l.eocd[16..20].copy_from_slice(&start.to_le_bytes());
    f.set_len(l.entries)?;
    f.seek(SeekFrom::Start(l.entries))?;
    f.write_all(&block)?;
    f.write_all(&l.directory)?;
    f.write_all(&l.eocd)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn an_existing_key_is_never_replaced() {
        let dir = std::env::temp_dir().join(format!("rapps-keys-{}", std::process::id()));
        let (k, c) = (dir.join("signing-key.der"), dir.join("signing-cert.der"));
        Signer::load(&dir).unwrap();
        let (key, cert) = (std::fs::read(&k).unwrap(), std::fs::read(&c).unwrap());
        let foreign = Signer::generate().unwrap().cert;
        // (key file, certificate file) as found on disk
        for (a, b) in [(Some(&key), None), (None, Some(&cert)), (Some(&key), Some(&foreign)), (Some(&b"damaged".to_vec()), Some(&cert))] {
            for (p, v) in [(&k, a), (&c, b)] {
                let _ = std::fs::remove_file(p);
                if let Some(v) = v {
                    std::fs::write(p, v).unwrap();
                }
            }
            assert!(Signer::load(&dir).is_err());
            assert_eq!((std::fs::read(&k).ok().as_ref(), std::fs::read(&c).ok().as_ref()), (a, b), "files are left alone");
        }
        std::fs::write(&k, &key).unwrap();
        assert_eq!(Signer::load(&dir).unwrap().cert, cert, "usable again once both are back");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keeps_the_zip_and_replaces_an_old_signature() {
        let dir = std::env::temp_dir().join(format!("rapps-sign-{}", std::process::id()));
        let s = Signer::load(&dir).unwrap();
        assert_eq!(Signer::load(&dir).unwrap().cert, s.cert, "the key is kept");
        // An empty-directory zip with some data in front
        let apk = dir.join("a.apk");
        let data = vec![7u8; CHUNK + 5];
        let mut z = data.clone();
        z.extend_from_slice(b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0");
        z.extend_from_slice(&(data.len() as u32).to_le_bytes());
        z.extend_from_slice(&[0, 0]);
        std::fs::write(&apk, z).unwrap();
        for _ in 0..2 {
            sign(&apk, &s).unwrap();
            let l = layout(&mut File::open(&apk).unwrap()).unwrap();
            assert_eq!(l.entries, data.len() as u64);
            assert!(std::fs::read(&apk).unwrap().starts_with(&data));
        }
        // The signature inside fits the signed data and the public key next to it
        let f = std::fs::read(&apk).unwrap();
        let part = |b: &[u8], at: usize| b[at + 4..at + 4 + u32_at(b, at) as usize].to_vec();
        let signer = part(&part(&f, data.len() + 20), 0);
        let signed = part(&signer, 0);
        let sigs = part(&signer, 4 + signed.len());
        let spki = part(&signer, 8 + signed.len() + sigs.len());
        let one = part(&sigs, 0);
        assert_eq!(u32_at(&one, 0), ECDSA_SHA256);
        let point = &spki[spki.len() - 65..];
        ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_ASN1, point).verify(&signed, &part(&one, 4)).unwrap();
        std::fs::write(&apk, b"not a zip").unwrap();
        assert!(sign(&apk, &s).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
