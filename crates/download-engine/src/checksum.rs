//! User-supplied file checksums, verified after a download completes.
//!
//! SHA-256 is also verified inline by the transfer itself; this module covers
//! every supported algorithm and runs on a blocking thread so hashing large
//! files never stalls Tokio workers.
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::{fmt, io::Read, path::Path};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Sha512,
}
impl Algorithm {
    fn len(self) -> usize {
        match self {
            Self::Md5 => 16,
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha512 => 64,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Md5 => "md5",
            Self::Sha1 => "sha1",
            Self::Sha256 => "sha256",
            Self::Sha512 => "sha512",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Checksum {
    pub algorithm: Algorithm,
    digest: Vec<u8>,
}
impl fmt::Debug for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}
impl fmt::Display for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.algorithm.name())?;
        self.digest.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChecksumError(pub &'static str);
impl fmt::Display for ChecksumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for ChecksumError {}

impl Checksum {
    /// Accepts `algorithm:hex` (md5, sha1, sha256, sha512, also `sha-256`
    /// spellings) or bare hex, whose length selects the algorithm.
    pub fn parse(raw: &str) -> Result<Self, ChecksumError> {
        let raw = raw.trim();
        let (name, hex) = match raw.split_once(':') {
            Some((n, h)) => (
                Some(n.trim().to_ascii_lowercase().replace('-', "")),
                h.trim(),
            ),
            None => (None, raw),
        };
        if hex.is_empty() || hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ChecksumError("checksum must be hexadecimal"));
        }
        let digest: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
            .collect::<Result<_, _>>()
            .map_err(|_| ChecksumError("checksum must be hexadecimal"))?;
        let algorithm = match name.as_deref() {
            Some("md5") => Algorithm::Md5,
            Some("sha1") => Algorithm::Sha1,
            Some("sha256") => Algorithm::Sha256,
            Some("sha512") => Algorithm::Sha512,
            Some(_) => return Err(ChecksumError("use md5, sha1, sha256 or sha512")),
            None => match digest.len() {
                16 => Algorithm::Md5,
                20 => Algorithm::Sha1,
                32 => Algorithm::Sha256,
                64 => Algorithm::Sha512,
                _ => return Err(ChecksumError("unrecognized checksum length")),
            },
        };
        if digest.len() != algorithm.len() {
            return Err(ChecksumError(
                "checksum length does not match the algorithm",
            ));
        }
        Ok(Self { algorithm, digest })
    }
    /// The SHA-256 digest, which the transfer can verify inline.
    pub fn sha256(&self) -> Option<[u8; 32]> {
        (self.algorithm == Algorithm::Sha256).then(|| self.digest.clone().try_into().ok())?
    }

    /// Hash `path` on a blocking thread and compare. `Ok(false)` is a mismatch.
    pub async fn verify(&self, path: &Path, token: &CancellationToken) -> std::io::Result<bool> {
        let (path, me, stop) = (path.to_owned(), self.clone(), token.clone());
        tokio::task::spawn_blocking(move || me.verify_blocking(&path, &stop))
            .await
            .map_err(std::io::Error::other)?
    }
    fn verify_blocking(&self, path: &Path, stop: &CancellationToken) -> std::io::Result<bool> {
        fn run<D: Digest>(r: &mut impl Read, stop: &CancellationToken) -> std::io::Result<Vec<u8>> {
            let mut d = D::new();
            let mut buf = vec![0u8; 1 << 20];
            loop {
                if stop.is_cancelled() {
                    return Err(std::io::ErrorKind::Interrupted.into());
                }
                let n = r.read(&mut buf)?;
                if n == 0 {
                    return Ok(d.finalize().to_vec());
                }
                d.update(&buf[..n]);
            }
        }
        let mut f = std::fs::File::open(path)?;
        let got = match self.algorithm {
            Algorithm::Md5 => run::<Md5>(&mut f, stop)?,
            Algorithm::Sha1 => run::<Sha1>(&mut f, stop)?,
            Algorithm::Sha256 => run::<Sha256>(&mut f, stop)?,
            Algorithm::Sha512 => run::<Sha512>(&mut f, stop)?,
        };
        Ok(got == self.digest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_and_rejects() {
        let md5 = Checksum::parse("900150983cd24fb0d6963f7d28e17f72").unwrap();
        assert_eq!(md5.algorithm, Algorithm::Md5);
        assert_eq!(
            Checksum::parse("SHA-1: a9993e364706816aba3e25717850c26c9cd0d89d")
                .unwrap()
                .algorithm,
            Algorithm::Sha1
        );
        let s = Checksum::parse(&"ab".repeat(32)).unwrap();
        assert_eq!(s.sha256(), Some([0xab; 32]));
        assert_eq!(
            Checksum::parse(&"cd".repeat(64)).unwrap().algorithm,
            Algorithm::Sha512
        );
        for bad in [
            "",
            "zz",
            "abc",
            "md5:abcd",
            "crc32:00000000",
            &"a".repeat(30),
        ] {
            assert!(Checksum::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(md5.to_string(), "md5:900150983cd24fb0d6963f7d28e17f72");
    }
    #[tokio::test]
    async fn verifies_files_with_every_algorithm() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("abc");
        std::fs::write(&p, b"abc").unwrap();
        let t = CancellationToken::new();
        for (sum, ok) in [
            ("md5:900150983cd24fb0d6963f7d28e17f72", true),
            ("sha1:a9993e364706816aba3e25717850c26c9cd0d89d", true),
            (
                "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                true,
            ),
            (
                "sha512:ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
                true,
            ),
            ("md5:900150983cd24fb0d6963f7d28e17f73", false),
        ] {
            assert_eq!(
                Checksum::parse(sum).unwrap().verify(&p, &t).await.unwrap(),
                ok,
                "{sum}"
            );
        }
        t.cancel();
        assert!(
            Checksum::parse("md5:900150983cd24fb0d6963f7d28e17f72")
                .unwrap()
                .verify(&p, &t)
                .await
                .is_err()
        );
    }
}

#[cfg(test)]
mod properties {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]
        /// User text never panics the parser, and an accepted value always
        /// has a digest of its algorithm's length.
        #[test]
        fn any_text_is_parsed_or_refused(raw in "[ -~\u{80}-\u{3000}]{0,140}") {
            if let Ok(c) = Checksum::parse(&raw) {
                prop_assert_eq!(c.digest.len(), c.algorithm.len());
            }
        }
        /// Display and parse are inverse for every algorithm.
        #[test]
        fn display_round_trips(
            kind in 0usize..4,
            bytes in proptest::collection::vec(any::<u8>(), 64),
            upper in any::<bool>(),
        ) {
            let algorithm = [Algorithm::Md5, Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512][kind];
            let c = Checksum { algorithm, digest: bytes[..algorithm.len()].to_vec() };
            let text = if upper { c.to_string().to_ascii_uppercase() } else { c.to_string() };
            prop_assert_eq!(Checksum::parse(&text).unwrap(), c.clone());
            // Bare hex selects the algorithm by length.
            let bare = text.split_once(':').unwrap().1;
            prop_assert_eq!(Checksum::parse(bare).unwrap(), c);
        }
    }
}
